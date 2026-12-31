//! Arreglos automáticos de la auditoría ("Aplicar arreglo").
//!
//! - Los que tocan el sistema van por el helper privilegiado (pkexec).
//! - Los de la carpeta personal se hacen en proceso, como el usuario.
//! - Los de servicios usan systemd por D-Bus (polkit).
//!
//! Cada arreglo recalcula qué tocar en el momento: nunca confía en datos
//! enviados por el frontend más allá del identificador.

use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

use crate::app::security::checks::credentials::{EnvFiles, secret_set};
use crate::app::security::checks::services::unneeded_candidates;
use crate::app::settings::Settings;
use crate::domain::service::{ServiceAction, ServiceScope};
use crate::error::{AppError, AppResult};
use crate::helper::TaskReport;
use crate::infra::privileged;
use crate::infra::systemd::{SystemdClient, UnitName};

const ROOT_FIXES: &[&str] = &["enable-firewall", "kernel-hardening", "system-update"];

const HISTORY_FILES: &[&str] = &[
    ".bash_history",
    ".zsh_history",
    ".local/share/fish/fish_history",
    ".python_history",
    ".mysql_history",
    ".psql_history",
    ".node_repl_history",
    ".sqlite_history",
];

const SENSITIVE: &[&str] = &[
    ".netrc",
    ".pgpass",
    ".my.cnf",
    ".aws/credentials",
    ".docker/config.json",
    ".npmrc",
    ".pypirc",
    ".kube/config",
    ".config/gh/hosts.yml",
    ".git-credentials",
    ".vault-token",
    ".terraformrc",
    ".config/rclone/rclone.conf",
    ".s3cfg",
    ".gnupg",
];

fn report(task: &str, ok: bool, message: String) -> TaskReport {
    TaskReport {
        task: task.to_owned(),
        ok,
        message,
        freed_bytes: 0,
        kept_back: 0,
        output: String::new(),
    }
}

pub async fn apply(
    fix: &str,
    settings: &Settings,
    systemd: &SystemdClient,
) -> AppResult<TaskReport> {
    if ROOT_FIXES.contains(&fix) {
        let mut reports = privileged::run_root_tasks(&[fix.to_owned()], |_| {}).await?;
        return reports
            .pop()
            .ok_or_else(|| AppError::Internal("sin resultado".into()));
    }
    let home = dirs::home_dir().ok_or_else(|| AppError::Internal("sin HOME".into()))?;
    match fix {
        "env-permissions" => {
            let roots = settings.resolved_scan_roots(&home);
            let (depth, skip) = (settings.max_scan_depth, settings.skip_dirs.clone());
            tokio::task::spawn_blocking(move || {
                let (files, _) = EnvFiles::scan(&roots, depth, &skip);
                let fixed = files.iter().filter(|(p, _)| chmod_own(p, 0o600)).count();
                Ok(report(
                    "env-permissions",
                    fixed == files.len(),
                    format!(
                        "{fixed} de {} archivos .env restringidos a 600",
                        files.len()
                    ),
                ))
            })
            .await?
        }
        "ssh-permissions" => {
            let ssh = home.join(".ssh");
            let mut n = usize::from(chmod_own(&ssh, 0o700));
            for e in fs::read_dir(&ssh).into_iter().flatten().flatten() {
                let p = e.path();
                let is_file = fs::symlink_metadata(&p).is_ok_and(|m| m.is_file());
                if !is_file {
                    continue;
                }
                let name = p
                    .file_name()
                    .map(|f| f.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let mode = if name.ends_with(".pub") || name == "known_hosts" {
                    0o644
                } else if name == "authorized_keys"
                    || name == "config"
                    || fs::read_to_string(&p).is_ok_and(|c| c.contains("PRIVATE KEY-----"))
                {
                    0o600
                } else {
                    continue;
                };
                n += usize::from(chmod_own(&p, mode));
            }
            Ok(report(
                "ssh-permissions",
                true,
                format!("Permisos de ~/.ssh corregidos ({n} elementos)"),
            ))
        }
        "sensitive-permissions" => {
            let n = SENSITIVE
                .iter()
                .map(|rel| home.join(rel))
                .filter(|p| {
                    fs::symlink_metadata(p).is_ok_and(|m| m.permissions().mode() & 0o077 != 0)
                })
                .filter(|p| chmod_own(p, if p.is_dir() { 0o700 } else { 0o600 }))
                .count();
            Ok(report(
                "sensitive-permissions",
                true,
                format!("{n} archivos de credenciales restringidos"),
            ))
        }
        "history-clean" => tokio::task::spawn_blocking(move || clean_histories(&home)).await?,
        "path-dedupe" => tokio::task::spawn_blocking(move || path_dedupe(&home)).await?,
        "disable-unneeded" => disable_unneeded(systemd).await,
        "remote-access-off" => {
            disable_units(
                systemd,
                "remote-access-off",
                &[
                    "anydesk.service",
                    "teamviewerd.service",
                    "vboxweb-service.service",
                    "xrdp.service",
                    "x11vnc.service",
                    "rustdesk.service",
                ],
            )
            .await
        }
        "mdns-off" => {
            disable_units(
                systemd,
                "mdns-off",
                &[
                    "avahi-daemon.service",
                    "avahi-daemon.socket",
                    "cups-browsed.service",
                ],
            )
            .await
        }
        "docker-group-off" => {
            let user = std::env::var("USER").unwrap_or_default();
            let mut r =
                crate::app::accounts::perform("group-remove", &user, Some("docker")).await?;
            r.task = "docker-group-off".into();
            if r.ok {
                r.message = "Ya no estás en el grupo docker (cierra sesión). Usa «sudo docker» o instala Docker rootless.".into();
            }
            Ok(r)
        }
        other => Err(AppError::InvalidInput(format!(
            "arreglo desconocido: {other}"
        ))),
    }
}

/// chmod solo si el archivo es del usuario y no es un enlace simbólico.
fn chmod_own(path: &Path, mode: u32) -> bool {
    // SAFETY: getuid no tiene precondiciones.
    let uid = unsafe { libc::getuid() };
    match fs::symlink_metadata(path) {
        Ok(m) if !m.file_type().is_symlink() && m.uid() == uid => {
            fs::set_permissions(path, fs::Permissions::from_mode(mode)).is_ok()
        }
        _ => false,
    }
}

/// Elimina las líneas con secretos de los historiales (escritura atómica, 600).
fn clean_histories(home: &Path) -> AppResult<TaskReport> {
    let set = secret_set();
    let mut removed = 0;
    for rel in HISTORY_FILES {
        let path: PathBuf = home.join(rel);
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let bytes = fs::read(&path)?;
        let content = String::from_utf8_lossy(&bytes);
        let (kept, dropped): (Vec<&str>, Vec<&str>) =
            content.lines().partition(|l| !set.is_match(l));
        if dropped.is_empty() {
            continue;
        }
        removed += dropped.len();
        let tmp = path.with_extension("admin-tasks.tmp");
        fs::write(&tmp, kept.join("\n") + "\n")?;
        fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600))?;
        fs::rename(&tmp, &path)?;
    }
    Ok(report(
        "history-clean",
        true,
        format!(
            "{removed} líneas con secretos eliminadas. Recuerda rotar esas claves en su proveedor y abrir una terminal nueva (bash reescribe el historial al cerrar)."
        ),
    ))
}

/// Detiene y deshabilita las unidades indicadas que estén instaladas y activas o habilitadas.
async fn disable_units(
    systemd: &SystemdClient,
    task: &str,
    names: &[&str],
) -> AppResult<TaskReport> {
    let units = systemd.list_services(ServiceScope::System).await?;
    let sockets_ok = |n: &str| n.ends_with(".socket");
    let targets: Vec<UnitName> = names
        .iter()
        .filter(|n| {
            sockets_ok(n)
                || units
                    .iter()
                    .any(|u| u.name == **n && (u.is_active() || u.is_enabled()))
        })
        .map(|n| UnitName::parse(n))
        .collect::<AppResult<_>>()?;
    let services: Vec<&UnitName> = targets.iter().filter(|t| !sockets_ok(t.as_str())).collect();
    if services.is_empty() {
        return Ok(report(task, true, "Nada que desactivar".into()));
    }
    systemd
        .perform(ServiceScope::System, &targets, ServiceAction::Disable)
        .await?;
    systemd
        .perform(ServiceScope::System, &targets, ServiceAction::Stop)
        .await?;
    let names: Vec<&str> = services.iter().map(|u| u.as_str()).collect();
    Ok(report(
        task,
        true,
        format!("Desactivados: {}", names.join(", ")),
    ))
}

async fn disable_unneeded(systemd: &SystemdClient) -> AppResult<TaskReport> {
    let units = systemd.list_services(ServiceScope::System).await?;
    let targets: Vec<UnitName> = unneeded_candidates()
        .into_iter()
        .filter(|(name, _)| {
            units
                .iter()
                .any(|u| u.name == *name && (u.is_active() || u.is_enabled()))
        })
        .map(|(name, _)| UnitName::parse(name))
        .collect::<AppResult<_>>()?;
    if targets.is_empty() {
        return Ok(report(
            "disable-unneeded",
            true,
            "No hay servicios que desactivar".into(),
        ));
    }
    systemd
        .perform(ServiceScope::System, &targets, ServiceAction::Disable)
        .await?;
    systemd
        .perform(ServiceScope::System, &targets, ServiceAction::Stop)
        .await?;
    let names: Vec<&str> = targets.iter().map(UnitName::as_str).collect();
    Ok(report(
        "disable-unneeded",
        true,
        format!("Desactivados y detenidos: {}", names.join(", ")),
    ))
}

/// Añade a ~/.bashrc (al final, una sola vez) un bloque que quita las entradas
/// repetidas del PATH al abrir la terminal y en cada prompt: algunas herramientas
/// (mise con varias versiones) las vuelven a añadir desde su propio hook.
fn path_dedupe(home: &Path) -> AppResult<TaskReport> {
    use crate::app::security::checks::system::DEDUPE_MARK;
    let rc = home.join(".bashrc");
    let content = fs::read_to_string(&rc).unwrap_or_default();
    if content.contains(DEDUPE_MARK) {
        return Ok(report("path-dedupe", true, "Ya estaba activado".into()));
    }
    let block = format!(
        "\n{DEDUPE_MARK}\n\
         # Quita las entradas repetidas del PATH (lo añadió Admin Tasks; para\n\
         # deshacerlo, borra este bloque).\n\
         __admin_tasks_path_dedupe() {{\n\
         \x20 local out=\"\" dir IFS=:\n\
         \x20 for dir in $PATH; do\n\
         \x20   [ -n \"$dir\" ] || continue\n\
         \x20   case \":$out:\" in *\":$dir:\"*) ;; *) out=\"${{out:+$out:}}$dir\" ;; esac\n\
         \x20 done\n\
         \x20 PATH=\"$out\"\n\
         }}\n\
         __admin_tasks_path_dedupe\n\
         case \";${{PROMPT_COMMAND:-}};\" in\n\
         \x20 *\";__admin_tasks_path_dedupe;\"*) ;;\n\
         \x20 *) PROMPT_COMMAND=\"${{PROMPT_COMMAND:+$PROMPT_COMMAND;}}__admin_tasks_path_dedupe\" ;;\n\
         esac\n\
         # <<< Admin Tasks: PATH sin entradas repetidas <<<\n"
    );
    // Se escribe a través del enlace si ~/.bashrc es un symlink (p. ej. dotfiles)
    let mut new = content;
    new.push_str(&block);
    fs::write(&rc, new)?;
    Ok(report(
        "path-dedupe",
        true,
        "Listo: las terminales nuevas tendrán el PATH sin repetidos (bloque añadido al final de ~/.bashrc)".into(),
    ))
}

#[cfg(test)]
mod path_dedupe_tests {
    use super::*;

    #[test]
    fn writes_valid_bash_block_once() {
        let home = std::env::temp_dir().join(format!("at-dedupe-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        fs::create_dir_all(&home).unwrap();
        fs::write(home.join(".bashrc"), "# rc de prueba\n").unwrap();
        assert!(path_dedupe(&home).unwrap().ok);
        assert!(path_dedupe(&home).unwrap().message.contains("Ya estaba"));
        let rc = fs::read_to_string(home.join(".bashrc")).unwrap();
        assert_eq!(
            rc.matches(crate::app::security::checks::system::DEDUPE_MARK)
                .count(),
            1
        );
        // bash -n: sintaxis; y ejecutado: quita repetidos y conserva el orden
        let rcp = home.join(".bashrc");
        let ok = std::process::Command::new("bash")
            .arg("-n")
            .arg(&rcp)
            .status()
            .unwrap();
        assert!(ok.success());
        let out = std::process::Command::new("bash")
            .args([
                "-c",
                &format!(
                    "PATH=/a:/b:/a:/c:/b; . {}; printf %s \"$PATH\"",
                    rcp.display()
                ),
            ])
            .output()
            .unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout), "/a:/b:/c");
        let _ = fs::remove_dir_all(&home);
    }
}

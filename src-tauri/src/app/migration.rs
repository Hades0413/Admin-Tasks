//! «Preparar formateo»: exporta el entorno del usuario a una carpeta y genera
//! un script de restauración revisable. Nunca copia secretos (claves SSH/GPG,
//! .env, tokens, historiales): la guía indica cómo respaldarlos cifrados.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Serialize;

use crate::app::toolchains;
use crate::error::{AppError, AppResult};
use crate::infra::disks::physical_parents;

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ExportSummary {
    pub path: String,
    pub items: Vec<(String, usize)>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DestinationCheck {
    pub path: String,
    pub ok: bool,
    pub same_disk_as_system: bool,
    pub message: String,
}

fn home() -> PathBuf {
    dirs::home_dir().unwrap_or_else(|| PathBuf::from("/"))
}

/// Ejecuta un comando de solo lectura con argumentos fijos; vacío si falla.
fn output(program: &str, args: &[&str]) -> String {
    Command::new(program)
        .args(args)
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default()
}

/// Disco físico que contiene una ruta (según /proc/self/mounts).
fn disks_of(path: &Path) -> BTreeSet<String> {
    let mounts = fs::read_to_string("/proc/self/mounts").unwrap_or_default();
    let best = mounts
        .lines()
        .filter_map(|l| {
            let mut f = l.split_whitespace();
            let dev = f.next()?;
            let mnt = f.next()?.replace("\\040", " ");
            (dev.starts_with("/dev/") && path.starts_with(&mnt))
                .then(|| (mnt.len(), dev.trim_start_matches("/dev/").to_owned()))
        })
        .max_by_key(|(len, _)| *len);
    best.map(|(_, dev)| physical_parents(&dev).into_iter().collect())
        .unwrap_or_default()
}

pub fn suggested_destination() -> String {
    let date = output("date", &["+%Y-%m-%d"]).trim().to_owned();
    let system = disks_of(Path::new("/"));
    // Primer volumen montado en /media o /mnt que esté en otro disco.
    let mounts = fs::read_to_string("/proc/self/mounts").unwrap_or_default();
    let other = mounts
        .lines()
        .filter_map(|l| l.split_whitespace().nth(1).map(|m| m.replace("\\040", " ")))
        .filter(|m| m.starts_with("/media/") || m.starts_with("/mnt/"))
        .find(|m| disks_of(Path::new(m)).is_disjoint(&system));
    let base = other.map(PathBuf::from).unwrap_or_else(home);
    base.join(format!("admin-tasks-backup-{date}"))
        .display()
        .to_string()
}

pub fn check_destination(raw: &str) -> DestinationCheck {
    let path = PathBuf::from(raw.trim());
    let fail = |m: &str| DestinationCheck {
        path: raw.into(),
        ok: false,
        same_disk_as_system: false,
        message: m.into(),
    };
    if !path.is_absolute() || raw.contains("..") {
        return fail("Indica una ruta absoluta");
    }
    let Some(parent) = path.parent().filter(|p| p.is_dir()) else {
        return fail("La carpeta superior no existe");
    };
    let same = !disks_of(parent).is_disjoint(&disks_of(Path::new("/")));
    DestinationCheck {
        path: raw.into(),
        ok: true,
        same_disk_as_system: same,
        message: if same {
            "¡Ojo! Esta carpeta está en el mismo disco que el sistema: se borrará al formatear. Cópiala después a un USB u otro disco.".into()
        } else {
            "Correcto: está en otro disco y sobrevivirá al formateo (si no formateas ese disco)."
                .into()
        },
    }
}

/// Paquetes de snap instalados por el usuario: (nombre, classic).
fn snaps() -> Vec<(String, bool)> {
    output("snap", &["list"])
        .lines()
        .skip(1)
        .filter_map(|l| {
            let c: Vec<&str> = l.split_whitespace().collect();
            let (name, notes) = (*c.first()?, c.last().copied().unwrap_or_default());
            let base = ["base", "core", "snapd", "gadget", "kernel"]
                .iter()
                .any(|n| notes.contains(n))
                || [
                    "gnome-",
                    "gtk-common",
                    "mesa-",
                    "kf5-",
                    "kf6-",
                    "core",
                    "bare",
                    "snapd",
                    "firmware-updater",
                    "snap-store",
                    "canonical-livepatch",
                    "desktop-security-center",
                    "prompting-client",
                    "ffmpeg-",
                ]
                .iter()
                .any(|p| name.starts_with(p));
            (!base).then(|| (name.to_owned(), notes.contains("classic")))
        })
        .collect()
}

fn vscode_extensions() -> Vec<String> {
    let json =
        fs::read_to_string(home().join(".vscode/extensions/extensions.json")).unwrap_or_default();
    let mut ids: BTreeSet<String> = serde_json::from_str::<serde_json::Value>(&json)
        .ok()
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default()
        .iter()
        .filter_map(|e| {
            e.pointer("/identifier/id")
                .and_then(|i| i.as_str())
                .map(str::to_lowercase)
        })
        .collect();
    if ids.is_empty() {
        for e in fs::read_dir(home().join(".vscode/extensions"))
            .into_iter()
            .flatten()
            .flatten()
        {
            let n = e.file_name().to_string_lossy().into_owned();
            if let Some(idx) = n
                .char_indices()
                .find(|&(i, c)| c == '-' && n[i + 1..].starts_with(|ch: char| ch.is_ascii_digit()))
                .map(|x| x.0)
            {
                ids.insert(n[..idx].to_lowercase());
            }
        }
    }
    ids.into_iter().collect()
}

/// Archivos de keyring referenciados por `signed-by=` en las fuentes de apt.
fn referenced_keyrings(sources: &[PathBuf]) -> BTreeSet<PathBuf> {
    let mut out = BTreeSet::new();
    for s in sources {
        let content = fs::read_to_string(s).unwrap_or_default();
        for token in content.split(|c: char| c.is_whitespace() || c == ']' || c == '[') {
            let value = token
                .strip_prefix("signed-by=")
                .or_else(|| token.strip_prefix("Signed-By:"));
            if let Some(v) = value.filter(|v| v.starts_with('/')) {
                out.insert(PathBuf::from(v));
            }
        }
        for line in content.lines() {
            if let Some(v) = line
                .trim()
                .strip_prefix("Signed-By:")
                .map(str::trim)
                .filter(|v| v.starts_with('/'))
            {
                out.insert(PathBuf::from(v));
            }
        }
    }
    out
}

/// Servicios systemd propios del usuario (archivos reales en /etc/systemd/system o ~/.config/systemd/user).
fn own_units() -> Vec<(PathBuf, bool)> {
    let mut v = Vec::new();
    for (dir, system) in [
        (PathBuf::from("/etc/systemd/system"), true),
        (home().join(".config/systemd/user"), false),
    ] {
        for e in fs::read_dir(&dir).into_iter().flatten().flatten() {
            let p = e.path();
            let is_file = fs::symlink_metadata(&p).is_ok_and(|m| m.is_file());
            let name = e.file_name().to_string_lossy().into_owned();
            let is_unit = [".service", ".timer", ".path"]
                .iter()
                .any(|x| name.ends_with(x));
            // Las de paquetes suelen ser enlaces; las propias, archivos con contenido.
            if is_file
                && is_unit
                && !name.starts_with("snap.")
                && !name.starts_with("dbus-")
                && !name.contains('@')
            {
                v.push((p, system));
            }
        }
    }
    v
}

fn write(dir: &Path, name: &str, content: &str) -> AppResult<()> {
    fs::write(dir.join(name), content)?;
    Ok(())
}

fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

pub fn export(dest: &str) -> AppResult<ExportSummary> {
    let check = check_destination(dest);
    if !check.ok {
        return Err(AppError::InvalidInput(check.message));
    }
    let dir = PathBuf::from(dest.trim());
    if dir.exists() && fs::read_dir(&dir)?.next().is_some() {
        return Err(AppError::InvalidInput(
            "la carpeta de destino ya existe y no está vacía".into(),
        ));
    }
    fs::create_dir_all(dir.join("apt/sources"))?;
    fs::create_dir_all(dir.join("apt/keyrings"))?;
    fs::create_dir_all(dir.join("dotfiles"))?;
    fs::create_dir_all(dir.join("systemd/system"))?;
    fs::create_dir_all(dir.join("systemd/user"))?;
    let mut summary = ExportSummary {
        path: dir.display().to_string(),
        ..Default::default()
    };
    if check.same_disk_as_system {
        summary.warnings.push(check.message);
    }
    let mut restore = String::from(RESTORE_HEADER);

    // ── APT ──
    let manual: Vec<String> = output("apt-mark", &["showmanual"])
        .lines()
        .map(str::trim)
        .filter(|p| {
            !p.is_empty()
                && !p.starts_with("linux-")
                && p.chars()
                    .all(|c| c.is_ascii_alphanumeric() || "+-.:".contains(c))
        })
        .map(str::to_owned)
        .collect();
    write(&dir, "apt/paquetes.txt", &(manual.join("\n") + "\n"))?;
    summary
        .items
        .push(("Paquetes apt instalados a mano".into(), manual.len()));

    // Los repositorios de Ubuntu (y Ubuntu Pro) ya vienen con el sistema nuevo.
    let is_ubuntu = |p: &Path| {
        p.file_name()
            .is_some_and(|n| n.to_string_lossy().starts_with("ubuntu"))
    };
    let sources: Vec<PathBuf> = fs::read_dir("/etc/apt/sources.list.d")
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && !is_ubuntu(p))
        .collect();
    let keyrings: BTreeSet<PathBuf> = referenced_keyrings(&sources)
        .into_iter()
        .filter(|k| !is_ubuntu(k))
        .collect();
    for s in &sources {
        let _ = fs::copy(
            s,
            dir.join("apt/sources")
                .join(s.file_name().unwrap_or_default()),
        );
    }
    let mut key_cmds = String::new();
    for k in &keyrings {
        if fs::copy(
            k,
            dir.join("apt/keyrings")
                .join(k.file_name().unwrap_or_default()),
        )
        .is_ok()
        {
            let _ = writeln!(
                key_cmds,
                "sudo install -D -m 644 apt/keyrings/{} {}",
                sh_quote(&k.file_name().unwrap_or_default().to_string_lossy()),
                sh_quote(&k.display().to_string())
            );
        }
    }
    summary
        .items
        .push(("Repositorios de terceros".into(), sources.len()));
    let _ = writeln!(
        restore,
        r#"
paso "Repositorios de terceros ({n})"
{key_cmds}sudo cp -n apt/sources/* /etc/apt/sources.list.d/ 2>/dev/null || true
sudo apt-get update

paso "Paquetes apt ({m})"
disponibles=$(while read -r p; do apt-cache show "$p" >/dev/null 2>&1 && echo "$p"; done < apt/paquetes.txt)
sudo apt-get install -y $disponibles
"#,
        n = sources.len(),
        m = manual.len()
    );

    // ── Snap y Flatpak ──
    let snaps = snaps();
    write(
        &dir,
        "snaps.txt",
        &snaps
            .iter()
            .map(|(n, c)| {
                if *c {
                    format!("{n} --classic")
                } else {
                    n.clone()
                }
            })
            .collect::<Vec<_>>()
            .join("\n"),
    )?;
    summary.items.push(("Snaps".into(), snaps.len()));
    if !snaps.is_empty() {
        restore.push_str("\npaso \"Snaps\"\nwhile read -r s flags; do sudo snap install \"$s\" $flags || true; done < snaps.txt\n");
    }
    let flatpaks: Vec<String> = output("flatpak", &["list", "--app", "--columns=application"])
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_owned)
        .collect();
    write(&dir, "flatpaks.txt", &flatpaks.join("\n"))?;
    summary.items.push(("Flatpaks".into(), flatpaks.len()));
    if !flatpaks.is_empty() {
        restore.push_str("\npaso \"Flatpaks\"\nsudo apt-get install -y flatpak\nflatpak remote-add --if-not-exists --user flathub https://dl.flathub.org/repo/flathub.flatpakrepo\nwhile read -r a; do flatpak install -y --user flathub \"$a\" || true; done < flatpaks.txt\n");
    }

    // ── Versiones (Node, Java…) ──
    let tools = toolchains::detect_all();
    let mut versions_md = String::from("# Versiones instaladas\n\n");
    for t in &tools {
        let _ = writeln!(versions_md, "## {} ({})\n", t.name, t.manager);
        for v in &t.versions {
            let _ = writeln!(
                versions_md,
                "- {} {} — {}{}",
                v.label,
                v.version,
                v.path,
                if v.is_current { " **(activa)**" } else { "" }
            );
            for e in &v.extra {
                let _ = writeln!(versions_md, "  - {e}");
            }
        }
        versions_md.push('\n');
    }
    write(&dir, "versiones.md", &versions_md)?;
    if let Some(node) = tools.iter().find(|t| t.id == "node") {
        restore.push_str("\npaso \"Node.js con nvm\"\nif [ ! -d \"$HOME/.nvm\" ]; then curl -fsSL https://raw.githubusercontent.com/nvm-sh/nvm/master/install.sh | bash; fi\nexport NVM_DIR=\"$HOME/.nvm\"; . \"$NVM_DIR/nvm.sh\"\n");
        for v in &node.versions {
            let _ = writeln!(restore, "nvm install {}", sh_quote(&v.version));
            if let Some(globals) = v.extra.iter().find_map(|e| e.strip_prefix("Globales: ")) {
                let pkgs: Vec<String> = globals
                    .split(", ")
                    .filter(|p| {
                        p.chars()
                            .all(|c| c.is_ascii_alphanumeric() || "@/-._".contains(c))
                    })
                    .map(sh_quote)
                    .collect();
                if !pkgs.is_empty() {
                    let _ = writeln!(
                        restore,
                        "nvm exec {} npm install -g {} || true",
                        sh_quote(&v.version),
                        pkgs.join(" ")
                    );
                }
            }
        }
        if let Some(cur) = &node.current {
            let _ = writeln!(
                restore,
                "nvm alias default {}",
                sh_quote(cur.trim_start_matches('v'))
            );
        }
        summary
            .items
            .push(("Versiones de Node".into(), node.versions.len()));
    }
    if let Some(java) = tools.iter().find(|t| t.id == "java") {
        restore.push_str("\npaso \"Java\"\necho \"Descarga los JDK desde https://adoptium.net/temurin/releases/ y descomprímelos en /opt/java (ver versiones.md):\"\n");
        for v in &java.versions {
            let _ = writeln!(
                restore,
                "echo \"  - {} ({})\"",
                v.label,
                v.version.replace('"', "")
            );
        }
        summary
            .items
            .push(("JDK de Java".into(), java.versions.len()));
    }
    if tools.iter().any(|t| t.id == "rust") {
        restore.push_str("\npaso \"Rust\"\ncommand -v rustup >/dev/null || curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal\n");
    }

    // ── VS Code ──
    let exts = vscode_extensions();
    if !exts.is_empty() {
        write(&dir, "vscode-extensiones.txt", &exts.join("\n"))?;
        restore.push_str("\npaso \"Extensiones de VS Code\"\nif command -v code >/dev/null; then while read -r e; do code --install-extension \"$e\" --force >/dev/null || true; done < vscode-extensiones.txt; fi\n");
        summary
            .items
            .push(("Extensiones de VS Code".into(), exts.len()));
    }

    // ── GNOME ──
    let dconf = output("dconf", &["dump", "/"]);
    if !dconf.is_empty() {
        write(&dir, "gnome-ajustes.dconf", &dconf)?;
        restore.push_str("\npaso \"Ajustes de GNOME (atajos, apariencia, dock)\"\necho \"Revisa gnome-ajustes.dconf y cárgalo con: dconf load / < gnome-ajustes.dconf\"\n");
        summary.items.push((
            "Ajustes de GNOME (dconf)".into(),
            dconf.lines().filter(|l| l.starts_with('[')).count(),
        ));
    }
    let gnome_ext: Vec<String> = fs::read_dir(home().join(".local/share/gnome-shell/extensions"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    if !gnome_ext.is_empty() {
        write(&dir, "gnome-extensiones.txt", &gnome_ext.join("\n"))?;
        summary.items.push((
            "Extensiones de GNOME (reinstalar a mano)".into(),
            gnome_ext.len(),
        ));
    }

    // ── Programas fuera de apt ──
    let opt: Vec<String> = fs::read_dir("/opt")
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    write(&dir, "programas-opt.txt", &opt.join("\n"))?;
    summary
        .items
        .push(("Programas en /opt (reinstalar a mano)".into(), opt.len()));

    // ── Docker ──
    let compose: BTreeSet<String> = output(
        "docker",
        &[
            "ps",
            "-a",
            "--format",
            "{{.Label \"com.docker.compose.project.working_dir\"}}",
        ],
    )
    .lines()
    .filter(|l| !l.trim().is_empty())
    .map(str::to_owned)
    .collect();
    let volumes: Vec<String> = output("docker", &["volume", "ls", "--format", "{{.Name}}"])
        .lines()
        .map(str::to_owned)
        .collect();
    write(
        &dir,
        "docker.md",
        &format!(
            "# Docker\n\n## Proyectos compose\n{}\n\n## Volúmenes ({}): ¡contienen datos! Respáldalos antes de formatear\n{}\n\nEjemplo para PostgreSQL: `docker exec <contenedor> pg_dumpall -U postgres > backup.sql`\n",
            compose
                .iter()
                .map(|c| format!("- {c}"))
                .collect::<Vec<_>>()
                .join("\n"),
            volumes.len(),
            volumes
                .iter()
                .map(|v| format!("- {v}"))
                .collect::<Vec<_>>()
                .join("\n")
        ),
    )?;
    summary
        .items
        .push(("Proyectos docker compose".into(), compose.len()));
    restore.push_str("\npaso \"Docker\"\necho \"Instala Docker (preferiblemente rootless) y revisa docker.md para recrear tus proyectos.\"\n");

    // ── Servicios propios y cron ──
    let units = own_units();
    for (p, system) in &units {
        let sub = if *system {
            "systemd/system"
        } else {
            "systemd/user"
        };
        let _ = fs::copy(p, dir.join(sub).join(p.file_name().unwrap_or_default()));
    }
    if !units.is_empty() {
        restore.push_str("\npaso \"Tus servicios de systemd (revísalos: pueden apuntar a rutas antiguas)\"\nls systemd/system/* >/dev/null 2>&1 && sudo cp -n systemd/system/* /etc/systemd/system/ && sudo systemctl daemon-reload\nmkdir -p ~/.config/systemd/user && cp -n systemd/user/* ~/.config/systemd/user/ 2>/dev/null || true\necho \"Habilítalos con: sudo systemctl enable --now <servicio>\"\n");
        summary
            .items
            .push(("Servicios systemd propios".into(), units.len()));
    }
    let cron = output("crontab", &["-l"]);
    if !cron.trim().is_empty() {
        write(&dir, "crontab.txt", &cron)?;
        restore.push_str("\npaso \"Crontab\"\ncrontab crontab.txt\n");
    }

    // ── Archivos de configuración (sin secretos) ──
    let dotfiles = [
        ".bashrc",
        ".profile",
        ".zshrc",
        ".gitconfig",
        ".ssh/config",
        ".config/admin-tasks/settings.toml",
        ".config/admin-tasks/profiles.toml",
        ".config/admin-tasks/catalog.toml",
    ];
    let mut copied = 0;
    for rel in dotfiles {
        let src = home().join(rel);
        if src.is_file() {
            let target = dir.join("dotfiles").join(rel);
            if let Some(p) = target.parent() {
                fs::create_dir_all(p)?;
            }
            if fs::copy(&src, &target).is_ok() {
                copied += 1;
            }
        }
    }
    summary
        .items
        .push(("Archivos de configuración (sin secretos)".into(), copied));
    restore.push_str("\npaso \"Archivos de configuración\"\necho \"Compara dotfiles/ con los nuevos y copia lo que quieras conservar (no se sobrescribe nada automáticamente).\"\n\npaso \"Listo\"\necho \"Abre Admin Tasks → Seguridad → Nivel de seguridad «Recomendado».\"\n");

    write(&dir, "restaurar.sh", &wrap_steps(&restore))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir.join("restaurar.sh"), fs::Permissions::from_mode(0o755))?;
    }
    write(&dir, "LEEME.md", GUIDE)?;
    Ok(summary)
}

/// Convierte cada `paso "…"` en un bloque `if paso "…"; then … fi` para poder omitirlo.
fn wrap_steps(script: &str) -> String {
    let mut out = String::new();
    let mut open = false;
    for line in script.lines() {
        if line.starts_with("paso \"") {
            if open {
                out.push_str("fi\n");
            }
            out.push_str(&format!("if {line}; then\n"));
            open = true;
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }
    if open {
        out.push_str("fi\n");
    }
    out
}

const RESTORE_HEADER: &str = r#"#!/usr/bin/env bash
# Restauración generada por Admin Tasks.
# REVÍSALO antes de ejecutarlo. Uso: cd <esta carpeta> && ./restaurar.sh
set -uo pipefail
cd "$(dirname "$0")"
# Cada paso pregunta: S = ejecutar, n = omitir, q = salir.
paso() {
  printf '\n\033[1;34m==> %s\033[0m\n' "$1"
  read -rp "   ¿Ejecutar este paso? [S/n/q] " r
  case "$r" in q|Q) echo "Saliendo."; exit 0 ;; n|N) return 1 ;; *) return 0 ;; esac
}
"#;

const GUIDE: &str = include_str!("../../resources/guia-formateo.md");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_are_skippable_blocks() {
        let s = wrap_steps("#!/bin/bash\npaso \"A\"\necho a\npaso \"B\"\necho b\n");
        assert_eq!(
            s,
            "#!/bin/bash\nif paso \"A\"; then\necho a\nfi\nif paso \"B\"; then\necho b\nfi\n"
        );
    }

    #[test]
    fn quoting() {
        assert_eq!(sh_quote("it's"), "'it'\\''s'");
    }

    #[test]
    fn relative_destination_rejected() {
        assert!(!check_destination("backup").ok);
        assert!(!check_destination("/no/existe/x").ok);
    }
}

#[cfg(test)]
mod live_tests {
    /// `EXPORT_DIR=/ruta cargo test -- --ignored --nocapture export_on_this_machine`
    #[test]
    #[ignore]
    fn export_on_this_machine() {
        for t in crate::app::toolchains::detect_all() {
            println!("{} [{}] actual={:?}", t.name, t.manager, t.current);
            for v in &t.versions {
                println!(
                    "   {:<22} {:<12} cur={} lts={} eol={:?} {:?} {:.0}MB",
                    v.label,
                    v.version,
                    v.is_current,
                    v.is_lts,
                    v.eol,
                    v.extra,
                    v.size_bytes.unwrap_or(0) as f64 / 1e6
                );
            }
        }
        println!("sugerido: {}", super::suggested_destination());
        let dir = std::env::var("EXPORT_DIR").unwrap();
        let s = super::export(&dir).unwrap();
        println!("{:#?}", s);
        let acc = crate::app::accounts::list().unwrap();
        for a in acc.accounts {
            println!(
                "cuenta {} admin={} grupos={:?}",
                a.name,
                a.is_admin,
                a.groups.iter().map(|g| &g.name).collect::<Vec<_>>()
            );
        }
    }
}

//! Copias de seguridad de la carpeta personal con restic.
//!
//! - Cifradas (restic cifra todo): el destino puede ser un disco sin cifrar.
//! - La contraseña se genera al crear el repositorio y se guarda en el llavero
//!   del escritorio; restic la pide con `--password-command` (nunca en la línea
//!   de comandos ni en archivos). El usuario debe guardarla también en su gestor
//!   de contraseñas: sin ella las copias no se pueden recuperar.
//! - Programadas con un temporizador de systemd de usuario a prioridad mínima.
//! - Se conservan versiones diarias, semanales y mensuales (`restic forget`).

use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::app::jobs::{self, JobHandle};
use crate::error::{AppError, AppResult};
use crate::infra::keyring;

pub const JOB: &str = "backup";
const RESTIC: &str = "/usr/bin/restic";
/// Atributos del secreto en el llavero (los mismos que usa `PASSWORD_COMMAND`).
const KEY_ATTRS: &[(&str, &str)] = &[("service", "admin-tasks"), ("kind", "restic")];
/// restic ejecuta este comando para obtener la contraseña del llavero.
const PASSWORD_COMMAND: &str = "/usr/bin/secret-tool lookup service admin-tasks kind restic";
const UNIT: &str = "admin-tasks-backup";
const PRUNE_EVERY_MS: u64 = 7 * 86_400_000;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "snake_case")]
pub struct BackupSettings {
    /// Carpeta del repositorio restic (vacío = sin configurar).
    pub repo: String,
    /// Qué se copia (`~` = carpeta personal).
    pub paths: Vec<String>,
    /// Patrones excluidos (admiten `~` y `**`).
    pub excludes: Vec<String>,
    /// "off", "daily" o "weekly".
    pub schedule: String,
    pub keep_daily: u32,
    pub keep_weekly: u32,
    pub keep_monthly: u32,
}

impl Default for BackupSettings {
    fn default() -> Self {
        Self {
            repo: String::new(),
            paths: vec!["~".into()],
            excludes: [
                "~/.cache",
                "~/.local/share/Trash",
                "~/snap",
                "~/.local/share/flatpak",
                "~/.var/app/*/cache",
                "~/.local/share/docker",
                "~/.local/share/containers",
                "~/.local/share/mise/installs",
                "~/.rustup/toolchains",
                "~/.cargo/registry",
                "~/.npm",
                "~/.gradle/caches",
                "~/.m2/repository",
                "~/Android/Sdk",
                "**/node_modules",
                "**/.venv",
                "**/__pycache__",
                "**/target/debug",
                "**/target/release",
            ]
            .map(String::from)
            .to_vec(),
            schedule: "off".into(),
            keep_daily: 7,
            keep_weekly: 4,
            keep_monthly: 6,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct LastRun {
    pub attempt_ms: u64,
    pub ok: bool,
    pub message: String,
    pub last_ok_ms: u64,
    pub files_new: u64,
    pub files_changed: u64,
    pub data_added: u64,
    pub total_bytes: u64,
    pub unreadable: u64,
    pub last_prune_ms: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupStatus {
    pub restic_installed: bool,
    pub password_saved: bool,
    /// El repositorio existe (tiene su archivo `config`).
    pub initialized: bool,
    /// La carpeta del repositorio está accesible ahora (disco montado).
    pub reachable: bool,
    /// El disco del repositorio no se monta solo al arrancar (las copias
    /// programadas fallarían si no lo abres antes).
    pub repo_needs_automount: bool,
    pub timer_active: bool,
    pub settings: BackupSettings,
    pub last: Option<LastRun>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotInfo {
    pub id: String,
    pub short_id: String,
    pub time: String,
    pub paths: Vec<String>,
    pub hostname: String,
}

fn status_path() -> Option<PathBuf> {
    dirs::data_dir().map(|d| d.join("admin-tasks/backup-status.json"))
}

pub fn last_run() -> Option<LastRun> {
    serde_json::from_str(&fs::read_to_string(status_path()?).ok()?).ok()
}

fn save_last(r: &LastRun) {
    if let Some(p) = status_path() {
        if let Some(d) = p.parent() {
            let _ = fs::create_dir_all(d);
        }
        let _ = fs::write(p, serde_json::to_string_pretty(r).unwrap_or_default());
    }
}

// ── Contraseña (llavero) ──

pub fn password() -> Option<String> {
    keyring::lookup(KEY_ATTRS)
}

pub fn store_password(pw: &str) -> AppResult<()> {
    let pw = pw.trim();
    if pw.len() < 12 || pw.len() > 256 || pw.contains('\n') {
        return Err(AppError::InvalidInput(
            "la contraseña debe tener entre 12 y 256 caracteres".into(),
        ));
    }
    keyring::store(
        "Admin Tasks: contraseña de las copias (restic)",
        KEY_ATTRS,
        pw,
    )
}

/// Contraseña aleatoria de 32 caracteres (≈190 bits) a partir de /dev/urandom.
fn generate_password() -> AppResult<String> {
    const ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz23456789-_";
    let mut raw = [0u8; 64];
    fs::File::open("/dev/urandom")?.read_exact(&mut raw)?;
    // Rechazo de sesgo: solo bytes por debajo del mayor múltiplo del alfabeto.
    let limit = 256 - (256 % ALPHABET.len());
    let pw: String = raw
        .iter()
        .filter(|b| (**b as usize) < limit)
        .take(32)
        .map(|b| ALPHABET[*b as usize % ALPHABET.len()] as char)
        .collect();
    if pw.len() < 32 {
        return Err(AppError::Internal("no hubo suficiente aleatoriedad".into()));
    }
    Ok(pw)
}

// ── Repositorio ──

fn valid_repo(repo: &str) -> AppResult<PathBuf> {
    let p = PathBuf::from(crate::util::expand_home_string(repo.trim()));
    let home = dirs::home_dir().unwrap_or_default();
    let allowed = ["/media", "/mnt", "/run/media"]
        .iter()
        .any(|r| p.starts_with(r))
        || (p.starts_with(&home) && p != home);
    if !p.is_absolute() || repo.contains("..") || !allowed {
        return Err(AppError::InvalidInput(
            "elige una carpeta en otro disco (/media/…) o dentro de tu carpeta personal".into(),
        ));
    }
    Ok(p)
}

fn restic(settings: &BackupSettings) -> Command {
    let mut c = Command::new(RESTIC);
    c.env(
        "RESTIC_REPOSITORY",
        crate::util::expand_home_string(&settings.repo),
    )
    .env("RESTIC_PASSWORD_COMMAND", PASSWORD_COMMAND)
    .env_remove("RESTIC_PASSWORD")
    .env_remove("RESTIC_PASSWORD_FILE")
    .stdin(Stdio::null());
    c
}

fn run_restic(settings: &BackupSettings, args: &[&str]) -> AppResult<(bool, String)> {
    let out = restic(settings).args(args).output()?;
    let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    Ok((out.status.success(), text))
}

/// Crea el repositorio (o se conecta a uno existente con la contraseña guardada).
pub fn init(settings: &BackupSettings) -> AppResult<String> {
    if !Path::new(RESTIC).exists() {
        return Err(AppError::NotFound(
            "restic no está instalado (Instalar apps → Herramientas recomendadas)".into(),
        ));
    }
    let repo = valid_repo(&settings.repo)?;
    if repo.join("config").exists() {
        if password().is_none() {
            return Err(AppError::InvalidInput(
                "ya hay un repositorio ahí: introduce su contraseña para usarlo".into(),
            ));
        }
        let (ok, out) = run_restic(settings, &["cat", "config"])?;
        return if ok {
            Ok("Conectado al repositorio existente".into())
        } else {
            Err(AppError::InvalidInput(format!(
                "la contraseña guardada no abre ese repositorio: {}",
                out.trim()
            )))
        };
    }
    let parent = repo
        .parent()
        .ok_or_else(|| AppError::InvalidInput("ruta no válida".into()))?;
    if !parent.exists() {
        return Err(AppError::InvalidInput(format!(
            "no existe {} (¿está montado el disco?)",
            parent.display()
        )));
    }
    if password().is_none() {
        store_password(&generate_password()?)?;
    }
    fs::create_dir_all(&repo)?;
    let (ok, out) = run_restic(settings, &["init"])?;
    if ok {
        Ok("Repositorio de copias creado y cifrado".into())
    } else {
        Err(AppError::Internal(format!(
            "restic no pudo crear el repositorio: {}",
            out.trim()
        )))
    }
}

fn repo_needs_automount(repo: &Path) -> bool {
    // Solo importa para discos externos montados por el usuario (/media/<usuario>/<disco>).
    let Ok(mounts) = fs::read_to_string("/proc/mounts") else {
        return false;
    };
    let mp = mounts
        .lines()
        .filter_map(|l| l.split_whitespace().nth(1))
        .filter(|m| repo.starts_with(m) && m.starts_with("/media/"))
        .max_by_key(|m| m.len());
    let Some(mp) = mp else {
        return repo.starts_with("/media/");
    };
    !fs::read_to_string("/etc/fstab").is_ok_and(|f| {
        f.lines()
            .filter(|l| !l.trim_start().starts_with('#'))
            .any(|l| l.split_whitespace().nth(1) == Some(mp))
    })
}

fn timer_active() -> bool {
    Command::new("/usr/bin/systemctl")
        .args(["--user", "is-active", "--quiet", &format!("{UNIT}.timer")])
        .stdin(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

pub fn status(settings: &BackupSettings) -> BackupStatus {
    let repo = PathBuf::from(crate::util::expand_home_string(&settings.repo));
    let configured = !settings.repo.trim().is_empty();
    BackupStatus {
        restic_installed: Path::new(RESTIC).exists(),
        password_saved: password().is_some(),
        initialized: configured && repo.join("config").exists(),
        reachable: configured && repo.exists(),
        repo_needs_automount: configured && repo_needs_automount(&repo),
        timer_active: timer_active(),
        settings: settings.clone(),
        last: last_run(),
    }
}

// ── Copia ──

fn backup_args(settings: &BackupSettings) -> Vec<String> {
    let repo = crate::util::expand_home_string(&settings.repo);
    let mut a: Vec<String> = [
        "backup",
        "--json",
        "--exclude-caches",
        "--tag",
        "admin-tasks",
    ]
    .map(String::from)
    .to_vec();
    for e in &settings.excludes {
        a.push("--exclude".into());
        a.push(crate::util::expand_home_string(e));
    }
    // Nunca copiar el propio repositorio si está dentro de lo copiado.
    a.push("--exclude".into());
    a.push(repo);
    a.push("--".into());
    a.extend(
        settings
            .paths
            .iter()
            .map(|p| crate::util::expand_home_string(p)),
    );
    a
}

/// Hace la copia (y la limpieza de versiones antiguas). `job` informa del
/// avance a la interfaz; sin él (temporizador) solo se guarda el resultado.
pub fn run_backup(settings: &BackupSettings, job: Option<&JobHandle>) -> LastRun {
    let mut last = last_run().unwrap_or_default();
    last.attempt_ms = crate::util::now_ms();
    last.unreadable = 0;
    let fail = |mut last: LastRun, msg: String| {
        last.ok = false;
        last.message = msg;
        save_last(&last);
        last
    };
    if !Path::new(RESTIC).exists() {
        return fail(last, "restic no está instalado".into());
    }
    let repo = PathBuf::from(crate::util::expand_home_string(&settings.repo));
    if settings.repo.trim().is_empty() || !repo.join("config").exists() {
        return fail(
            last,
            format!(
                "No se encuentra el repositorio en {} (¿está montado el disco?)",
                repo.display()
            ),
        );
    }
    let args = backup_args(settings);
    let child = Command::new("/usr/bin/ionice")
        .args(["-c3", "/usr/bin/nice", "-n19", RESTIC])
        .args(&args)
        .env("RESTIC_REPOSITORY", &repo)
        .env("RESTIC_PASSWORD_COMMAND", PASSWORD_COMMAND)
        .env_remove("RESTIC_PASSWORD")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    let mut child = match child {
        Ok(c) => c,
        Err(e) => return fail(last, format!("No se pudo lanzar restic: {e}")),
    };
    let stderr = child.stderr.take();
    let err_text = std::thread::spawn(move || {
        let mut s = String::new();
        if let Some(mut e) = stderr {
            let _ = e.read_to_string(&mut s);
        }
        s
    });
    let mut summary: Option<Value> = None;
    if let Some(out) = child.stdout.take() {
        for line in BufReader::new(out).lines().map_while(Result::ok) {
            if job.is_some_and(JobHandle::cancelled) {
                let _ = child.kill();
                break;
            }
            let Ok(v) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            match v["message_type"].as_str() {
                Some("status") => {
                    if let Some(j) = job {
                        let done = v["bytes_done"].as_u64().unwrap_or(0);
                        let total = v["total_bytes"].as_u64().unwrap_or(0);
                        j.progress(
                            v["percent_done"].as_f64(),
                            format!(
                                "{} de {} · {} archivos",
                                crate::util::human_bytes(done),
                                crate::util::human_bytes(total),
                                v["files_done"].as_u64().unwrap_or(0)
                            ),
                        );
                    }
                }
                Some("error") => {
                    last.unreadable += 1;
                    if let Some(j) = job {
                        let item = v["item"].as_str().unwrap_or("");
                        let msg = v["error"]["message"].as_str().unwrap_or("error");
                        j.problem(format!("{item} — {msg}"));
                    }
                }
                Some("summary") => summary = Some(v),
                _ => {}
            }
        }
    }
    let code = child.wait().ok().and_then(|s| s.code());
    let err = err_text.join().unwrap_or_default();
    if job.is_some_and(JobHandle::cancelled) {
        return fail(last, "Copia cancelada".into());
    }
    // 0 = bien; 3 = copia creada pero con archivos ilegibles.
    if !matches!(code, Some(0 | 3)) || summary.is_none() {
        let reason = err
            .lines()
            .rev()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("error desconocido");
        return fail(last, format!("La copia falló: {reason}"));
    }
    let s = summary.unwrap_or_default();
    last.files_new = s["files_new"].as_u64().unwrap_or(0);
    last.files_changed = s["files_changed"].as_u64().unwrap_or(0);
    last.data_added = s["data_added"].as_u64().unwrap_or(0);
    last.total_bytes = s["total_bytes_processed"].as_u64().unwrap_or(0);

    // Versiones antiguas: se olvidan siempre; el espacio se libera (prune) cada semana.
    if let Some(j) = job {
        j.progress(Some(1.0), "Ordenando versiones antiguas…");
    }
    let keep = [
        "forget".to_owned(),
        "--tag".into(),
        "admin-tasks".into(),
        "--keep-daily".into(),
        settings.keep_daily.max(1).to_string(),
        "--keep-weekly".into(),
        settings.keep_weekly.to_string(),
        "--keep-monthly".into(),
        settings.keep_monthly.to_string(),
    ];
    let mut forget: Vec<&str> = keep.iter().map(String::as_str).collect();
    let prune = crate::util::now_ms().saturating_sub(last.last_prune_ms) > PRUNE_EVERY_MS;
    if prune {
        forget.push("--prune");
    }
    if let Ok((true, _)) = run_restic(settings, &forget)
        && prune
    {
        last.last_prune_ms = crate::util::now_ms();
    }
    last.ok = true;
    last.last_ok_ms = crate::util::now_ms();
    last.message = if last.unreadable > 0 {
        format!(
            "Copia hecha, pero {} archivo(s) no se pudieron leer",
            last.unreadable
        )
    } else {
        format!(
            "Copia hecha: {} nuevos, {} modificados, {} añadidos",
            last.files_new,
            last.files_changed,
            crate::util::human_bytes(last.data_added)
        )
    };
    save_last(&last);
    last
}

pub fn start_backup(settings: BackupSettings) -> AppResult<()> {
    let job = jobs::start(JOB, "Preparando la copia…")?;
    std::thread::Builder::new()
        .name("backup".into())
        .spawn(move || {
            let r = run_backup(&settings, Some(&job));
            job.finish(r.ok, r.message);
        })
        .map_err(|e| AppError::Internal(e.to_string()))?;
    Ok(())
}

pub fn snapshots(settings: &BackupSettings) -> AppResult<Vec<SnapshotInfo>> {
    let (ok, out) = run_restic(settings, &["snapshots", "--json", "--tag", "admin-tasks"])?;
    if !ok {
        return Err(AppError::Internal(format!(
            "restic: {}",
            out.lines().last().unwrap_or("").trim()
        )));
    }
    let start = out.find('[').unwrap_or(0);
    let list: Vec<Value> = serde_json::from_str(&out[start..]).unwrap_or_default();
    let mut v: Vec<SnapshotInfo> = list
        .iter()
        .map(|s| SnapshotInfo {
            id: s["id"].as_str().unwrap_or("").to_owned(),
            short_id: s["short_id"].as_str().unwrap_or("").to_owned(),
            time: s["time"].as_str().unwrap_or("").to_owned(),
            paths: s["paths"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|p| p.as_str().map(String::from))
                        .collect()
                })
                .unwrap_or_default(),
            hostname: s["hostname"].as_str().unwrap_or("").to_owned(),
        })
        .collect();
    v.reverse();
    Ok(v)
}

fn valid_snapshot_id(id: &str) -> bool {
    (8..=64).contains(&id.len()) && id.chars().all(|c| c.is_ascii_hexdigit())
}

/// Restaura una copia en una carpeta nueva (nunca encima de tus archivos).
pub fn start_restore(
    settings: BackupSettings,
    id: String,
    include: Option<String>,
) -> AppResult<String> {
    if !valid_snapshot_id(&id) {
        return Err(AppError::InvalidInput(
            "identificador de copia no válido".into(),
        ));
    }
    if let Some(inc) = &include
        && (!inc.starts_with('/') || inc.contains(".."))
    {
        return Err(AppError::InvalidInput("ruta a restaurar no válida".into()));
    }
    let home = dirs::home_dir().ok_or_else(|| AppError::Internal("sin HOME".into()))?;
    let stamp = chrono_like_stamp();
    let target = home
        .join("Restaurado")
        .join(format!("{stamp}-{}", &id[..8]));
    fs::create_dir_all(&target)?;
    let job = jobs::start("restore", "Restaurando…")?;
    let t = target.clone();
    std::thread::Builder::new()
        .name("restore".into())
        .spawn(move || {
            let mut args = vec![
                "restore".to_owned(),
                id,
                "--target".into(),
                t.display().to_string(),
            ];
            if let Some(inc) = include {
                args.push("--include".into());
                args.push(inc);
            }
            let refs: Vec<&str> = args.iter().map(String::as_str).collect();
            match run_restic(&settings, &refs) {
                Ok((true, _)) => job.finish(true, format!("Restaurado en {}", t.display())),
                Ok((false, out)) => job.finish(
                    false,
                    format!(
                        "No se pudo restaurar: {}",
                        out.lines().last().unwrap_or("").trim()
                    ),
                ),
                Err(e) => job.finish(false, e.to_string()),
            }
        })
        .map_err(|e| AppError::Internal(e.to_string()))?;
    Ok(target.display().to_string())
}

/// AAAA-MM-DD_HHMM en hora local (sin dependencias extra).
fn chrono_like_stamp() -> String {
    let out = Command::new("/usr/bin/date").arg("+%Y-%m-%d_%H%M").output();
    out.map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| crate::util::now_ms().to_string())
}

/// Comprueba la integridad del repositorio (solo lectura).
pub fn check(settings: &BackupSettings) -> AppResult<(bool, String)> {
    let (ok, out) = run_restic(settings, &["check"])?;
    let tail: Vec<&str> = out.lines().rev().take(6).collect();
    Ok((ok, tail.into_iter().rev().collect::<Vec<_>>().join("\n")))
}

// ── Programación (temporizador de systemd de usuario) ──

pub fn set_schedule(schedule: &str) -> AppResult<()> {
    let dir = dirs::config_dir()
        .ok_or_else(|| AppError::Internal("sin carpeta de configuración".into()))?
        .join("systemd/user");
    let systemctl = |args: &[&str]| {
        let status = Command::new("/usr/bin/systemctl")
            .arg("--user")
            .args(args)
            .stdin(Stdio::null())
            .status();
        // Habilita o deshabilita unidades: la lista guardada deja de valer.
        crate::infra::systemd::invalidate_unit_files();
        status
    };
    if schedule == "off" {
        let _ = systemctl(&["disable", "--now", &format!("{UNIT}.timer")]);
        let _ = fs::remove_file(dir.join(format!("{UNIT}.timer")));
        let _ = fs::remove_file(dir.join(format!("{UNIT}.service")));
        let _ = systemctl(&["daemon-reload"]);
        return Ok(());
    }
    let calendar = match schedule {
        "daily" => "daily",
        "weekly" => "weekly",
        _ => {
            return Err(AppError::InvalidInput(format!(
                "programación no válida: {schedule}"
            )));
        }
    };
    let exe = std::env::current_exe()?;
    let exe = exe.to_string_lossy();
    if exe.contains(char::is_whitespace) {
        return Err(AppError::InvalidInput(
            "la ruta del ejecutable contiene espacios".into(),
        ));
    }
    fs::create_dir_all(&dir)?;
    fs::write(
        dir.join(format!("{UNIT}.service")),
        format!(
            "[Unit]\nDescription=Copia de seguridad de tu carpeta personal (Admin Tasks, restic)\n\n[Service]\nType=oneshot\nExecStart={exe} --backup\nNice=19\nIOSchedulingClass=idle\nCPUSchedulingPolicy=batch\n"
        ),
    )?;
    fs::write(
        dir.join(format!("{UNIT}.timer")),
        format!(
            "[Unit]\nDescription=Copia de seguridad programada (Admin Tasks)\n\n[Timer]\nOnCalendar={calendar}\nPersistent=true\nRandomizedDelaySec=10min\n\n[Install]\nWantedBy=timers.target\n"
        ),
    )?;
    let _ = systemctl(&["daemon-reload"]);
    let ok = systemctl(&["enable", "--now", &format!("{UNIT}.timer")]).is_ok_and(|s| s.success());
    if ok {
        Ok(())
    } else {
        Err(AppError::Internal(
            "systemd no pudo activar el temporizador".into(),
        ))
    }
}

/// Modo línea de comandos (`admin-tasks --backup`, lo usa el temporizador).
pub fn run_cli(settings: &BackupSettings) -> i32 {
    let r = run_backup(settings, None);
    println!("{}", r.message);
    if !r.ok {
        let _ = notify_rust::Notification::new()
            .appname("Admin Tasks")
            .summary("La copia de seguridad falló")
            .body(&r.message)
            .icon("admin-tasks")
            .show();
    }
    i32::from(!r.ok)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_strong_passwords() {
        let a = generate_password().unwrap();
        let b = generate_password().unwrap();
        assert_eq!(a.len(), 32);
        assert_ne!(a, b);
    }

    #[test]
    fn builds_backup_args() {
        let s = BackupSettings {
            repo: "/media/x/copias".into(),
            ..Default::default()
        };
        let a = backup_args(&s);
        assert!(a.contains(&"--exclude-caches".to_owned()));
        assert!(a.contains(&"/media/x/copias".to_owned()));
        assert!(a.iter().any(|x| x.ends_with("/.cache")));
        let sep = a.iter().position(|x| x == "--").unwrap();
        assert_eq!(a[sep + 1], dirs::home_dir().unwrap().display().to_string());
    }

    #[test]
    fn validates_inputs() {
        assert!(valid_repo("/etc/copias").is_err());
        assert!(valid_repo("/media/../etc").is_err());
        assert!(valid_repo("relativa").is_err());
        assert!(valid_repo("/media/user/Datos/copias").is_ok());
        assert!(valid_snapshot_id("a1b2c3d4"));
        assert!(!valid_snapshot_id("a1b2;rm"));
    }
}

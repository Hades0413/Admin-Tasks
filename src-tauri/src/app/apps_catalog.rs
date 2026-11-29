//! Catálogo de aplicaciones para los modos: detecta cuáles están instaladas y en
//! marcha, y las cierra (o reabre) de forma ordenada.
//!
//! - **Instalada**: existe un lanzador `.desktop` que coincide con la entrada.
//! - **En marcha**: GNOME y Flatpak ejecutan cada app en su propio grupo de
//!   procesos (`app-gnome-<id>-<n>.scope`, `app-flatpak-<id>-<n>.scope`); se lee de
//!   `/proc/<pid>/cgroup`. Si se abrió desde una terminal, se usa el nombre de proceso.
//! - **Cerrar**: SIGTERM (cierre ordenado, como al apagar el equipo); nunca se
//!   fuerza sin que el usuario lo pida. Solo procesos del propio usuario.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::app::settings::Settings;
use crate::error::{AppError, AppResult};

const DEFAULT_CATALOG: &str = include_str!("../../resources/apps.toml");

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "lowercase")]
pub enum AppCategory {
    Game,
    Dev,
    General,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AppEntry {
    pub id: String,
    pub name: String,
    pub category: AppCategory,
    #[serde(default)]
    pub desktop: Vec<String>,
    #[serde(default)]
    pub processes: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct CatalogFile {
    #[serde(default)]
    app: Vec<AppEntry>,
}

/// Estado de una app del catálogo en este equipo (lo que ve la interfaz).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppStatus {
    pub id: String,
    pub name: String,
    pub category: AppCategory,
    pub installed: bool,
    pub running: bool,
    pub always_on: bool,
    /// Lanzador detectado (para reabrirla).
    pub desktop_id: Option<String>,
}

pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

fn valid_pattern(p: &str) -> bool {
    let core = p.strip_suffix('*').unwrap_or(p);
    !core.is_empty()
        && core.len() <= 128
        && core
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
}

pub fn parse(raw: &str) -> AppResult<Vec<AppEntry>> {
    let file: CatalogFile = toml::from_str(raw).map_err(|e| AppError::Config(e.to_string()))?;
    for a in &file.app {
        if !valid_id(&a.id) {
            return Err(AppError::Config(format!("id de app no válido: {:?}", a.id)));
        }
        if let Some(bad) = a.desktop.iter().find(|p| !valid_pattern(p)) {
            return Err(AppError::Config(format!(
                "lanzador no válido en {}: {bad:?}",
                a.id
            )));
        }
        if let Some(bad) = a
            .processes
            .iter()
            .find(|p| p.is_empty() || p.len() > 64 || p.contains('/'))
        {
            return Err(AppError::Config(format!(
                "proceso no válido en {}: {bad:?}",
                a.id
            )));
        }
    }
    Ok(file.app)
}

pub fn user_file() -> Option<PathBuf> {
    Settings::config_dir().map(|d| d.join("apps.toml"))
}

/// Catálogo por defecto + el del usuario (combinados por `id`).
pub fn load() -> AppResult<Vec<AppEntry>> {
    let mut apps = parse(DEFAULT_CATALOG)?;
    if let Some(path) = user_file().filter(|p| p.exists()) {
        for a in parse(&fs::read_to_string(&path)?)? {
            match apps.iter().position(|x| x.id == a.id) {
                Some(i) => apps[i] = a,
                None => apps.push(a),
            }
        }
    }
    Ok(apps)
}

// ── Lanzadores instalados ────────────────────────────────────────────────────

fn application_dirs() -> Vec<PathBuf> {
    let home = dirs::home_dir().unwrap_or_default();
    let mut dirs = vec![
        home.join(".local/share/applications"),
        home.join(".local/share/flatpak/exports/share/applications"),
        PathBuf::from("/var/lib/flatpak/exports/share/applications"),
        PathBuf::from("/var/lib/snapd/desktop/applications"),
    ];
    let data_dirs =
        std::env::var("XDG_DATA_DIRS").unwrap_or_else(|_| "/usr/local/share:/usr/share".into());
    dirs.extend(
        data_dirs
            .split(':')
            .filter(|d| !d.is_empty())
            .map(|d| Path::new(d).join("applications")),
    );
    dirs
}

/// Id de lanzador (sin `.desktop`) → ruta del archivo; el primero encontrado gana.
pub fn installed_desktops() -> BTreeMap<String, PathBuf> {
    let mut map = BTreeMap::new();
    for dir in application_dirs() {
        for e in fs::read_dir(&dir).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if let Some(stem) = name.strip_suffix(".desktop") {
                map.entry(stem.to_owned()).or_insert_with(|| e.path());
            }
        }
    }
    map
}

fn matches(pattern: &str, id: &str) -> bool {
    match pattern.strip_suffix('*') {
        Some(prefix) => id.starts_with(prefix),
        None => id == pattern,
    }
}

fn entry_matches_desktop(entry: &AppEntry, desktop_id: &str) -> bool {
    entry.desktop.iter().any(|p| matches(p, desktop_id))
}

// ── Procesos en marcha ───────────────────────────────────────────────────────

/// Decodifica los escapes `\xHH` de los nombres de unidad de systemd.
pub(crate) fn unescape_unit(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\'
            && bytes.get(i + 1) == Some(&b'x')
            && let Some(hex) = s.get(i + 2..i + 4)
            && let Ok(b) = u8::from_str_radix(hex, 16)
        {
            out.push(b);
            i += 4;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Id de app del grupo de procesos que GNOME o Flatpak crea para ella:
/// `app-gnome-org.keepassxc.KeePassXC-4146.scope` → `org.keepassxc.KeePassXC`.
pub(crate) fn app_id_from_unit(unit: &str) -> Option<String> {
    app_id_from_scope(unit)
}

/// `app-gnome-org.keepassxc.KeePassXC-4146.scope` → `org.keepassxc.KeePassXC`.
fn app_id_from_scope(unit: &str) -> Option<String> {
    let rest = unit
        .strip_prefix("app-gnome-")
        .or_else(|| unit.strip_prefix("app-flatpak-"))?;
    let rest = rest.strip_suffix(".scope")?;
    let (id, n) = rest.rsplit_once('-')?;
    n.chars()
        .all(|c| c.is_ascii_digit())
        .then(|| unescape_unit(id))
}

struct Proc {
    pid: u32,
    comm: String,
    scope_app: Option<String>,
}

fn own_processes() -> Vec<Proc> {
    let uid = unsafe { libc::getuid() };
    let me = std::process::id();
    fs::read_dir("/proc")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let pid: u32 = e.file_name().to_str()?.parse().ok()?;
            if pid == me || e.metadata().ok()?.uid() != uid {
                return None;
            }
            let dir = e.path();
            let comm = fs::read_to_string(dir.join("comm")).ok()?.trim().to_owned();
            let scope_app = fs::read_to_string(dir.join("cgroup")).ok().and_then(|c| {
                c.lines()
                    .filter_map(|l| l.rsplit('/').next())
                    .find_map(app_id_from_scope)
            });
            Some(Proc {
                pid,
                comm,
                scope_app,
            })
        })
        .collect()
}

/// `comm` del kernel se trunca a 15 caracteres.
fn comm_matches(comm: &str, name: &str) -> bool {
    let truncated: String = name.chars().take(15).collect();
    comm == truncated
}

/// PIDs de cada app del catálogo que esté en marcha.
fn running_pids(entries: &[AppEntry]) -> HashMap<String, Vec<u32>> {
    let mut out: HashMap<String, Vec<u32>> = HashMap::new();
    for p in own_processes() {
        let hit = entries.iter().find(|e| {
            p.scope_app
                .as_deref()
                .is_some_and(|id| entry_matches_desktop(e, id))
                || (p.scope_app.is_none() && e.processes.iter().any(|n| comm_matches(&p.comm, n)))
        });
        if let Some(e) = hit {
            out.entry(e.id.clone()).or_default().push(p.pid);
        }
    }
    out
}

/// Estado de todo el catálogo.
pub fn status(always_on: &[String]) -> AppResult<Vec<AppStatus>> {
    let entries = load()?;
    let desktops = installed_desktops();
    let running = running_pids(&entries);
    Ok(entries
        .iter()
        .map(|e| {
            let desktop_id = desktops
                .keys()
                .find(|id| entry_matches_desktop(e, id))
                .cloned();
            AppStatus {
                id: e.id.clone(),
                name: e.name.clone(),
                category: e.category,
                installed: desktop_id.is_some() || running.contains_key(&e.id),
                running: running.contains_key(&e.id),
                always_on: always_on.contains(&e.id),
                desktop_id,
            }
        })
        .collect())
}

// ── Acciones ─────────────────────────────────────────────────────────────────

fn signal(pids: &[u32], sig: i32) {
    for &pid in pids {
        // pid > 1 y del propio usuario (own_processes ya lo garantiza).
        if pid > 1 {
            unsafe {
                libc::kill(pid as libc::pid_t, sig);
            }
        }
    }
}

fn alive(pid: u32) -> bool {
    Path::new(&format!("/proc/{pid}")).exists()
}

/// Cierra de forma ordenada (SIGTERM) las apps indicadas y espera hasta
/// `wait`. Devuelve los ids que siguen abiertos (p. ej. con trabajo sin guardar).
pub async fn close(ids: &[String], wait: Duration) -> AppResult<Vec<String>> {
    let entries = load()?;
    let running = running_pids(&entries);
    let targets: Vec<(String, Vec<u32>)> = ids
        .iter()
        .filter_map(|id| running.get(id).map(|p| (id.clone(), p.clone())))
        .collect();
    for (_, pids) in &targets {
        signal(pids, libc::SIGTERM);
    }
    let start = Instant::now();
    loop {
        let still: Vec<String> = targets
            .iter()
            .filter(|(_, pids)| pids.iter().any(|&p| alive(p)))
            .map(|(id, _)| id.clone())
            .collect();
        if still.is_empty() || start.elapsed() >= wait {
            return Ok(still);
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

/// Cierre forzado (SIGKILL): solo cuando el usuario lo pide expresamente.
pub fn force_close(ids: &[String]) -> AppResult<()> {
    let entries = load()?;
    let running = running_pids(&entries);
    for id in ids {
        if let Some(pids) = running.get(id) {
            signal(pids, libc::SIGKILL);
        }
    }
    Ok(())
}

/// Reabre una app por su lanzador (`gio launch`, sin shell).
pub async fn launch(desktop_id: &str) -> AppResult<()> {
    if !valid_pattern(desktop_id) || desktop_id.ends_with('*') {
        return Err(AppError::InvalidInput("lanzador no válido".into()));
    }
    let path = installed_desktops()
        .remove(desktop_id)
        .ok_or_else(|| AppError::NotFound(format!("lanzador {desktop_id}")))?;
    let out = crate::app::toolchains::run_program(
        Path::new("/usr/bin/gio"),
        &["launch", &path.display().to_string()],
        Duration::from_secs(15),
    )
    .await?;
    if out.success {
        Ok(())
    } else {
        Err(AppError::Internal(out.output))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_catalog_is_valid() {
        let apps = parse(DEFAULT_CATALOG).unwrap();
        assert!(
            apps.iter()
                .any(|a| a.id == "steam" && a.category == AppCategory::Game)
        );
        assert!(
            apps.iter()
                .any(|a| a.id == "vscode" && a.category == AppCategory::Dev)
        );
        assert!(
            apps.iter()
                .any(|a| a.id == "discord" && a.category == AppCategory::General)
        );
        let mut ids: Vec<&str> = apps.iter().map(|a| a.id.as_str()).collect();
        ids.sort();
        let n = ids.len();
        ids.dedup();
        assert_eq!(n, ids.len(), "ids repetidos");
    }

    #[test]
    fn rejects_bad_entries() {
        assert!(parse("[[app]]\nid=\"Bad\"\nname=\"x\"\ncategory=\"game\"").is_err());
        assert!(
            parse("[[app]]\nid=\"x\"\nname=\"x\"\ncategory=\"game\"\ndesktop=[\"../evil\"]")
                .is_err()
        );
        assert!(
            parse("[[app]]\nid=\"x\"\nname=\"x\"\ncategory=\"game\"\nprocesses=[\"/bin/sh\"]")
                .is_err()
        );
        assert!(parse("[[app]]\nid=\"x\"\nname=\"x\"\ncategory=\"otra\"").is_err());
        assert!(parse("[[app]]\nid=\"x\"\nname=\"x\"\ncategory=\"game\"\nrun=\"rm\"").is_err());
    }

    #[test]
    fn scope_names() {
        assert_eq!(
            app_id_from_scope("app-gnome-org.keepassxc.KeePassXC-4146.scope").as_deref(),
            Some("org.keepassxc.KeePassXC")
        );
        assert_eq!(
            app_id_from_scope("app-flatpak-com.valvesoftware.Steam-1234.scope").as_deref(),
            Some("com.valvesoftware.Steam")
        );
        assert_eq!(
            app_id_from_scope("app-gnome-gnome\\x2dkeyring\\x2dsecrets-2540.scope").as_deref(),
            Some("gnome-keyring-secrets")
        );
        assert_eq!(
            app_id_from_scope("app-gnome-Admin\\x20Tasks-84625.scope").as_deref(),
            Some("Admin Tasks")
        );
        assert_eq!(app_id_from_scope("session-2.scope"), None);
        assert_eq!(app_id_from_scope("app-gnome-foo-bar.scope"), None);
    }

    #[test]
    #[ignore = "lee el equipo real: cargo test -- --ignored --nocapture"]
    fn detects_this_machine() {
        for a in status(&[]).unwrap().iter().filter(|a| a.installed) {
            println!(
                "{:<22} {:?}  en marcha={:<5} lanzador={:?}",
                a.id, a.category, a.running, a.desktop_id
            );
        }
    }

    #[test]
    fn patterns() {
        assert!(matches("jetbrains-*", "jetbrains-pycharm-af48"));
        assert!(!matches("jetbrains-*", "pycharm"));
        assert!(matches("code", "code"));
        assert!(!matches("code", "code-url-handler"));
        assert!(comm_matches("steamwebhelper", "steamwebhelper"));
        assert!(comm_matches("com.docker.back", "com.docker.backend"));
    }
}

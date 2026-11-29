//! Historial de acciones con deshacer.
//!
//! Cada cambio que hace Admin Tasks en el equipo (instalar, montar al iniciar,
//! grupos, servicios, apps al iniciar…) se anota en
//! `~/.local/share/admin-tasks/actions.jsonl`. Si la acción tiene inversa
//! **y realmente cambió algo** (p. ej. el paquete no estaba instalado antes), se
//! guarda cómo deshacerla. Deshacer vuelve a validar todo: la inversa es otra
//! tarea de la misma lista cerrada, nunca un comando libre.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::error::{AppError, AppResult};
use crate::helper::TaskReport;

const MAX_ENTRIES: usize = 500;
static LOCK: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ActionEntry {
    /// Marca de tiempo en ms (también identifica la entrada).
    pub id: u64,
    pub title: String,
    /// Identificador técnico de la acción (`apt-install:htop`, `service:…`).
    pub action: String,
    pub ok: bool,
    /// Cómo deshacerla (otra acción validable), si se puede.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undo: Option<String>,
    #[serde(default)]
    pub undone: bool,
}

fn log_path() -> Option<PathBuf> {
    dirs::data_dir().map(|d| d.join("admin-tasks/actions.jsonl"))
}

fn read_entries(path: &Path) -> Vec<ActionEntry> {
    fs::read_to_string(path)
        .map(|t| {
            t.lines()
                .filter_map(|l| serde_json::from_str(l).ok())
                .collect()
        })
        .unwrap_or_default()
}

fn write_entries(path: &Path, entries: &[ActionEntry]) -> AppResult<()> {
    let text: String = entries
        .iter()
        .filter_map(|e| serde_json::to_string(e).ok())
        .map(|l| l + "\n")
        .collect();
    let tmp = path.with_extension("jsonl.tmp");
    fs::write(&tmp, text)?;
    fs::rename(tmp, path)?;
    Ok(())
}

/// Anota una acción. Nunca falla hacia fuera: el historial es secundario.
pub fn record(title: &str, action: &str, ok: bool, undo: Option<String>) {
    let Some(path) = log_path() else { return };
    let _g = LOCK.lock();
    let entry = ActionEntry {
        id: crate::util::now_ms(),
        title: title.to_owned(),
        action: action.to_owned(),
        ok,
        undo: if ok { undo } else { None },
        undone: false,
    };
    let append = || -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let mut f = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)?;
        writeln!(f, "{}", serde_json::to_string(&entry).unwrap_or_default())
    };
    if let Err(e) = append() {
        tracing::warn!("historial de acciones: {e}");
        return;
    }
    // Recorte ocasional para que el archivo no crezca sin límite.
    let entries = read_entries(&path);
    if entries.len() > MAX_ENTRIES + 50 {
        let _ = write_entries(&path, &entries[entries.len() - MAX_ENTRIES..]);
    }
}

/// Las más recientes primero.
pub fn list() -> Vec<ActionEntry> {
    let Some(path) = log_path() else {
        return Vec::new();
    };
    let _g = LOCK.lock();
    let mut v = read_entries(&path);
    v.reverse();
    v
}

pub fn get(id: u64) -> AppResult<ActionEntry> {
    list()
        .into_iter()
        .find(|e| e.id == id)
        .ok_or_else(|| AppError::NotFound(format!("acción {id}")))
}

pub fn mark_undone(id: u64) -> AppResult<()> {
    let path = log_path().ok_or_else(|| AppError::Internal("sin carpeta de datos".into()))?;
    let _g = LOCK.lock();
    let mut entries = read_entries(&path);
    for e in entries.iter_mut().filter(|e| e.id == id) {
        e.undone = true;
    }
    write_entries(&path, &entries)
}

pub fn clear() -> AppResult<()> {
    let Some(path) = log_path() else {
        return Ok(());
    };
    let _g = LOCK.lock();
    match fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

// ── Tareas del helper ──

/// Tareas de solo lectura: no se anotan.
fn read_only(task: &str) -> bool {
    let head = task.split(':').next().unwrap_or(task);
    matches!(
        head,
        "lynis" | "rkhunter" | "smart" | "sudo-audit" | "timeshift-list"
    )
}

fn dpkg_installed(pkg: &str) -> bool {
    Command::new("/usr/bin/dpkg-query")
        .args(["-W", "-f=${db:Status-Status}", pkg])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .is_ok_and(|o| o.stdout == b"installed")
}

fn user_in_group(user: &str, group: &str) -> bool {
    Command::new("/usr/bin/id")
        .args(["-nG", user])
        .stdin(Stdio::null())
        .output()
        .is_ok_and(|o| {
            String::from_utf8_lossy(&o.stdout)
                .split_whitespace()
                .any(|g| g == group)
        })
}

fn fstab_has(uuid: &str) -> bool {
    fs::read_to_string("/etc/fstab").is_ok_and(|t| {
        t.lines()
            .any(|l| !l.trim_start().starts_with('#') && l.contains(&format!("UUID={uuid}")))
    })
}

fn current_label(part: &str) -> Option<String> {
    let out = Command::new("/usr/bin/lsblk")
        .args(["-no", "LABEL", &format!("/dev/{part}")])
        .stdin(Stdio::null())
        .output()
        .ok()?;
    let l = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    (!l.is_empty()
        && l.len() <= 16
        && l.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'))
    .then_some(l)
}

/// Inversa de una tarea del helper según el estado **antes** de ejecutarla.
/// `None` si no se puede deshacer o si la tarea no cambiaría nada.
pub fn root_undo(task: &str) -> Option<String> {
    let (head, arg) = task.split_once(':').unwrap_or((task, ""));
    match head {
        "apt-install" if !dpkg_installed(arg) => Some(format!("apt-purge:{arg}")),
        "apt-purge" if dpkg_installed(arg) => Some(format!("apt-install:{arg}")),
        "fstab-add" if !fstab_has(arg) => Some(format!("fstab-remove:{arg}")),
        "fstab-remove" if fstab_has(arg) => Some(format!("fstab-add:{arg}")),
        // Por número de serie (discos que udev no detecta): siempre es una
        // entrada nueva, porque el helper rechaza duplicados.
        "fstab-add-dev" => Some(format!("fstab-remove-dev:{arg}")),
        "fstab-remove-dev" => Some(format!("fstab-add-dev:{arg}")),
        "group-add" | "group-remove" => {
            let (user, group) = arg.split_once(':')?;
            let member = user_in_group(user, group);
            match (head, member) {
                ("group-add", false) => Some(format!("group-remove:{arg}")),
                ("group-remove", true) => Some(format!("group-add:{arg}")),
                _ => None,
            }
        }
        "user-lock" => Some(format!("user-unlock:{arg}")),
        "user-unlock" => Some(format!("user-lock:{arg}")),
        "flatpak-remove" => Some(format!("flatpak-install:{arg}")),
        // Volver al nombre anterior (si se conoce: udev puede no detectarlo).
        "disk-label" => {
            let part = arg.split(':').next()?;
            let old = current_label(part)?;
            Some(format!("disk-label:{part}:{old}"))
        }
        _ => None,
    }
}

/// Inversas calculadas antes de lanzar un lote de tareas del helper.
pub fn plan_root(tasks: &[String]) -> Vec<Option<String>> {
    tasks.iter().map(|t| root_undo(t)).collect()
}

/// Anota los resultados de un lote del helper junto con sus inversas.
pub fn record_root(tasks: &[String], undos: &[Option<String>], reports: &[TaskReport]) {
    for r in reports {
        if read_only(&r.task) {
            continue;
        }
        let undo = tasks
            .iter()
            .position(|t| *t == r.task)
            .and_then(|i| undos.get(i).cloned().flatten());
        record(&r.message, &r.task, r.ok, undo);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_only_tasks_are_not_logged() {
        assert!(read_only("smart:sda"));
        assert!(read_only("timeshift-list"));
        assert!(!read_only("apt-install:htop"));
    }

    #[test]
    fn inverses_only_when_reversible() {
        assert_eq!(root_undo("user-lock:ana"), Some("user-unlock:ana".into()));
        assert_eq!(
            root_undo("flatpak-remove:org.gnome.Boxes"),
            Some("flatpak-install:org.gnome.Boxes".into())
        );
        assert_eq!(
            root_undo("fstab-add-dev:sda1"),
            Some("fstab-remove-dev:sda1".into())
        );
        assert_eq!(root_undo("apt-clean"), None);
        assert_eq!(root_undo("system-update"), None);
        // Un paquete que ya está instalado no se desinstala al deshacer
        assert_eq!(root_undo("apt-install:dpkg"), None);
        assert_eq!(
            root_undo("apt-install:paquete-que-no-existe-xyz"),
            Some("apt-purge:paquete-que-no-existe-xyz".into())
        );
    }

    #[test]
    fn entries_round_trip() {
        let e = ActionEntry {
            id: 1,
            title: "htop instalado".into(),
            action: "apt-install:htop".into(),
            ok: true,
            undo: Some("apt-purge:htop".into()),
            undone: false,
        };
        let line = serde_json::to_string(&e).unwrap();
        assert_eq!(serde_json::from_str::<ActionEntry>(&line).unwrap(), e);
        // Entradas antiguas sin campos opcionales
        let old: ActionEntry =
            serde_json::from_str(r#"{"id":2,"title":"x","action":"y","ok":false}"#).unwrap();
        assert!(old.undo.is_none() && !old.undone);
    }
}

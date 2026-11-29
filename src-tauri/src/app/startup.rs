//! Aplicaciones que arrancan con la sesión (especificación XDG Autostart).
//!
//! Las entradas del sistema (`/etc/xdg/autostart`) nunca se modifican: para
//! desactivarlas se crea una copia en `~/.config/autostart` con
//! `X-GNOME-Autostart-enabled=false`, que es lo que hace GNOME Tweaks.

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::error::{AppError, AppResult};

const SYSTEM_DIR: &str = "/etc/xdg/autostart";
const SELF_FILE: &str = "admin-tasks.desktop";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StartupApp {
    pub file: String,
    pub name: String,
    pub comment: String,
    pub exec: String,
    pub enabled: bool,
    /// "system", "user" o "override" (entrada del sistema modificada por el usuario).
    pub origin: &'static str,
    pub running: bool,
    /// Se muestra solo en otros escritorios (KDE, XFCE…): no afecta a GNOME.
    pub other_desktop: bool,
    /// Componente interno del escritorio (NoDisplay / gestionado por systemd):
    /// la app oficial de GNOME tampoco los muestra.
    pub system_component: bool,
}

fn user_dir() -> AppResult<PathBuf> {
    dirs::config_dir()
        .map(|d| d.join("autostart"))
        .ok_or_else(|| AppError::Internal("sin carpeta de configuración".into()))
}

fn parse(content: &str) -> BTreeMap<String, String> {
    let mut in_entry = false;
    let mut map = BTreeMap::new();
    for line in content.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_entry = line == "[Desktop Entry]";
            continue;
        }
        if in_entry && let Some((k, v)) = line.split_once('=') {
            map.entry(k.trim().to_owned())
                .or_insert_with(|| v.trim().to_owned());
        }
    }
    map
}

fn is_enabled(e: &BTreeMap<String, String>) -> bool {
    let truthy = |k: &str| e.get(k).is_some_and(|v| v.eq_ignore_ascii_case("true"));
    let falsy = |k: &str| e.get(k).is_some_and(|v| v.eq_ignore_ascii_case("false"));
    !truthy("Hidden") && !falsy("X-GNOME-Autostart-enabled")
}

fn current_desktops() -> Vec<String> {
    std::env::var("XDG_CURRENT_DESKTOP")
        .unwrap_or_default()
        .split(':')
        .map(str::to_owned)
        .collect()
}

fn shown_here(e: &BTreeMap<String, String>, desktops: &[String]) -> bool {
    let list = |k: &str| {
        e.get(k).map(|v| {
            v.split(';')
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
    };
    if let Some(only) = list("OnlyShowIn") {
        return only.iter().any(|d| desktops.contains(d));
    }
    if let Some(not) = list("NotShowIn") {
        return !not.iter().any(|d| desktops.contains(d));
    }
    true
}

fn running_names() -> HashSet<String> {
    fs::read_dir("/proc")
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| {
            e.file_name()
                .to_string_lossy()
                .chars()
                .all(|c| c.is_ascii_digit())
        })
        .filter_map(|e| {
            fs::read_to_string(e.path().join("comm"))
                .ok()
                .map(|c| c.trim().to_owned())
        })
        .collect()
}

fn exec_binary(exec: &str) -> String {
    let first = exec
        .split_whitespace()
        .find(|t| !t.contains('=') && *t != "env")
        .unwrap_or_default();
    let base = Path::new(first.trim_matches('"'))
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    base.chars().take(15).collect()
}

pub fn list() -> AppResult<Vec<StartupApp>> {
    let user_dir = user_dir()?;
    let desktops = current_desktops();
    let running = running_names();
    let mut files: BTreeMap<String, (Option<PathBuf>, Option<PathBuf>)> = BTreeMap::new();
    for (dir, is_user) in [(PathBuf::from(SYSTEM_DIR), false), (user_dir, true)] {
        for e in fs::read_dir(&dir).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if !name.ends_with(".desktop") {
                continue;
            }
            let slot = files.entry(name).or_default();
            if is_user {
                slot.1 = Some(e.path())
            } else {
                slot.0 = Some(e.path())
            }
        }
    }

    let mut apps: Vec<StartupApp> = files
        .into_iter()
        .filter_map(|(file, (system, user))| {
            let path = user.as_ref().or(system.as_ref())?;
            let entry = parse(&fs::read_to_string(path).ok()?);
            let exec = entry.get("Exec").cloned().unwrap_or_default();
            Some(StartupApp {
                name: entry
                    .get("Name")
                    .cloned()
                    .unwrap_or_else(|| file.trim_end_matches(".desktop").to_owned()),
                comment: entry.get("Comment").cloned().unwrap_or_default(),
                enabled: is_enabled(&entry),
                origin: match (system.is_some(), user.is_some()) {
                    (true, true) => "override",
                    (false, true) => "user",
                    _ => "system",
                },
                running: running.contains(&exec_binary(&exec)),
                other_desktop: !shown_here(&entry, &desktops),
                system_component: ["NoDisplay", "X-GNOME-HiddenUnderSystemd"].iter().any(|k| {
                    entry
                        .get(*k)
                        .is_some_and(|v| v.eq_ignore_ascii_case("true"))
                }),
                exec,
                file,
            })
        })
        .collect();
    apps.sort_by_key(|a| {
        (
            a.other_desktop,
            a.system_component,
            a.origin == "system",
            a.name.to_lowercase(),
        )
    });
    Ok(apps)
}

fn validate_file(file: &str) -> AppResult<()> {
    let ok = file.ends_with(".desktop")
        && file.len() < 200
        && file
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-@+".contains(c))
        && !file.starts_with('.');
    if ok {
        Ok(())
    } else {
        Err(AppError::InvalidInput(format!(
            "nombre de entrada no válido: {file}"
        )))
    }
}

/// Activa o desactiva una entrada sin tocar los archivos del sistema.
pub fn set_enabled(file: &str, enabled: bool) -> AppResult<()> {
    validate_file(file)?;
    let user_dir = user_dir()?;
    let user_path = user_dir.join(file);
    let source = if user_path.exists() {
        user_path.clone()
    } else {
        Path::new(SYSTEM_DIR).join(file)
    };
    let content = fs::read_to_string(&source).map_err(|_| AppError::NotFound(file.to_owned()))?;

    let mut out = Vec::new();
    let mut in_entry = false;
    let mut wrote = false;
    for line in content.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            if in_entry && !wrote {
                out.push(format!("X-GNOME-Autostart-enabled={enabled}"));
                wrote = true;
            }
            in_entry = t == "[Desktop Entry]";
        } else if in_entry
            && (t.starts_with("X-GNOME-Autostart-enabled=") || t.starts_with("Hidden="))
        {
            continue;
        }
        out.push(line.to_owned());
    }
    if !wrote {
        out.push(format!("X-GNOME-Autostart-enabled={enabled}"));
    }
    fs::create_dir_all(&user_dir)?;
    fs::write(&user_path, out.join("\n") + "\n")?;
    Ok(())
}

/// Elimina la personalización del usuario (vuelve al comportamiento del sistema).
pub fn reset(file: &str) -> AppResult<()> {
    validate_file(file)?;
    if !Path::new(SYSTEM_DIR).join(file).exists() {
        return Err(AppError::InvalidInput(
            "solo se pueden restablecer entradas del sistema".into(),
        ));
    }
    let path = user_dir()?.join(file);
    if path.exists() {
        fs::remove_file(path)?;
    }
    Ok(())
}

/// Arranque de Admin Tasks con la sesión (minimizado en la bandeja).
pub fn set_self_autostart(enabled: bool) -> AppResult<()> {
    let path = user_dir()?.join(SELF_FILE);
    if !enabled {
        if path.exists() {
            fs::remove_file(path)?;
        }
        return Ok(());
    }
    let exe = std::env::current_exe()?;
    let exe = exe.to_string_lossy();
    if exe.contains(char::is_whitespace) || exe.contains('"') {
        return Err(AppError::InvalidInput(
            "la ruta del ejecutable contiene espacios".into(),
        ));
    }
    let content = format!(
        "[Desktop Entry]\nType=Application\nName=Admin Tasks\nComment=Administrador de tareas (en la bandeja)\nExec={exe} --minimized\nIcon=admin-tasks\nX-GNOME-Autostart-enabled=true\nX-GNOME-Autostart-Delay=5\n"
    );
    fs::create_dir_all(path.parent().unwrap_or(Path::new(".")))?;
    fs::write(path, content)?;
    Ok(())
}

pub fn self_autostart_enabled() -> bool {
    user_dir()
        .map(|d| d.join(SELF_FILE))
        .is_ok_and(|p| p.exists() && fs::read_to_string(&p).is_ok_and(|c| is_enabled(&parse(&c))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enabled_flags() {
        assert!(is_enabled(&parse("[Desktop Entry]\nName=A\n")));
        assert!(!is_enabled(&parse("[Desktop Entry]\nHidden=true\n")));
        assert!(!is_enabled(&parse(
            "[Desktop Entry]\nX-GNOME-Autostart-enabled=false\n"
        )));
        // Claves de otras secciones no cuentan.
        assert!(is_enabled(&parse(
            "[Desktop Entry]\nName=A\n[Desktop Action x]\nHidden=true\n"
        )));
    }

    #[test]
    fn desktop_filters() {
        let gnome = vec!["ubuntu".to_owned(), "GNOME".to_owned()];
        assert!(!shown_here(
            &parse("[Desktop Entry]\nOnlyShowIn=KDE;\n"),
            &gnome
        ));
        assert!(shown_here(
            &parse("[Desktop Entry]\nOnlyShowIn=GNOME;Unity;\n"),
            &gnome
        ));
        assert!(!shown_here(
            &parse("[Desktop Entry]\nNotShowIn=GNOME;\n"),
            &gnome
        ));
    }

    #[test]
    fn exec_names() {
        assert_eq!(exec_binary("/usr/bin/keepassxc --minimized"), "keepassxc");
        assert_eq!(
            exec_binary("env GDK_BACKEND=x11 /opt/app/very-long-binary-name"),
            "very-long-binar"
        );
    }

    #[test]
    fn file_validation() {
        assert!(validate_file("org.keepassxc.KeePassXC.desktop").is_ok());
        for bad in ["../x.desktop", "a b.desktop", "x.sh", ".hidden.desktop"] {
            assert!(validate_file(bad).is_err(), "{bad}");
        }
    }
}

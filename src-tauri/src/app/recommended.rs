//! Herramientas recomendadas: catálogo cerrado (`resources/recommended.toml`)
//! con su estado en este equipo e instalación desde fuentes oficiales.

use std::collections::HashSet;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::app::{action_log, toolchains::run_program};
use crate::error::{AppError, AppResult};
use crate::helper::TaskReport;

const CATALOG: &str = include_str!("../../resources/recommended.toml");

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct ToolDef {
    id: String,
    name: String,
    group: String,
    #[serde(default)]
    apt: Option<String>,
    #[serde(default)]
    flatpak: Option<String>,
    why: String,
}

#[derive(Debug, Deserialize)]
struct CatalogFile {
    tool: Vec<ToolDef>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecommendedTool {
    pub id: String,
    pub name: String,
    pub group: String,
    pub why: String,
    /// "apt" o "flatpak"
    pub source: &'static str,
    pub package: String,
    pub installed: bool,
}

fn catalog() -> AppResult<Vec<ToolDef>> {
    let file: CatalogFile = toml::from_str(CATALOG).map_err(|e| AppError::Config(e.to_string()))?;
    for t in &file.tool {
        let ok = match (&t.apt, &t.flatpak) {
            (Some(p), None) => crate::util::validate::package_name(p),
            (None, Some(f)) => crate::util::validate::flatpak_id(f),
            _ => false,
        };
        if !ok {
            return Err(AppError::Config(format!(
                "herramienta mal definida: {}",
                t.id
            )));
        }
    }
    Ok(file.tool)
}

/// Paquetes apt instalados de la lista (una sola llamada a dpkg-query).
fn installed_debs(pkgs: &[&str]) -> HashSet<String> {
    if pkgs.is_empty() {
        return HashSet::new();
    }
    Command::new("/usr/bin/dpkg-query")
        .args(["-W", "-f=${Package} ${db:Status-Status}\n"])
        .args(pkgs)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .filter_map(|l| l.strip_suffix(" installed"))
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

fn installed_flatpaks() -> HashSet<String> {
    if !Path::new("/usr/bin/flatpak").exists() {
        return HashSet::new();
    }
    Command::new("/usr/bin/flatpak")
        .args(["list", "--app", "--columns=application"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .map(|l| l.trim().to_owned())
                .collect()
        })
        .unwrap_or_default()
}

pub fn list() -> AppResult<Vec<RecommendedTool>> {
    let defs = catalog()?;
    let debs: Vec<&str> = defs.iter().filter_map(|t| t.apt.as_deref()).collect();
    let debs = installed_debs(&debs);
    let flats = installed_flatpaks();
    Ok(defs
        .into_iter()
        .map(|t| {
            let (source, package, installed) = match (t.apt, t.flatpak) {
                (Some(p), _) => ("apt", p.clone(), debs.contains(&p)),
                (_, Some(f)) => ("flatpak", f.clone(), flats.contains(&f)),
                _ => unreachable!("validado en catalog()"),
            };
            RecommendedTool {
                id: t.id,
                name: t.name,
                group: t.group,
                why: t.why,
                source,
                package,
                installed,
            }
        })
        .collect())
}

/// Tarea del helper para instalar una herramienta apt del catálogo, o `None`
/// si es un Flatpak (se instala sin root con [`flatpak`]).
pub fn resolve(id: &str) -> AppResult<(Option<String>, Option<String>)> {
    let t = catalog()?
        .into_iter()
        .find(|t| t.id == id)
        .ok_or_else(|| AppError::NotFound(format!("herramienta {id}")))?;
    Ok((t.apt.map(|p| format!("apt-install:{p}")), t.flatpak))
}

/// Instala o desinstala un Flatpak de Flathub (flatpak pide permiso él mismo).
pub async fn flatpak(id: &str, install: bool) -> AppResult<TaskReport> {
    if !crate::util::validate::flatpak_id(id) {
        return Err(AppError::InvalidInput(format!(
            "id de Flatpak no válido: {id}"
        )));
    }
    let args: Vec<&str> = if install {
        vec!["install", "-y", "--noninteractive", "flathub", id]
    } else {
        vec!["uninstall", "-y", "--noninteractive", id]
    };
    let out = run_program(
        Path::new("/usr/bin/flatpak"),
        &args,
        Duration::from_secs(30 * 60),
    )
    .await?;
    let (task, msg, undo) = if install {
        (
            format!("flatpak-install:{id}"),
            if out.success {
                format!("{id} instalado")
            } else {
                format!("No se pudo instalar {id}")
            },
            Some(format!("flatpak-uninstall:{id}")),
        )
    } else {
        (
            format!("flatpak-uninstall:{id}"),
            if out.success {
                format!("{id} desinstalado")
            } else {
                format!("No se pudo desinstalar {id}")
            },
            Some(format!("flatpak-install:{id}")),
        )
    };
    action_log::record(&msg, &task, out.success, undo);
    Ok(TaskReport {
        task,
        ok: out.success,
        message: msg,
        freed_bytes: 0,
        kept_back: 0,
        output: out.output,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_is_valid() {
        let c = catalog().unwrap();
        assert!(c.len() >= 10);
        let ids: HashSet<_> = c.iter().map(|t| &t.id).collect();
        assert_eq!(ids.len(), c.len(), "ids repetidos");
        assert!(resolve("timeshift").unwrap().0.as_deref() == Some("apt-install:timeshift"));
        assert!(resolve("flatseal").unwrap().1.is_some());
        assert!(resolve("nope").is_err());
    }

    #[test]
    fn flatpak_ids() {
        assert!(crate::util::validate::flatpak_id(
            "com.github.tchx84.Flatseal"
        ));
        assert!(!crate::util::validate::flatpak_id("flatseal"));
        assert!(!crate::util::validate::flatpak_id("com.x.y;rm"));
        assert!(!crate::util::validate::flatpak_id("--system.a.b"));
    }
}

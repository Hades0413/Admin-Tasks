//! Herramientas de solo detección (y limpieza de versiones de tu carpeta):
//! Python, Go, Flutter, Maven, distribuciones del wrapper de Gradle y mise.

use std::fs;
use std::path::{Path, PathBuf};

use super::common::{dir_size, file_name, first_version, home, remove_version_dir, subdirs};
use super::{ToolAction, Toolchain, ToolchainInfo, VersionInfo, ok, unsupported};
use crate::error::{AppError, AppResult};
use crate::helper::TaskReport;

fn version_entry(dir: &Path, label: String, version: String, removable: bool) -> VersionInfo {
    VersionInfo {
        id: dir.display().to_string(),
        label,
        version,
        path: dir.display().to_string(),
        size_bytes: Some(dir_size(dir)),
        removable,
        ..Default::default()
    }
}

/// Raíces (en tu carpeta personal) donde se permite borrar versiones de cada herramienta.
fn removable_roots(tool: &str) -> Vec<PathBuf> {
    let h = home();
    match tool {
        "python" => vec![h.join(".pyenv/versions"), h.join(".local/share/uv/python")],
        "go" => vec![h.join("sdk")],
        "gradle" => vec![h.join(".gradle/wrapper/dists")],
        "mise" => vec![h.join(".local/share/mise/installs")],
        _ => vec![],
    }
}

pub async fn perform(tool: &str, action: ToolAction, target: &str) -> AppResult<TaskReport> {
    if tool == "mise" && action == ToolAction::Prune {
        return prune_mise().await;
    }
    if action != ToolAction::Uninstall {
        return Err(unsupported(tool, action));
    }
    let path = PathBuf::from(target);
    // mise guarda <herramienta>/<versión>: la raíz permitida es el directorio de la herramienta.
    let root = removable_roots(tool)
        .into_iter()
        .flat_map(|r| if tool == "mise" { subdirs(&r) } else { vec![r] })
        .find(|r| path.parent() == Some(r.as_path()))
        .ok_or_else(|| {
            AppError::InvalidInput("esa versión no se puede borrar desde aquí".into())
        })?;
    let freed = remove_version_dir(&path, &root)?;
    let mut r = ok(tool, format!("{} eliminado", file_name(&path)));
    r.freed_bytes = freed;
    Ok(r)
}

pub struct Python;

impl Toolchain for Python {
    fn detect(&self) -> Option<ToolchainInfo> {
        let mut versions: Vec<VersionInfo> = fs::read_dir("/usr/bin")
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let n = e.file_name().to_string_lossy().into_owned();
                let v = n.strip_prefix("python")?.to_owned();
                (v.starts_with("3.") && v[2..].chars().all(|c| c.is_ascii_digit())).then_some(v)
            })
            .map(|v| VersionInfo {
                id: format!("/usr/bin/python{v}"),
                label: format!("Python {v} (sistema)"),
                version: v.clone(),
                path: format!("/usr/bin/python{v}"),
                ..Default::default()
            })
            .collect();
        for root in removable_roots("python") {
            versions.extend(
                subdirs(&root).iter().map(|d| {
                    version_entry(d, format!("Python {}", file_name(d)), file_name(d), true)
                }),
            );
        }
        let current = fs::canonicalize("/usr/bin/python3")
            .ok()
            .map(|p| file_name(&p));
        for v in &mut versions {
            v.is_current = current.as_deref().is_some_and(|c| v.path.ends_with(c));
        }
        (!versions.is_empty()).then(|| ToolchainInfo {
            id: "python",
            name: "Python",
            manager: if home().join(".pyenv").exists() { "pyenv / sistema".into() } else { "sistema".into() },
            current,
            versions,
            notes: vec!["No cambies el python3 del sistema: Ubuntu depende de él. Usa venv, uv o pyenv por proyecto.".into()],
            ..Default::default()
        })
    }
}

pub struct Go;

impl Toolchain for Go {
    fn detect(&self) -> Option<ToolchainInfo> {
        let mut versions = Vec::new();
        let system = Path::new("/usr/local/go");
        if system.join("bin/go").exists() {
            let v = fs::read_to_string(system.join("VERSION"))
                .ok()
                .and_then(|s| first_version(&s))
                .unwrap_or_default();
            versions.push(version_entry(system, format!("Go {v}"), v, false));
        }
        for d in subdirs(&home().join("sdk"))
            .into_iter()
            .filter(|d| file_name(d).starts_with("go"))
        {
            let v = file_name(&d).trim_start_matches("go").to_owned();
            versions.push(version_entry(&d, format!("Go {v}"), v, true));
        }
        (!versions.is_empty()).then(|| ToolchainInfo {
            id: "go",
            name: "Go",
            manager: "/usr/local/go · ~/sdk".into(),
            versions,
            ..Default::default()
        })
    }
}

pub struct Flutter;

impl Toolchain for Flutter {
    fn detect(&self) -> Option<ToolchainInfo> {
        let candidates = [
            PathBuf::from("/opt/flutter"),
            home().join("flutter"),
            home().join("development/flutter"),
            home().join("snap/flutter/common/flutter"),
        ];
        let versions: Vec<VersionInfo> = candidates
            .iter()
            .filter(|d| d.join("bin/flutter").exists())
            .map(|d| {
                let json = fs::read_to_string(d.join("bin/cache/flutter.version.json"))
                    .unwrap_or_default();
                let v = serde_json::from_str::<serde_json::Value>(&json)
                    .ok()
                    .and_then(|j| {
                        j.get("frameworkVersion")
                            .and_then(|x| x.as_str())
                            .map(str::to_owned)
                    })
                    .unwrap_or_else(|| "?".into());
                let mut e = version_entry(d, format!("Flutter {v}"), v, false);
                e.is_current = true;
                e
            })
            .collect();
        (!versions.is_empty()).then(|| ToolchainInfo {
            id: "flutter",
            name: "Flutter",
            manager: "SDK".into(),
            versions,
            notes: vec![
                "Actualiza con «flutter upgrade» o cambia de canal con «flutter channel».".into(),
            ],
            ..Default::default()
        })
    }
}

pub struct Maven;

impl Toolchain for Maven {
    fn detect(&self) -> Option<ToolchainInfo> {
        let mut versions = Vec::new();
        for root in [PathBuf::from("/opt/maven"), PathBuf::from("/opt")] {
            for d in subdirs(&root)
                .into_iter()
                .filter(|d| file_name(d).starts_with("apache-maven-") && d.join("bin/mvn").exists())
            {
                let v = file_name(&d).trim_start_matches("apache-maven-").to_owned();
                versions.push(version_entry(&d, format!("Maven {v}"), v, false));
            }
        }
        if Path::new("/usr/share/maven/bin/mvn").exists() {
            versions.push(version_entry(
                Path::new("/usr/share/maven"),
                "Maven (apt)".into(),
                String::new(),
                false,
            ));
        }
        (!versions.is_empty()).then(|| ToolchainInfo {
            id: "maven",
            name: "Maven",
            manager: "/opt".into(),
            versions,
            ..Default::default()
        })
    }
}

pub struct GradleWrapper;

impl Toolchain for GradleWrapper {
    fn detect(&self) -> Option<ToolchainInfo> {
        let root = home().join(".gradle/wrapper/dists");
        let versions: Vec<VersionInfo> = subdirs(&root)
            .iter()
            .map(|d| {
                let name = file_name(d);
                let v = name
                    .trim_start_matches("gradle-")
                    .trim_end_matches("-bin")
                    .trim_end_matches("-all")
                    .to_owned();
                version_entry(d, format!("Gradle {v}"), name, true)
            })
            .collect();
        (!versions.is_empty()).then(|| ToolchainInfo {
            id: "gradle",
            name: "Gradle (wrapper)",
            manager: "./gradlew".into(),
            versions,
            notes: vec!["Cada proyecto descarga su versión de Gradle aquí. Si borras una, se vuelve a descargar al compilar ese proyecto.".into()],
            ..Default::default()
        })
    }
}

pub struct Mise;

impl Toolchain for Mise {
    fn detect(&self) -> Option<ToolchainInfo> {
        let root = home().join(".local/share/mise/installs");
        if !root.exists() {
            return None;
        }
        let old: Vec<PathBuf> = super::mise::scheduled_for_pruning()
            .into_iter()
            .map(|(_, _, p)| p)
            .collect();
        let versions: Vec<VersionInfo> = subdirs(&root)
            .iter()
            // Node, Java y Python tienen su propia tarjeta (con cambio de versión).
            .filter(|tool| !super::mise::is_managed_install_dir(tool))
            .flat_map(|tool| {
                let t = file_name(tool);
                subdirs(tool)
                    .into_iter()
                    .filter(|d| !fs::symlink_metadata(d).is_ok_and(|m| m.file_type().is_symlink()))
                    .map(|d| {
                        let v = file_name(&d);
                        let mut e = version_entry(&d, format!("{t} {v}"), v, true);
                        if old.contains(&d) {
                            e.outdated = true;
                            e.extra =
                                vec!["Ya tienes una más nueva · mise la borra sola en 24 h".into()];
                        }
                        e
                    })
                    .collect::<Vec<_>>()
            })
            .collect();
        let outdated_count = versions.iter().filter(|v| v.outdated).count();
        Some(ToolchainInfo {
            id: "mise",
            name: "mise",
            manager: "mise".into(),
            outdated_count,
            notes: if versions.is_empty() {
                vec!["mise está instalado pero sin herramientas. Úsalo con «mise use -g node@22», por ejemplo.".into()]
            } else {
                vec![]
            },
            versions,
            ..Default::default()
        })
    }
}

/// «Quitar antiguas» de la tarjeta mise: desinstala con mise los parches que tiene
/// programados para borrar (las herramientas con tarjeta propia se limpian en la suya).
async fn prune_mise() -> AppResult<TaskReport> {
    let old: Vec<(String, String, PathBuf)> = super::mise::scheduled_for_pruning()
        .into_iter()
        .filter(|(_, _, p)| {
            p.parent()
                .is_some_and(|t| !super::mise::is_managed_install_dir(t))
        })
        .collect();
    if old.is_empty() {
        return Ok(ok("mise", "No hay versiones antiguas que quitar"));
    }
    let bin = super::mise::binary()
        .ok_or_else(|| AppError::InvalidInput("mise no está instalado".into()))?;
    let freed: u64 = old.iter().map(|(_, _, p)| dir_size(p)).sum();
    let mut args = vec!["uninstall".to_owned()];
    args.extend(old.iter().map(|(t, v, _)| format!("{t}@{v}")));
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let out = super::common::run(&bin, &refs, std::time::Duration::from_secs(300)).await?;
    let mut r = ok(
        "mise",
        if out.success {
            format!("{} versiones antiguas eliminadas", old.len())
        } else {
            "mise devolvió un error al quitar las versiones antiguas".to_owned()
        },
    );
    r.ok = out.success;
    r.output = out.output;
    if r.ok {
        r.freed_bytes = freed;
    }
    Ok(r)
}

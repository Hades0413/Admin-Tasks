//! Java: JDKs en /opt/java, /usr/lib/jvm, SDKMAN, ~/.jdks (IntelliJ) y mise.
//! El cambio de versión fija `JAVA_HOME` en el entorno gestionado por la app.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use super::common::{dir_size, file_name, home, subdirs};
use super::{ToolAction, Toolchain, ToolchainInfo, VersionInfo, env, ok, unsupported};
use crate::error::{AppError, AppResult};
use crate::helper::TaskReport;

pub struct Java;

pub(super) const LTS: &[u32] = &[8, 11, 17, 21, 25];

struct Jdk {
    path: PathBuf,
    version: String,
    vendor: String,
}

fn roots() -> Vec<PathBuf> {
    let h = home();
    vec![
        PathBuf::from("/opt/java"),
        PathBuf::from("/usr/lib/jvm"),
        h.join(".sdkman/candidates/java"),
        h.join(".jdks"),
        h.join(".local/share/mise/installs/java"),
    ]
}

fn read_release(dir: &Path) -> Option<(String, String)> {
    let release = fs::read_to_string(dir.join("release")).ok()?;
    let get = |k: &str| {
        release
            .lines()
            .find_map(|l| l.strip_prefix(k))
            .map(|v| v.trim_matches('"').to_owned())
    };
    Some((
        get("JAVA_VERSION=")?,
        get("IMPLEMENTOR=").unwrap_or_default(),
    ))
}

fn find_jdks() -> Vec<Jdk> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for root in roots() {
        for dir in subdirs(&root) {
            if fs::symlink_metadata(&dir).is_ok_and(|m| m.file_type().is_symlink())
                || file_name(&dir) == "current"
            {
                continue;
            }
            if !dir.join("bin/java").exists() {
                continue;
            }
            let Ok(canon) = fs::canonicalize(&dir) else {
                continue;
            };
            if !seen.insert(canon.clone()) {
                continue;
            }
            let (version, vendor) =
                read_release(&canon).unwrap_or_else(|| (file_name(&canon), String::new()));
            out.push(Jdk {
                path: canon,
                version,
                vendor,
            });
        }
    }
    out.sort_by_key(|j| std::cmp::Reverse(major(&j.version)));
    out
}

/// "1.8.0_492" → 8, "17.0.19" → 17.
pub(super) fn major(version: &str) -> u32 {
    let mut parts = version.split(['.', '_', '+', '-']);
    match parts.next().and_then(|p| p.parse().ok()) {
        Some(1) => parts.next().and_then(|p| p.parse().ok()).unwrap_or(1),
        Some(n) => n,
        None => 0,
    }
}

/// JAVA_HOME efectivo en una terminal nueva y su origen.
fn current_home() -> Option<(PathBuf, &'static str)> {
    let integration = env::status();
    if integration.enabled
        && let Some(v) = integration.variables.get("JAVA_HOME")
    {
        return Some((PathBuf::from(v), "Admin Tasks"));
    }
    if let Some(v) = env::shell_export("JAVA_HOME") {
        return Some((PathBuf::from(v), "~/.bashrc"));
    }
    // /usr/bin/java → /etc/alternatives/java → <jdk>/bin/java
    let real = fs::canonicalize("/usr/bin/java").ok()?;
    Some((
        real.parent()?.parent()?.to_path_buf(),
        "update-alternatives",
    ))
}

impl Toolchain for Java {
    fn detect(&self) -> Option<ToolchainInfo> {
        let jdks = find_jdks();
        if jdks.is_empty() {
            return None;
        }
        let current =
            current_home().and_then(|(p, src)| fs::canonicalize(&p).ok().map(|c| (c, src)));
        let versions: Vec<VersionInfo> = jdks
            .iter()
            .map(|j| {
                let m = major(&j.version);
                let removable = j.path.starts_with(home());
                VersionInfo {
                    id: j.path.display().to_string(),
                    label: format!("Java {m}"),
                    version: j.version.clone(),
                    path: j.path.display().to_string(),
                    size_bytes: Some(dir_size(&j.path)),
                    is_current: current.as_ref().is_some_and(|(c, _)| c == &j.path),
                    is_lts: LTS.contains(&m),
                    eol: None,
                    extra: if j.vendor.is_empty() {
                        vec![]
                    } else {
                        vec![j.vendor.clone()]
                    },
                    removable,
                    can_wipe: false,
                    outdated: false,
                }
            })
            .collect();

        let mut notes = Vec::new();
        let integration = env::status();
        if !integration.enabled {
            notes.push("Para cambiar de versión sin editar ~/.bashrc, activa la integración con la shell (una sola vez).".into());
        }
        if let Some((_, src)) = &current {
            notes.push(format!("JAVA_HOME actual definido por: {src}"));
        }
        Some(ToolchainInfo {
            id: "java",
            name: "Java (JDK)",
            manager: "JAVA_HOME".into(),
            current: versions
                .iter()
                .find(|v| v.is_current)
                .map(|v| v.label.clone()),
            versions,
            can_switch: true,
            switch_needs_new_shell: true,
            notes,
            ..Default::default()
        })
    }
}

pub async fn perform(action: ToolAction, target: &str) -> AppResult<TaskReport> {
    // El objetivo debe ser uno de los JDK detectados (nunca una ruta libre).
    let jdk = find_jdks()
        .into_iter()
        .find(|j| j.path.display().to_string() == target)
        .ok_or_else(|| AppError::NotFound(format!("JDK no detectado: {target}")))?;
    match action {
        ToolAction::Use => {
            if !env::status().enabled {
                return Err(AppError::InvalidInput(
                    "activa primero la integración con la shell".into(),
                ));
            }
            env::set_var("JAVA_HOME", &jdk.path.display().to_string())?;
            Ok(ok(
                "java",
                format!(
                    "Java {} activo en terminales nuevas (y en apps gráficas al volver a iniciar sesión)",
                    major(&jdk.version)
                ),
            ))
        }
        ToolAction::Uninstall => {
            let root = roots().into_iter().find(|r| jdk.path.starts_with(r) && r.starts_with(home())).ok_or_else(|| {
                AppError::InvalidInput("solo se pueden borrar JDK de tu carpeta personal; los de /opt o /usr requieren root".into())
            })?;
            let freed = super::common::remove_version_dir(&jdk.path, &root)?;
            let mut r = ok("java", format!("Java {} eliminado", jdk.version));
            r.freed_bytes = freed;
            Ok(r)
        }
        a => Err(unsupported("java", a)),
    }
}

#[cfg(test)]
mod tests {
    use super::major;

    #[test]
    fn majors() {
        assert_eq!(major("1.8.0_492"), 8);
        assert_eq!(major("17.0.19"), 17);
        assert_eq!(major("25.0.3"), 25);
        assert_eq!(major("21"), 21);
    }
}

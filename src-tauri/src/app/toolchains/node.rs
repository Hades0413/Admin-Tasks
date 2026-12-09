//! Node.js con nvm: versión por defecto, instalar, desinstalar.

use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use super::common::{
    dir_size, file_name, home, remove_version_dir, run, subdirs, validate_version,
};
use super::{ToolAction, Toolchain, ToolchainInfo, VersionInfo, ok, unsupported};
use crate::error::{AppError, AppResult};
use crate::helper::TaskReport;

pub struct Node;

/// Fin de soporte de las versiones mayores de Node.js.
const EOL: &[(u32, &str)] = &[
    (14, "abr 2023"),
    (16, "sep 2023"),
    (18, "abr 2025"),
    (19, "jun 2023"),
    (21, "jun 2024"),
    (23, "jun 2025"),
    (20, "abr 2026"),
    (25, "jun 2026"),
];
pub(super) const LTS: &[u32] = &[18, 20, 22, 24];

/// Texto de fin de soporte de una versión mayor (si ya no tiene soporte).
pub(super) fn eol(major: u32) -> Option<String> {
    EOL.iter()
        .find(|(m, _)| *m == major)
        .map(|(_, d)| format!("sin soporte desde {d}"))
}

fn nvm_dir() -> PathBuf {
    std::env::var_os("NVM_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| home().join(".nvm"))
}

fn versions_root() -> PathBuf {
    nvm_dir().join("versions/node")
}

fn parse(v: &str) -> Vec<u32> {
    v.trim_start_matches('v')
        .split('.')
        .filter_map(|p| p.parse().ok())
        .collect()
}

fn installed() -> Vec<String> {
    let mut v: Vec<String> = subdirs(&versions_root())
        .iter()
        .map(|p| file_name(p))
        .filter(|n| n.starts_with('v'))
        .collect();
    v.sort_by_key(|x| std::cmp::Reverse(parse(x)));
    v
}

/// Resuelve un alias de nvm (`24`, `node`, `lts/*`, `default`…) a una versión instalada.
fn resolve(alias: &str, installed: &[String], depth: u8) -> Option<String> {
    let alias = alias.trim();
    if depth > 4 || alias.is_empty() {
        return None;
    }
    if alias == "node" || alias == "stable" {
        return installed.first().cloned();
    }
    let file = nvm_dir().join("alias").join(alias);
    if alias.starts_with("lts/")
        || (file.is_file()
            && !alias
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_digit() || c == 'v'))
    {
        let target = fs::read_to_string(file).ok()?;
        return resolve(&target, installed, depth + 1);
    }
    let want = parse(alias);
    installed
        .iter()
        .find(|v| parse(v).starts_with(&want))
        .cloned()
}

fn default_version(installed: &[String]) -> Option<String> {
    let alias = fs::read_to_string(nvm_dir().join("alias/default")).ok()?;
    resolve(&alias, installed, 0)
}

fn globals(version: &str) -> Vec<String> {
    let root = versions_root().join(version).join("lib/node_modules");
    let mut out = Vec::new();
    for dir in subdirs(&root) {
        let name = file_name(&dir);
        if name.starts_with('@') {
            out.extend(
                subdirs(&dir)
                    .iter()
                    .map(|d| format!("{name}/{}", file_name(d))),
            );
        } else if !matches!(name.as_str(), "npm" | "corepack") {
            out.push(name);
        }
    }
    out
}

impl Toolchain for Node {
    fn detect(&self) -> Option<ToolchainInfo> {
        if !nvm_dir().join("nvm.sh").is_file() {
            return None;
        }
        let list = installed();
        let default = default_version(&list);
        let versions = list
            .iter()
            .map(|v| {
                let major = parse(v).first().copied().unwrap_or(0);
                let g = globals(v);
                VersionInfo {
                    id: v.clone(),
                    label: format!("Node {major}"),
                    version: v.trim_start_matches('v').to_owned(),
                    path: versions_root().join(v).display().to_string(),
                    size_bytes: Some(dir_size(&versions_root().join(v))),
                    is_current: default.as_deref() == Some(v.as_str()),
                    is_lts: LTS.contains(&major),
                    eol: eol(major),
                    extra: if g.is_empty() {
                        vec![]
                    } else {
                        vec![format!("Globales: {}", g.join(", "))]
                    },
                    removable: default.as_deref() != Some(v.as_str()),
                    can_wipe: false,
                    outdated: false,
                }
            })
            .collect::<Vec<_>>();
        Some(ToolchainInfo {
            id: "node",
            name: "Node.js",
            manager: "nvm".into(),
            current: default.clone(),
            versions,
            can_switch: true,
            switch_needs_new_shell: true,
            can_install: true,
            install_placeholder: Some("22, 24.1.0, lts/*"),
            install_suggestions: vec!["lts/*", "24", "22"],
            notes: vec![
                "Los paquetes globales (npm -g) son independientes en cada versión.".into(),
            ],
            ..Default::default()
        })
    }
}

/// nvm es una función de bash: se carga su script y se le pasa la versión
/// como argumento posicional ($1), nunca interpolada en el código.
async fn nvm(args: &[&str]) -> AppResult<super::common::CmdOutput> {
    let script = r#"export NVM_DIR="${NVM_DIR:-$HOME/.nvm}"; . "$NVM_DIR/nvm.sh" && nvm "$@""#;
    let mut full = vec!["--noprofile", "--norc", "-c", script, "admin-tasks-nvm"];
    full.extend_from_slice(args);
    run(
        &PathBuf::from("/bin/bash"),
        &full,
        Duration::from_secs(15 * 60),
    )
    .await
}

pub async fn perform(action: ToolAction, target: &str) -> AppResult<TaskReport> {
    validate_version(target)?;
    let list = installed();
    match action {
        ToolAction::Use => {
            let v = resolve(target, &list, 0)
                .ok_or_else(|| AppError::NotFound(format!("Node {target} no está instalado")))?;
            fs::write(
                nvm_dir().join("alias/default"),
                format!("{}\n", v.trim_start_matches('v')),
            )?;
            Ok(ok(
                "node",
                format!("Node {v} es ahora la versión por defecto (terminales nuevas)"),
            ))
        }
        ToolAction::Install => {
            let out = nvm(&["install", target, "--no-progress"]).await?;
            let mut r = ok(
                "node",
                if out.success {
                    format!("Node {target} instalado")
                } else {
                    "nvm devolvió un error".into()
                },
            );
            r.ok = out.success;
            r.output = out.output;
            Ok(r)
        }
        ToolAction::Uninstall => {
            let v = list
                .iter()
                .find(|v| *v == target)
                .ok_or_else(|| AppError::NotFound(target.to_owned()))?;
            if default_version(&list).as_deref() == Some(v.as_str()) {
                return Err(AppError::InvalidInput(
                    "no puedes borrar la versión por defecto; elige otra antes".into(),
                ));
            }
            let freed = remove_version_dir(&versions_root().join(v), &versions_root())?;
            let mut r = ok("node", format!("Node {v} eliminado"));
            r.freed_bytes = freed;
            Ok(r)
        }
        a => Err(unsupported("node", a)),
    }
}

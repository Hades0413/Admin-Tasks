//! Rust con rustup: toolchain por defecto, instalar, quitar y actualizar.

use std::path::PathBuf;
use std::time::Duration;

use super::common::{dir_size, file_name, first_version, home, run, subdirs, validate_version};
use super::{ToolAction, Toolchain, ToolchainInfo, VersionInfo, ok};
use crate::error::{AppError, AppResult};
use crate::helper::TaskReport;

pub struct Rust;

fn rustup() -> PathBuf {
    home().join(".cargo/bin/rustup")
}

fn rustup_home() -> PathBuf {
    std::env::var_os("RUSTUP_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home().join(".rustup"))
}

fn default_toolchain() -> Option<String> {
    let s = std::fs::read_to_string(rustup_home().join("settings.toml")).ok()?;
    s.lines()
        .find_map(|l| l.strip_prefix("default_toolchain = "))
        .map(|v| v.trim_matches('"').to_owned())
}

impl Toolchain for Rust {
    fn detect(&self) -> Option<ToolchainInfo> {
        if !rustup().is_file() {
            return None;
        }
        let def = default_toolchain();
        let versions = subdirs(&rustup_home().join("toolchains"))
            .iter()
            .map(|dir| {
                let name = file_name(dir);
                let version = std::process::Command::new(dir.join("bin/rustc"))
                    .arg("--version")
                    .output()
                    .ok()
                    .and_then(|o| first_version(&String::from_utf8_lossy(&o.stdout)))
                    .unwrap_or_default();
                VersionInfo {
                    label: name.split('-').next().unwrap_or(&name).to_owned(),
                    is_current: def.as_deref() == Some(name.as_str()),
                    removable: def.as_deref() != Some(name.as_str()),
                    size_bytes: Some(dir_size(dir)),
                    path: dir.display().to_string(),
                    version,
                    id: name,
                    ..Default::default()
                }
            })
            .collect();
        Some(ToolchainInfo {
            id: "rust",
            name: "Rust",
            manager: "rustup".into(),
            current: def,
            versions,
            can_switch: true,
            can_install: true,
            can_update: true,
            install_placeholder: Some("stable, beta, nightly, 1.85.0"),
            install_suggestions: vec!["beta", "nightly"],
            ..Default::default()
        })
    }
}

pub async fn perform(action: ToolAction, target: &str) -> AppResult<TaskReport> {
    if action != ToolAction::Update {
        validate_version(target)?;
        if target.contains('/') || target.contains('*') {
            return Err(AppError::InvalidInput(
                "nombre de toolchain no válido".into(),
            ));
        }
    }
    let args: Vec<&str> = match action {
        ToolAction::Use => vec!["default", target],
        ToolAction::Install => vec!["toolchain", "install", target, "--profile", "minimal"],
        ToolAction::Uninstall => vec!["toolchain", "uninstall", target],
        ToolAction::Update => vec!["update"],
        ToolAction::Wipe | ToolAction::Prune => return Err(super::unsupported("rust", action)),
    };
    let out = run(&rustup(), &args, Duration::from_secs(20 * 60)).await?;
    let mut r = ok(
        "rust",
        if out.success {
            format!("rustup {}: hecho", args[0])
        } else {
            "rustup devolvió un error".into()
        },
    );
    r.ok = out.success;
    r.output = out.output;
    Ok(r)
}

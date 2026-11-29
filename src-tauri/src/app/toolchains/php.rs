//! PHP: versiones instaladas (/usr/bin/phpX.Y) y la activa en update-alternatives.
//! Cambiar, instalar o purgar requiere root → helper privilegiado.

use std::fs;

use super::{ToolAction, Toolchain, ToolchainInfo, VersionInfo, unsupported};
use crate::error::{AppError, AppResult};
use crate::helper::TaskReport;
use crate::infra::privileged;

pub struct Php;

pub const EOL: &[(&str, &str)] = &[
    ("7.4", "nov 2022"),
    ("8.0", "nov 2023"),
    ("8.1", "dic 2025"),
    ("8.2", "dic 2026"),
    ("8.3", "dic 2027"),
    ("8.4", "dic 2028"),
];

pub fn is_php_version(v: &str) -> bool {
    let mut p = v.split('.');
    matches!((p.next(), p.next(), p.next()), (Some(a), Some(b), None) if a.len() == 1 && b.len() <= 2 && a.chars().chain(b.chars()).all(|c| c.is_ascii_digit()))
}

fn installed() -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir("/usr/bin")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            e.file_name()
                .to_str()
                .and_then(|n| n.strip_prefix("php"))
                .map(str::to_owned)
        })
        .filter(|v| is_php_version(v))
        .collect();
    v.sort();
    v
}

fn current() -> Option<String> {
    let real = fs::canonicalize("/usr/bin/php").ok()?;
    real.file_name()?
        .to_str()?
        .strip_prefix("php")
        .map(str::to_owned)
}

impl Toolchain for Php {
    fn detect(&self) -> Option<ToolchainInfo> {
        let list = installed();
        if list.is_empty() {
            return None;
        }
        let cur = current();
        let today_eol = ["7.4", "8.0", "8.1"];
        Some(ToolchainInfo {
            id: "php",
            name: "PHP",
            manager: "update-alternatives".into(),
            current: cur.clone(),
            versions: list
                .iter()
                .map(|v| VersionInfo {
                    id: v.clone(),
                    label: format!("PHP {v}"),
                    version: v.clone(),
                    path: format!("/usr/bin/php{v}"),
                    is_current: cur.as_deref() == Some(v.as_str()),
                    eol: EOL.iter().find(|(x, _)| x == v).map(|(_, d)| format!("{}{d}", if today_eol.contains(&v.as_str()) { "sin soporte desde " } else { "soporte hasta " })),
                    removable: cur.as_deref() != Some(v.as_str()),
                    ..Default::default()
                })
                .collect(),
            can_switch: true,
            switch_needs_root: true,
            can_install: true,
            install_placeholder: Some("8.4"),
            install_suggestions: vec!["8.4", "8.3"],
            notes: vec!["Cambia la versión del comando «php» para todo el sistema. Instalar usa el repositorio que ya tengas (p. ej. ppa:ondrej/php).".into()],
            ..Default::default()
        })
    }
}

pub async fn perform(action: ToolAction, target: &str) -> AppResult<TaskReport> {
    if !is_php_version(target) {
        return Err(AppError::InvalidInput(format!(
            "versión de PHP no válida: {target}"
        )));
    }
    let task = match action {
        ToolAction::Use => format!("php-use:{target}"),
        ToolAction::Install => format!("php-install:{target}"),
        ToolAction::Uninstall => {
            if current().as_deref() == Some(target) {
                return Err(AppError::InvalidInput(
                    "cambia antes a otra versión de PHP".into(),
                ));
            }
            format!("php-purge:{target}")
        }
        a => return Err(unsupported("php", a)),
    };
    let mut reports = privileged::run_root_tasks(&[task], |_| {}).await?;
    reports
        .pop()
        .ok_or_else(|| AppError::Internal("sin resultado".into()))
}

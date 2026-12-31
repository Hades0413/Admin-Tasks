//! Gestión de versiones de lenguajes y SDK (Java, Node, Python con mise o
//! nvm/JAVA_HOME, PHP, Rust…).
//!
//! Cada herramienta es un módulo que implementa [`Toolchain`] (detección) y
//! una función `perform` (acciones). El frontend solo envía el id de la
//! herramienta, la acción y un identificador de versión, que el backend
//! valida contra lo realmente detectado: nunca se aceptan rutas libres.

mod android;
mod common;
pub mod env;
mod java;
pub mod managers;
mod mise;
mod node;
mod others;
mod php;
mod rust;

use serde::{Deserialize, Serialize};

/// Ejecución de programas con argumentos fijos y tiempo máximo (reutilizable fuera de versiones).
pub(crate) use common::{
    CmdOutput, dir_size as dir_size_of, remove_version_dir as remove_dir_within,
    run as run_program, run_low_priority, run_parseable,
};

use crate::error::{AppError, AppResult};
use crate::helper::TaskReport;

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct VersionInfo {
    /// Identificador que el frontend devuelve al actuar (versión o nombre).
    pub id: String,
    pub label: String,
    pub version: String,
    pub path: String,
    pub size_bytes: Option<u64>,
    pub is_current: bool,
    pub is_lts: bool,
    pub eol: Option<String>,
    pub extra: Vec<String>,
    pub removable: bool,
    /// Admite «Borrar datos» (emuladores).
    pub can_wipe: bool,
    /// Parche antiguo de una serie que ya tienes más nueva (p. ej. 22.23.5 con 22.24.0).
    pub outdated: bool,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ToolchainInfo {
    pub id: &'static str,
    pub name: &'static str,
    pub manager: String,
    pub versions: Vec<VersionInfo>,
    pub current: Option<String>,
    pub can_switch: bool,
    pub switch_needs_root: bool,
    /// La versión elegida solo afecta a terminales nuevas.
    pub switch_needs_new_shell: bool,
    pub can_install: bool,
    pub install_placeholder: Option<&'static str>,
    pub install_suggestions: Vec<&'static str>,
    pub can_update: bool,
    pub notes: Vec<String>,
    /// Cuántas versiones son parches antiguos (para «Quitar versiones antiguas»).
    pub outdated_count: usize,
}

#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ToolAction {
    Use,
    Install,
    Uninstall,
    Update,
    Wipe,
    /// Quitar los parches antiguos (mise prune).
    Prune,
}

pub trait Toolchain: Send + Sync {
    /// Devuelve `None` si la herramienta no está en este equipo.
    fn detect(&self) -> Option<ToolchainInfo>;
}

/// Java, Node y Python usan mise cuando lo gestiona; si no, el método clásico
/// (JAVA_HOME, nvm, sistema).
fn with_mise(tool: &'static str, classic: Box<dyn Toolchain>) -> Box<dyn Toolchain> {
    if mise::manages(tool) {
        Box::new(mise::MiseTool(tool))
    } else {
        classic
    }
}

fn registry() -> Vec<Box<dyn Toolchain>> {
    let mut list: Vec<Box<dyn Toolchain>> = vec![
        with_mise("java", Box::new(java::Java)),
        with_mise("node", Box::new(node::Node)),
        with_mise("python", Box::new(others::Python)),
    ];
    // .NET solo se gestiona con mise (no hay instalación «clásica» que detectar).
    if mise::manages("dotnet") {
        list.push(Box::new(mise::MiseTool("dotnet")));
    }
    list.extend::<Vec<Box<dyn Toolchain>>>(vec![
        Box::new(php::Php),
        Box::new(rust::Rust),
        Box::new(android::Android),
        Box::new(others::Go),
        Box::new(others::Flutter),
        Box::new(others::Maven),
        Box::new(others::GradleWrapper),
        Box::new(others::Mise),
    ]);
    list
}

/// Detección completa (bloqueante: recorre disco para calcular tamaños).
pub fn detect_all() -> Vec<ToolchainInfo> {
    registry().iter().filter_map(|t| t.detect()).collect()
}

pub async fn perform(tool: &str, action: ToolAction, target: &str) -> AppResult<TaskReport> {
    tracing::info!(tool, ?action, target, "acción de versiones");
    match tool {
        "java" | "node" | "python" | "dotnet" if mise::manages(tool) => {
            mise::perform(tool, action, target).await
        }
        "java" => java::perform(action, target).await,
        "node" => node::perform(action, target).await,
        "php" => php::perform(action, target).await,
        "rust" => rust::perform(action, target).await,
        "android" => android::perform(action, target).await,
        "python" | "go" | "gradle" | "mise" => others::perform(tool, action, target).await,
        other => Err(AppError::InvalidInput(format!(
            "herramienta desconocida: {other}"
        ))),
    }
}

pub(crate) fn ok(task: &str, message: impl Into<String>) -> TaskReport {
    TaskReport {
        task: task.to_owned(),
        ok: true,
        message: message.into(),
        freed_bytes: 0,
        kept_back: 0,
        output: String::new(),
    }
}

pub(crate) fn unsupported(tool: &str, action: ToolAction) -> AppError {
    AppError::InvalidInput(format!("{tool}: acción {action:?} no disponible"))
}

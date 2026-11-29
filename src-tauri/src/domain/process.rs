use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessInfo {
    pub pid: u32,
    pub parent_pid: Option<u32>,
    pub name: String,
    pub user: String,
    /// Porcentaje relativo a la capacidad total del equipo (0-100), como Windows.
    pub cpu: f32,
    pub memory: u64,
    pub disk_read_bps: u64,
    pub disk_write_bps: u64,
    pub threads: u32,
    pub status: String,
    pub command: String,
    pub exe: Option<String>,
    pub start_time: u64,
    /// El proceso pertenece al usuario actual (se puede finalizar sin privilegios).
    pub owned: bool,
}

#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum KillMode {
    /// SIGTERM: cierre ordenado.
    Terminate,
    /// SIGKILL: finalización forzada.
    Kill,
}

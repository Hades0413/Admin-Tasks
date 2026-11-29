use serde::{Deserialize, Serialize};

/// Bus de systemd sobre el que opera una unidad.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash, Default)]
#[serde(rename_all = "camelCase")]
pub enum ServiceScope {
    /// Servicios del sistema (requieren autorización vía polkit).
    #[default]
    System,
    /// Servicios de la sesión del usuario (`systemctl --user`).
    User,
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ServiceAction {
    Start,
    Stop,
    Restart,
    Enable,
    Disable,
}

impl ServiceAction {
    pub fn changes_unit_files(self) -> bool {
        matches!(self, Self::Enable | Self::Disable)
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnitStatus {
    pub name: String,
    pub description: String,
    pub load_state: String,
    pub active_state: String,
    pub sub_state: String,
    /// `enabled`, `disabled`, `static`, `masked`... (None si no hay archivo de unidad).
    pub unit_file_state: Option<String>,
    /// Ruta del archivo de unidad (si systemd la conoce).
    #[serde(skip)]
    pub unit_file_path: Option<String>,
    pub scope: ServiceScope,
}

impl UnitStatus {
    pub fn is_active(&self) -> bool {
        matches!(
            self.active_state.as_str(),
            "active" | "activating" | "reloading"
        )
    }

    pub fn is_enabled(&self) -> bool {
        matches!(
            self.unit_file_state.as_deref(),
            Some("enabled" | "enabled-runtime" | "alias" | "linked" | "linked-runtime")
        )
    }
}

/// Servicio de desarrollo del catálogo, resuelto contra el estado real de systemd.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DevService {
    pub id: String,
    pub name: String,
    pub category: String,
    pub description: String,
    pub ports: Vec<u16>,
    pub scope: ServiceScope,
    pub unit: Option<String>,
    pub installed: bool,
    pub active_state: String,
    pub sub_state: String,
    pub unit_file_state: Option<String>,
    pub risk_note: Option<String>,
    /// Detectado automáticamente (no está en el catálogo).
    pub auto_detected: bool,
}

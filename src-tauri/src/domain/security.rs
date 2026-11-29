use serde::Serialize;

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[serde(rename_all = "camelCase")]
pub enum Severity {
    Critical,
    High,
    Medium,
    Low,
    Info,
}

impl Severity {
    /// Penalización sobre la puntuación de 100.
    pub fn weight(self) -> u32 {
        match self {
            Self::Critical => 25,
            Self::High => 10,
            Self::Medium => 4,
            Self::Low => 1,
            Self::Info => 0,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum CheckStatus {
    /// Correcto.
    Pass,
    /// Problema detectado.
    Fail,
    /// No se pudo comprobar.
    Error,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Finding {
    pub check_id: &'static str,
    pub category: &'static str,
    pub title: String,
    pub severity: Severity,
    pub status: CheckStatus,
    pub summary: String,
    pub details: Vec<String>,
    pub remediation: Option<String>,
    pub commands: Vec<String>,
    /// Arreglo automático disponible (id para `apply_security_fix`).
    pub fix: Option<&'static str>,
    pub fix_label: Option<&'static str>,
}

impl Finding {
    pub fn new(check_id: &'static str, category: &'static str, title: impl Into<String>) -> Self {
        Self {
            check_id,
            category,
            title: title.into(),
            severity: Severity::Info,
            status: CheckStatus::Pass,
            summary: String::new(),
            details: Vec::new(),
            remediation: None,
            commands: Vec::new(),
            fix: None,
            fix_label: None,
        }
    }

    /// Ofrece un arreglo automático desde la interfaz.
    pub fn fix(mut self, id: &'static str, label: &'static str) -> Self {
        self.fix = Some(id);
        self.fix_label = Some(label);
        self
    }

    pub fn pass(mut self, summary: impl Into<String>) -> Self {
        self.status = CheckStatus::Pass;
        self.severity = Severity::Info;
        self.summary = summary.into();
        self
    }

    pub fn fail(mut self, severity: Severity, summary: impl Into<String>) -> Self {
        self.status = CheckStatus::Fail;
        self.severity = severity;
        self.summary = summary.into();
        self
    }

    pub fn error(mut self, summary: impl Into<String>) -> Self {
        self.status = CheckStatus::Error;
        self.severity = Severity::Info;
        self.summary = summary.into();
        self
    }

    pub fn details(mut self, details: impl IntoIterator<Item = String>) -> Self {
        self.details.extend(details);
        self
    }

    pub fn remediation(mut self, text: impl Into<String>) -> Self {
        self.remediation = Some(text.into());
        self
    }

    pub fn commands<I, S>(mut self, commands: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.commands.extend(commands.into_iter().map(Into::into));
        self
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SecurityReport {
    pub generated_at_ms: u64,
    pub duration_ms: u64,
    pub score: u8,
    pub findings: Vec<Finding>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListeningSocket {
    pub protocol: &'static str,
    pub address: String,
    pub port: u16,
    /// Escucha en una interfaz distinta de loopback.
    pub exposed: bool,
    pub pid: Option<u32>,
    pub process: Option<String>,
    pub container: Option<String>,
    /// Servicio de systemd que abre el puerto (para detenerlo o desactivarlo).
    pub unit: Option<String>,
    pub unit_scope: Option<crate::domain::service::ServiceScope>,
    /// Nombre legible del servicio (catálogo), p. ej. «Impresión (CUPS)».
    pub service: Option<String>,
}

/// Estado del cortafuegos (UFW), leído de su configuración sin privilegios.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FirewallStatus {
    pub installed: bool,
    pub active: bool,
    /// Política por defecto de entrada DROP/REJECT: lo no permitido se bloquea.
    pub blocks_incoming: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Connection {
    pub protocol: &'static str,
    pub local: String,
    pub local_port: u16,
    pub remote: String,
    pub remote_port: u16,
    pub state: &'static str,
    pub pid: Option<u32>,
    pub process: Option<String>,
    /// Servicio conocido del puerto remoto (HTTPS, SSH…).
    pub service: Option<&'static str>,
}

//! Error único de la aplicación.
//!
//! Todas las capas convierten sus errores a [`AppError`], que se serializa
//! hacia el frontend como `{ kind, message }` para que la UI pueda decidir
//! cómo presentarlo sin tener que interpretar cadenas.

use serde::ser::SerializeStruct;
use serde::{Serialize, Serializer};

pub type AppResult<T> = Result<T, AppError>;

#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("Entrada no válida: {0}")]
    InvalidInput(String),

    #[error("No encontrado: {0}")]
    NotFound(String),

    #[error("Permiso denegado: {0}")]
    PermissionDenied(String),

    #[error("Autenticación cancelada o rechazada")]
    AuthRejected,

    #[error("systemd: {0}")]
    Systemd(String),

    #[error("Docker: {0}")]
    Docker(String),

    #[error("E/S: {0}")]
    Io(#[from] std::io::Error),

    #[error("Configuración no válida: {0}")]
    Config(String),

    #[error("Tiempo de espera agotado: {0}")]
    Timeout(String),

    #[error("Error interno: {0}")]
    Internal(String),
}

impl AppError {
    /// Identificador estable que consume el frontend.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::InvalidInput(_) => "invalidInput",
            Self::NotFound(_) => "notFound",
            Self::PermissionDenied(_) => "permissionDenied",
            Self::AuthRejected => "authRejected",
            Self::Systemd(_) => "systemd",
            Self::Docker(_) => "docker",
            Self::Io(_) => "io",
            Self::Config(_) => "config",
            Self::Timeout(_) => "timeout",
            Self::Internal(_) => "internal",
        }
    }
}

impl Serialize for AppError {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut s = serializer.serialize_struct("AppError", 2)?;
        s.serialize_field("kind", self.kind())?;
        s.serialize_field("message", &self.to_string())?;
        s.end()
    }
}

impl From<zbus::Error> for AppError {
    fn from(err: zbus::Error) -> Self {
        if let zbus::Error::MethodError(name, detail, _) = &err {
            let detail = detail.clone().unwrap_or_default();
            return match name.as_str() {
                "org.freedesktop.DBus.Error.AccessDenied"
                | "org.freedesktop.DBus.Error.InteractiveAuthorizationRequired" => {
                    if detail.is_empty()
                        || detail.contains("cancel")
                        || detail.contains("Access denied")
                    {
                        Self::AuthRejected
                    } else {
                        Self::PermissionDenied(detail)
                    }
                }
                "org.freedesktop.systemd1.NoSuchUnit"
                | "org.freedesktop.DBus.Error.FileNotFound" => Self::NotFound(detail),
                "org.freedesktop.systemd1.UnitMasked" => {
                    Self::Systemd(format!("la unidad está enmascarada (masked): {detail}"))
                }
                _ => Self::Systemd(if detail.is_empty() {
                    name.to_string()
                } else {
                    detail
                }),
            };
        }
        Self::Systemd(err.to_string())
    }
}

impl From<bollard::errors::Error> for AppError {
    fn from(err: bollard::errors::Error) -> Self {
        use bollard::errors::Error as B;
        match &err {
            B::DockerResponseServerError {
                status_code: 404,
                message,
            } => Self::NotFound(message.clone()),
            B::DockerResponseServerError { message, .. } => Self::Docker(message.clone()),
            B::IOError { .. } | B::HyperResponseError { .. } => Self::Docker(
                "no se puede conectar con el demonio de Docker (¿está detenido?)".into(),
            ),
            _ => Self::Docker(err.to_string()),
        }
    }
}

impl From<tokio::task::JoinError> for AppError {
    fn from(err: tokio::task::JoinError) -> Self {
        Self::Internal(err.to_string())
    }
}

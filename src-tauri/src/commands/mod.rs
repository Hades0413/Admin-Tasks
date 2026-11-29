//! Comandos expuestos al frontend. Son una capa fina: validan la entrada,
//! delegan en los casos de uso y devuelven DTOs serializables.

pub mod ai;
pub mod backup;
pub mod containers;
pub mod history;
pub mod insights;
pub mod logs;
pub mod maintenance;
pub mod modes;
pub mod performance;
pub mod processes;
pub mod security;
pub mod services;
pub mod system;
pub mod system_tools;
pub mod toolkit;

/// Ejecuta trabajo bloqueante (procesos, disco) fuera del runtime asíncrono.
pub(crate) async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> T + Send + 'static,
) -> crate::error::AppResult<T> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| crate::error::AppError::Internal(e.to_string()))
}

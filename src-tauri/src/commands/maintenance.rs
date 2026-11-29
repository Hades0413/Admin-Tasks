use tauri::{AppHandle, Emitter, State};

use crate::PROGRESS_EVENT;
use crate::app::maintenance::cleanup::CleanupItem;
use crate::app::maintenance::diagnostics::{self, DiagnosticItem};
use crate::app::maintenance::{ACTIONS, smart};
use crate::error::{AppError, AppResult};
use crate::helper::TaskReport;
use crate::infra::privileged;
use crate::state::AppState;

#[tauri::command]
pub async fn scan_cleanup(state: State<'_, AppState>) -> AppResult<Vec<CleanupItem>> {
    state.cleanup.scan().await
}

#[tauri::command]
pub async fn run_cleanup(
    app: AppHandle,
    state: State<'_, AppState>,
    ids: Vec<String>,
) -> AppResult<Vec<TaskReport>> {
    let _guard = state.try_maintenance()?;
    tracing::info!(?ids, "limpieza");
    state
        .cleanup
        .run(&ids, |r| {
            let _ = app.emit(PROGRESS_EVENT, r);
        })
        .await
}

#[tauri::command]
pub async fn run_diagnostics(state: State<'_, AppState>) -> AppResult<Vec<DiagnosticItem>> {
    diagnostics::run(&state.systemd).await
}

/// Acciones puntuales de mantenimiento/seguridad (actualizar, reparar dpkg, TRIM…).
#[tauri::command]
pub async fn run_maintenance_action(
    app: AppHandle,
    state: State<'_, AppState>,
    action: String,
) -> AppResult<TaskReport> {
    if !ACTIONS.contains(&action.as_str()) {
        return Err(AppError::InvalidInput(format!(
            "acción no permitida: {action}"
        )));
    }
    let _guard = state.try_maintenance()?;
    tracing::info!(%action, "acción de mantenimiento");
    let mut reports = privileged::run_root_tasks(&[action], |r| {
        let _ = app.emit(PROGRESS_EVENT, r);
    })
    .await?;
    reports
        .pop()
        .ok_or_else(|| AppError::Internal("sin resultado".into()))
}

#[tauri::command]
pub async fn smart_report(device: String) -> AppResult<smart::SmartSummary> {
    let task = format!("smart:{device}");
    let mut reports = privileged::run_root_tasks(std::slice::from_ref(&task), |_| {}).await?;
    let report = reports
        .pop()
        .ok_or_else(|| AppError::Internal("sin resultado".into()))?;
    if !report.ok {
        return Err(AppError::Internal(report.message));
    }
    Ok(smart::summarize(&device, &report.output))
}

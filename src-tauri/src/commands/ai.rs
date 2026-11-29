//! Asistente de instalación con IA.

use serde::Serialize;
use tauri::{AppHandle, Emitter, State};

use crate::PROGRESS_EVENT;
use crate::app::ai::{self, AiAnswer, PlanStep};
use crate::error::{AppError, AppResult};
use crate::helper::TaskReport;
use crate::state::AppState;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AiStatus {
    /// Proveedores listos para usar (con clave guardada; Ollama siempre).
    pub configured: Vec<String>,
}

#[tauri::command]
pub async fn ai_status() -> AppResult<AiStatus> {
    let configured = tokio::task::spawn_blocking(ai::configured)
        .await
        .map_err(|e| AppError::Internal(e.to_string()))?;
    Ok(AiStatus { configured })
}

/// Guarda la API key en el llavero cifrado del escritorio.
#[tauri::command]
pub async fn ai_set_key(provider: String, key: String) -> AppResult<()> {
    tokio::task::spawn_blocking(move || ai::set_key(&provider, &key))
        .await
        .map_err(|e| AppError::Internal(e.to_string()))?
}

#[tauri::command]
pub async fn ai_delete_key(provider: String) -> AppResult<()> {
    tokio::task::spawn_blocking(move || ai::delete_key(&provider))
        .await
        .map_err(|e| AppError::Internal(e.to_string()))?
}

#[tauri::command]
pub async fn ai_list_models(
    state: State<'_, AppState>,
    provider: String,
) -> AppResult<Vec<String>> {
    ai::list_models(&provider, &state.settings().ai).await
}

/// Pide un plan de instalación a la IA y lo devuelve validado.
#[tauri::command]
pub async fn ai_ask(state: State<'_, AppState>, prompt: String) -> AppResult<AiAnswer> {
    let settings = state.settings().ai;
    tracing::info!(provider = %settings.provider, "consulta al asistente");
    ai::ask(&settings, &prompt).await
}

/// Ejecuta los pasos aprobados (se revalidan en el backend).
#[tauri::command]
pub async fn ai_execute(
    app: AppHandle,
    state: State<'_, AppState>,
    steps: Vec<PlanStep>,
) -> AppResult<Vec<TaskReport>> {
    if steps.len() > 20 {
        return Err(AppError::InvalidInput("demasiados pasos".into()));
    }
    let _guard = state.try_maintenance()?;
    tracing::info!(n = steps.len(), "ejecutando plan del asistente");
    let settings = state.settings().ai;
    ai::execute(&settings, steps, |r| {
        let _ = app.emit(PROGRESS_EVENT, r);
    })
    .await
}

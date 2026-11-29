//! Modos (juego, desarrollo…) y catálogo de apps.

use tauri::{AppHandle, Emitter, State};

use crate::PROGRESS_EVENT;
use crate::app::apps_catalog::{self, AppStatus};
use crate::app::modes::{self, ModePreview, ModeState};
use crate::error::{AppError, AppResult};
use crate::helper::TaskReport;
use crate::state::AppState;

fn always_on(state: &AppState) -> Vec<String> {
    state.settings().always_on_apps
}

/// Apps del catálogo con su estado (instalada, en marcha, siempre activa).
#[tauri::command]
pub async fn list_mode_apps(state: State<'_, AppState>) -> AppResult<Vec<AppStatus>> {
    let always = always_on(&state);
    tokio::task::spawn_blocking(move || apps_catalog::status(&always))
        .await
        .map_err(|e| AppError::Internal(e.to_string()))?
}

/// Marca o desmarca una app como «siempre activa» (ningún modo la cierra).
#[tauri::command]
pub fn set_always_on(
    state: State<'_, AppState>,
    id: String,
    enabled: bool,
) -> AppResult<Vec<String>> {
    if !apps_catalog::valid_id(&id) {
        return Err(AppError::InvalidInput(format!("id de app no válido: {id}")));
    }
    let mut settings = state.settings();
    settings.always_on_apps.retain(|a| a != &id);
    if enabled {
        settings.always_on_apps.push(id);
    }
    let clean = settings.sanitized();
    clean.save()?;
    let list = clean.always_on_apps.clone();
    if let Ok(mut current) = state.settings.write() {
        *current = clean;
    }
    Ok(list)
}

#[tauri::command]
pub fn current_mode() -> Option<ModeState> {
    modes::current()
}

/// Qué hará un modo (apps a cerrar, servicios, energía…) antes de confirmarlo.
#[tauri::command]
pub async fn preview_mode(state: State<'_, AppState>, id: String) -> AppResult<ModePreview> {
    modes::preview(&id, &state.dev_services, &always_on(&state)).await
}

#[tauri::command]
pub async fn apply_mode(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> AppResult<Vec<TaskReport>> {
    let _guard = state.try_maintenance()?;
    tracing::info!(%id, "aplicando modo");
    let always = always_on(&state);
    modes::apply(&id, &state.dev_services, &state.docker, &always, |r| {
        let _ = app.emit(PROGRESS_EVENT, r);
    })
    .await
}

/// Cierre forzado de apps que no respondieron al cierre ordenado.
#[tauri::command]
pub fn force_close_apps(ids: Vec<String>) -> AppResult<Vec<TaskReport>> {
    tracing::warn!(?ids, "cierre forzado de apps");
    modes::force_close(&ids)
}

/// «Salir del modo»: deshace lo que hizo el último modo aplicado.
#[tauri::command]
pub async fn restore_mode(
    app: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<Vec<TaskReport>> {
    let _guard = state.try_maintenance()?;
    tracing::info!("saliendo del modo");
    modes::restore(&state.dev_services, |r| {
        let _ = app.emit(PROGRESS_EVENT, r);
    })
    .await
}

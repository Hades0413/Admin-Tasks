//! Inicio (salud), identidad y claves, actualizaciones y espacio en disco.

use super::blocking;
use crate::app::appearance::{self, DesktopAppearance};
use crate::app::health::{self, HealthSummary};
use crate::app::identity::{self, IdentityReport};
use crate::app::space::{self, SpaceReport};
use crate::app::updates::{self, UpdateSource};
use crate::error::AppResult;
use crate::helper::TaskReport;
use crate::state::AppState;
use std::sync::atomic::Ordering;
use tauri::{AppHandle, State};

#[tauri::command]
pub async fn get_health_summary() -> AppResult<HealthSummary> {
    blocking(health::summary).await
}

#[tauri::command]
pub async fn get_identity() -> AppResult<IdentityReport> {
    blocking(identity::report).await
}

#[tauri::command]
pub async fn check_updates(max_age_secs: Option<u64>) -> Vec<UpdateSource> {
    // Sin antigüedad (botón «Comprobar»): siempre nueva. Inicio acepta una reciente.
    match max_age_secs {
        Some(s) if s > 0 => updates::check_cached(std::time::Duration::from_secs(s)).await,
        _ => updates::check_all().await,
    }
}

/// Actualiza Flatpak, Snap, mise o rustup (apt usa la acción «system-update»).
#[tauri::command]
pub async fn run_update(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> AppResult<TaskReport> {
    let _guard = state.try_maintenance()?;
    tracing::info!(%id, "actualización");
    if id == "snap" {
        // snapd rechaza «snap refresh» sin terminal: va por la tarea cerrada del
        // ayudante, que pide la contraseña con polkit.
        updates::invalidate_cache();
        return super::history::root_one(&app, "snap-refresh".into()).await;
    }
    updates::update(&id).await
}

/// Descarga, verifica e instala las actualizaciones de apps .deb elegidas
/// (solo paquetes del catálogo cerrado; una contraseña para todas).
#[tauri::command]
pub async fn update_debs(
    app: AppHandle,
    state: State<'_, AppState>,
    packages: Vec<String>,
) -> AppResult<Vec<TaskReport>> {
    let _guard = state.try_maintenance()?;
    tracing::info!(?packages, "actualización de apps .deb");
    crate::app::deb_updates::install(&packages, |r| {
        let _ = tauri::Emitter::emit(&app, crate::PROGRESS_EVENT, r);
    })
    .await
}

#[tauri::command]
pub async fn analyze_space() -> AppResult<SpaceReport> {
    blocking(space::report).await
}

/// Modo claro/oscuro de GNOME y colores del tema GTK activo.
#[tauri::command]
pub async fn get_desktop_appearance(state: State<'_, AppState>) -> AppResult<DesktopAppearance> {
    let watched = state.appearance_watched.load(Ordering::Relaxed);
    blocking(move || appearance::current(watched)).await
}

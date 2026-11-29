//! Ajustes, historial, inicio automático y perfiles.

use serde::Serialize;
use tauri::{AppHandle, Emitter, State};

use crate::PROGRESS_EVENT;
use crate::app::catalog::Catalog;
use crate::app::profiles::{self, Profile};
use crate::app::settings::Settings;
use crate::app::startup::{self, StartupApp};
use crate::error::{AppError, AppResult};
use crate::helper::TaskReport;
use crate::infra::history::HistoryPoint;
use crate::state::AppState;

// ── Ajustes ──

#[tauri::command]
pub fn get_settings(state: State<'_, AppState>) -> Settings {
    state.settings()
}

#[tauri::command]
pub fn save_settings(state: State<'_, AppState>, settings: Settings) -> AppResult<Settings> {
    let clean = settings.sanitized();
    clean.save()?;
    if let Ok(mut current) = state.settings.write() {
        *current = clean.clone();
    }
    Ok(clean)
}

#[tauri::command]
pub fn get_app_autostart() -> bool {
    startup::self_autostart_enabled()
}

#[tauri::command]
pub fn set_app_autostart(enabled: bool) -> AppResult<()> {
    startup::set_self_autostart(enabled)
}

/// Archivos TOML editables desde la interfaz (catálogo y perfiles).
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigFile {
    pub path: String,
    pub content: String,
    pub exists: bool,
}

fn config_path(kind: &str) -> AppResult<std::path::PathBuf> {
    let dir = Settings::config_dir()
        .ok_or_else(|| AppError::Config("sin carpeta de configuración".into()))?;
    match kind {
        "catalog" => Ok(dir.join("catalog.toml")),
        "profiles" => Ok(dir.join("profiles.toml")),
        "apps" => Ok(dir.join("apps.toml")),
        other => Err(AppError::InvalidInput(format!(
            "archivo desconocido: {other}"
        ))),
    }
}

#[tauri::command]
pub fn read_config_file(kind: String) -> AppResult<ConfigFile> {
    let path = config_path(&kind)?;
    let exists = path.exists();
    let content = if exists {
        std::fs::read_to_string(&path)?
    } else {
        String::new()
    };
    Ok(ConfigFile {
        path: path.display().to_string(),
        content,
        exists,
    })
}

/// Valida el TOML antes de guardarlo; un error de sintaxis nunca llega al disco.
#[tauri::command]
pub fn write_config_file(kind: String, content: String) -> AppResult<()> {
    if content.len() > 256 * 1024 {
        return Err(AppError::InvalidInput("archivo demasiado grande".into()));
    }
    match kind.as_str() {
        "catalog" => {
            Catalog::parse(&content)?;
        }
        "profiles" => {
            profiles::parse(&content)?;
        }
        "apps" => {
            crate::app::apps_catalog::parse(&content)?;
        }
        _ => {}
    }
    let path = config_path(&kind)?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, content)?;
    Ok(())
}

// ── Historial ──

#[tauri::command]
pub async fn get_history(
    state: State<'_, AppState>,
    range: String,
) -> AppResult<Vec<HistoryPoint>> {
    let (secs, bucket) = match range.as_str() {
        "1h" => (3600, 60),
        "24h" => (86_400, 600),
        "7d" => (7 * 86_400, 3600),
        "30d" => (30 * 86_400, 6 * 3600),
        other => return Err(AppError::InvalidInput(format!("rango no válido: {other}"))),
    };
    let store = state
        .history
        .clone()
        .ok_or_else(|| AppError::Internal("el historial no está disponible".into()))?;
    let since = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
        - secs;
    tokio::task::spawn_blocking(move || store.query(since, bucket)).await?
}

// ── Aplicaciones de inicio ──

#[tauri::command]
pub async fn list_startup_apps() -> AppResult<Vec<StartupApp>> {
    tokio::task::spawn_blocking(startup::list).await?
}

#[tauri::command]
pub async fn set_startup_app(file: String, enabled: bool) -> AppResult<()> {
    tokio::task::spawn_blocking(move || super::history::set_startup_logged(&file, enabled)).await?
}

#[tauri::command]
pub fn reset_startup_app(file: String) -> AppResult<()> {
    startup::reset(&file)
}

// ── Perfiles ──

#[tauri::command]
pub fn list_profiles() -> AppResult<Vec<Profile>> {
    profiles::load()
}

#[tauri::command]
pub async fn apply_profile(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> AppResult<Vec<TaskReport>> {
    // Los perfiles que cierran apps se aplican desde la pestaña Modos, con confirmación.
    if profiles::load()?
        .iter()
        .any(|p| p.id == id && p.closes_apps())
    {
        return Err(AppError::InvalidInput(
            "este modo cierra aplicaciones: aplícalo desde la pestaña Modos".into(),
        ));
    }
    let _guard = state.try_maintenance()?;
    tracing::info!(%id, "aplicando perfil");
    profiles::apply(&id, &state.dev_services, &state.docker, |r| {
        let _ = app.emit(PROGRESS_EVENT, r);
    })
    .await
}

/// Avisos que llegaron mientras se creaba la ventana (abrir una pestaña desde
/// una notificación, vista previa de un modo desde la bandeja).
#[tauri::command]
pub fn take_pending_events() -> Vec<crate::window::PendingEvent> {
    crate::window::take_pending()
}

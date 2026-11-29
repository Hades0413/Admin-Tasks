//! Copias de seguridad (restic), rescate de discos, tareas largas y
//! exportar/importar la configuración.

use tauri::State;

use super::blocking;
use crate::app::backup::{self, BackupSettings, BackupStatus, SnapshotInfo};
use crate::app::jobs::{self, JobStatus};
use crate::app::rescue::{self, RescuePlan};
use crate::app::settings::Settings;
use crate::app::{action_log, app_config};
use crate::error::{AppError, AppResult};
use crate::state::AppState;

fn save(state: &AppState, settings: Settings) -> AppResult<Settings> {
    let clean = settings.sanitized();
    clean.save()?;
    if let Ok(mut current) = state.settings.write() {
        *current = clean.clone();
    }
    Ok(clean)
}

// ── Tareas largas ──

const JOB_KINDS: &[&str] = &[backup::JOB, rescue::JOB, "restore"];

#[tauri::command]
pub fn job_status(kind: String) -> AppResult<Option<JobStatus>> {
    if !JOB_KINDS.contains(&kind.as_str()) {
        return Err(AppError::InvalidInput(format!("tarea no válida: {kind}")));
    }
    Ok(jobs::status(&kind))
}

#[tauri::command]
pub fn job_cancel(kind: String) -> AppResult<()> {
    if !JOB_KINDS.contains(&kind.as_str()) {
        return Err(AppError::InvalidInput(format!("tarea no válida: {kind}")));
    }
    jobs::cancel(&kind);
    Ok(())
}

// ── Copias ──

#[tauri::command]
pub async fn backup_status(state: State<'_, AppState>) -> AppResult<BackupStatus> {
    let s = state.settings().backup;
    blocking(move || backup::status(&s)).await
}

/// Guarda la configuración de copias y aplica la programación.
#[tauri::command]
pub async fn backup_configure(
    state: State<'_, AppState>,
    config: BackupSettings,
) -> AppResult<BackupStatus> {
    let mut settings = state.settings();
    let schedule_changed = settings.backup.schedule != config.schedule;
    settings.backup = config;
    let saved = save(&state, settings)?;
    let b = saved.backup.clone();
    if schedule_changed {
        let sched = b.schedule.clone();
        blocking(move || backup::set_schedule(&sched)).await??;
        action_log::record(
            &format!(
                "Copias programadas: {}",
                match b.schedule.as_str() {
                    "daily" => "cada día",
                    "weekly" => "cada semana",
                    _ => "desactivadas",
                }
            ),
            &format!("backup-schedule:{}", b.schedule),
            true,
            None,
        );
    }
    blocking(move || backup::status(&b)).await
}

#[tauri::command]
pub async fn backup_init(state: State<'_, AppState>) -> AppResult<String> {
    let s = state.settings().backup;
    let msg = blocking(move || backup::init(&s)).await??;
    action_log::record(&msg, "backup-init", true, None);
    Ok(msg)
}

#[tauri::command]
pub fn backup_start(state: State<'_, AppState>) -> AppResult<()> {
    backup::start_backup(state.settings().backup)
}

#[tauri::command]
pub async fn backup_snapshots(state: State<'_, AppState>) -> AppResult<Vec<SnapshotInfo>> {
    let s = state.settings().backup;
    blocking(move || backup::snapshots(&s)).await?
}

#[tauri::command]
pub fn backup_restore(
    state: State<'_, AppState>,
    id: String,
    include: Option<String>,
) -> AppResult<String> {
    backup::start_restore(state.settings().backup, id, include)
}

#[tauri::command]
pub async fn backup_check(state: State<'_, AppState>) -> AppResult<(bool, String)> {
    let s = state.settings().backup;
    blocking(move || backup::check(&s)).await?
}

/// Muestra la contraseña para guardarla en el gestor de contraseñas.
#[tauri::command]
pub async fn backup_reveal_password() -> AppResult<String> {
    blocking(backup::password)
        .await?
        .ok_or_else(|| AppError::NotFound("no hay contraseña de copias guardada".into()))
}

/// Usar la contraseña de un repositorio existente (p. ej. tras reinstalar).
#[tauri::command]
pub async fn backup_set_password(password: String) -> AppResult<()> {
    blocking(move || backup::store_password(&password)).await?
}

// ── Rescate ──

#[tauri::command]
pub async fn rescue_plan(source: String, destination: String) -> AppResult<RescuePlan> {
    blocking(move || rescue::plan(&source, &destination)).await?
}

#[tauri::command]
pub async fn rescue_start(source: String, destination: String) -> AppResult<RescuePlan> {
    let plan = blocking(move || rescue::start(&source, &destination)).await??;
    action_log::record(
        &format!("Rescate de datos de {} a {}", plan.source, plan.destination),
        "rescue",
        true,
        None,
    );
    Ok(plan)
}

// ── Configuración de la app ──

#[tauri::command]
pub fn config_default_path() -> String {
    app_config::default_path()
}

#[tauri::command]
pub async fn export_config(state: State<'_, AppState>, path: String) -> AppResult<String> {
    let s = state.settings();
    blocking(move || app_config::export(&s, &path)).await?
}

#[tauri::command]
pub async fn import_config(state: State<'_, AppState>, path: String) -> AppResult<Settings> {
    let imported = blocking(move || app_config::import(&path)).await??;
    if let Ok(mut current) = state.settings.write() {
        *current = imported.clone();
    }
    action_log::record("Configuración importada", "import-config", true, None);
    Ok(imported)
}

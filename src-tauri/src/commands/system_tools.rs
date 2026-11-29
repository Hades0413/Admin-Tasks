//! Discos (montar, montar al iniciar) e instalación de .deb y AppImage.

use tauri::{AppHandle, Emitter, State};

use super::blocking;
use crate::PROGRESS_EVENT;
use crate::app::disks::{self, Disk};
use crate::app::packages::{self, Installable, InstalledAppImage};
use crate::error::{AppError, AppResult};
use crate::helper::TaskReport;
use crate::infra::privileged;
use crate::state::AppState;

// ── Discos ──

#[tauri::command]
pub async fn list_block_devices() -> AppResult<Vec<Disk>> {
    blocking(disks::list).await?
}

#[tauri::command]
pub async fn disk_mount(path: String, mount: bool) -> AppResult<TaskReport> {
    tracing::info!(%path, mount, "montaje de partición");
    disks::mount(&path, mount).await
}

/// Activa o quita el montaje al iniciar (/etc/fstab) mediante el helper.
#[tauri::command]
pub async fn disk_automount(
    app: AppHandle,
    state: State<'_, AppState>,
    path: String,
    enabled: bool,
) -> AppResult<TaskReport> {
    let task = blocking(move || disks::automount_task(&path, enabled)).await??;
    let _guard = state.try_maintenance()?;
    tracing::info!(%task, "montaje al iniciar");
    let mut reports = privileged::run_root_tasks(&[task], |r| {
        let _ = app.emit(PROGRESS_EVENT, r);
    })
    .await?;
    reports
        .pop()
        .ok_or_else(|| AppError::Internal("sin respuesta del helper".into()))
}

/// Cambiar el nombre de una partición de datos (pide contraseña).
#[tauri::command]
pub async fn disk_rename(
    app: AppHandle,
    state: State<'_, AppState>,
    path: String,
    label: String,
) -> AppResult<TaskReport> {
    let task = blocking(move || disks::rename_task(&path, &label)).await??;
    let _guard = state.try_maintenance()?;
    let mut reports = privileged::run_root_tasks(&[task], |r| {
        let _ = app.emit(PROGRESS_EVENT, r);
    })
    .await?;
    reports
        .pop()
        .ok_or_else(|| AppError::Internal("sin respuesta del helper".into()))
}

// ── Paquetes .deb y AppImage ──

#[tauri::command]
pub async fn list_installables(extra_dir: Option<String>) -> AppResult<Vec<Installable>> {
    blocking(move || packages::list_installables(extra_dir.as_deref())).await?
}

#[tauri::command]
pub async fn package_sha256(path: String) -> AppResult<String> {
    blocking(move || packages::sha256(&path)).await?
}

#[tauri::command]
pub async fn install_deb(
    app: AppHandle,
    state: State<'_, AppState>,
    path: String,
    sha256: Option<String>,
) -> AppResult<TaskReport> {
    let task = blocking(move || packages::deb_task(&path, sha256.as_deref())).await??;
    let _guard = state.try_maintenance()?;
    tracing::info!(%task, "instalación de .deb");
    let mut reports = privileged::run_root_tasks(&[task], |r| {
        let _ = app.emit(PROGRESS_EVENT, r);
    })
    .await?;
    reports
        .pop()
        .ok_or_else(|| AppError::Internal("sin respuesta del helper".into()))
}

#[tauri::command]
pub async fn install_appimage(
    path: String,
    sha256: Option<String>,
    no_sandbox: bool,
) -> AppResult<TaskReport> {
    tracing::info!(%path, no_sandbox, "instalación de AppImage");
    blocking(move || packages::install_appimage(&path, sha256.as_deref(), no_sandbox)).await?
}

#[tauri::command]
pub async fn list_appimages() -> AppResult<Vec<InstalledAppImage>> {
    blocking(packages::installed_appimages).await
}

#[tauri::command]
pub async fn remove_appimage(name: String) -> AppResult<TaskReport> {
    blocking(move || packages::remove_appimage(&name)).await?
}

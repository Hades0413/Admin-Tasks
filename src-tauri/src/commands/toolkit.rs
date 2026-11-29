//! Versiones, cuentas, niveles de seguridad y preparación del formateo.

use tauri::{AppHandle, Emitter, State};

use crate::PROGRESS_EVENT;
use crate::app::accounts::{self, AccountsReport};
use crate::app::migration::{self, DestinationCheck, ExportSummary};
use crate::app::security::levels::{self, SecurityLevel};
use crate::app::toolchains::{self, ToolAction, ToolchainInfo, env};
use crate::error::{AppError, AppResult};
use crate::helper::TaskReport;
use crate::infra::privileged;
use crate::state::AppState;

// ── Versiones ──

#[tauri::command]
pub async fn list_toolchains() -> AppResult<Vec<ToolchainInfo>> {
    Ok(tokio::task::spawn_blocking(toolchains::detect_all).await?)
}

#[tauri::command]
pub async fn toolchain_action(
    state: State<'_, AppState>,
    tool: String,
    action: ToolAction,
    target: String,
) -> AppResult<TaskReport> {
    let _guard = state.try_maintenance()?;
    toolchains::perform(&tool, action, &target).await
}

#[tauri::command]
pub fn shell_integration_status() -> env::ShellIntegration {
    env::status()
}

#[tauri::command]
pub fn set_shell_integration(enabled: bool) -> AppResult<env::ShellIntegration> {
    if enabled {
        env::enable()?
    } else {
        env::disable()?
    }
    Ok(env::status())
}

// ── Cuentas ──

#[tauri::command]
pub async fn list_accounts() -> AppResult<AccountsReport> {
    tokio::task::spawn_blocking(accounts::list).await?
}

#[tauri::command]
pub async fn account_action(
    state: State<'_, AppState>,
    action: String,
    user: String,
    group: Option<String>,
) -> AppResult<TaskReport> {
    let _guard = state.try_maintenance()?;
    accounts::perform(&action, &user, group.as_deref()).await
}

#[tauri::command]
pub async fn sudo_audit() -> AppResult<TaskReport> {
    let mut r = privileged::run_root_tasks(&["sudo-audit".to_owned()], |_| {}).await?;
    r.pop()
        .ok_or_else(|| AppError::Internal("sin resultado".into()))
}

/// Abre el panel de usuarios de GNOME (crear cuentas y contraseñas).
#[tauri::command]
pub fn open_users_settings() -> AppResult<()> {
    let spawn = |args: &[&str]| {
        std::process::Command::new("gnome-control-center")
            .args(args)
            .spawn()
    };
    spawn(&["system", "users"])
        .or_else(|_| spawn(&["user-accounts"]))
        .map(|_| ())
        .map_err(|e| AppError::NotFound(format!("gnome-control-center: {e}")))
}

// ── Niveles de seguridad ──

#[tauri::command]
pub fn list_security_levels() -> Vec<SecurityLevel> {
    levels::levels()
}

#[tauri::command]
pub async fn apply_security_level(
    app: AppHandle,
    state: State<'_, AppState>,
    level: String,
    fixes: Vec<String>,
) -> AppResult<Vec<TaskReport>> {
    let _guard = state.try_maintenance()?;
    levels::apply(&level, &fixes, &state.settings(), &state.systemd, |r| {
        let _ = app.emit(PROGRESS_EVENT, r);
    })
    .await
}

// ── Preparar formateo ──

#[tauri::command]
pub fn migration_suggested_destination() -> String {
    migration::suggested_destination()
}

#[tauri::command]
pub fn check_migration_destination(path: String) -> DestinationCheck {
    migration::check_destination(&path)
}

#[tauri::command]
pub async fn export_environment(path: String) -> AppResult<ExportSummary> {
    tokio::task::spawn_blocking(move || migration::export(&path)).await?
}

// ── Aplicaciones ──

#[tauri::command]
pub async fn list_applications() -> AppResult<Vec<crate::app::applications::AppInfo>> {
    Ok(tokio::task::spawn_blocking(crate::app::applications::list).await?)
}

#[tauri::command]
pub async fn uninstall_plan(id: String) -> AppResult<crate::app::uninstall::UninstallPlan> {
    tokio::task::spawn_blocking(move || crate::app::uninstall::plan(&id)).await?
}

#[tauri::command]
pub async fn uninstall_application(
    state: State<'_, AppState>,
    id: String,
    residues: Vec<String>,
) -> AppResult<Vec<TaskReport>> {
    let _guard = state.try_maintenance()?;
    tracing::info!(%id, n = residues.len(), "desinstalación completa");
    crate::app::uninstall::run(&id, &residues).await
}

/// Gestores de versiones detectados (mise, nvm, SDKMAN, pyenv…) y conflictos entre ellos.
#[tauri::command]
pub async fn list_version_managers() -> AppResult<crate::app::toolchains::managers::ManagersReport>
{
    tokio::task::spawn_blocking(crate::app::toolchains::managers::detect)
        .await
        .map_err(|e| AppError::Internal(e.to_string()))
}

// ── Proyectos ──

/// Proyectos de las carpetas configuradas: git, versiones que piden y artefactos.
#[tauri::command]
pub async fn list_projects(
    state: State<'_, AppState>,
) -> AppResult<Vec<crate::app::projects::ProjectInfo>> {
    let settings = state.settings();
    tokio::task::spawn_blocking(move || crate::app::projects::list(&settings))
        .await
        .map_err(|e| AppError::Internal(e.to_string()))
}

/// Borra artefactos regenerables (node_modules, target…) de un proyecto detectado.
#[tauri::command]
pub async fn clean_project_artifacts(
    state: State<'_, AppState>,
    path: String,
    names: Vec<String>,
) -> AppResult<Vec<TaskReport>> {
    let settings = state.settings();
    tracing::info!(%path, ?names, "limpieza de artefactos");
    tokio::task::spawn_blocking(move || crate::app::projects::clean(&settings, &path, &names))
        .await
        .map_err(|e| AppError::Internal(e.to_string()))?
}

/// Instala las versiones de lenguaje que pide un proyecto (mise o nvm).
#[tauri::command]
pub async fn install_project_versions(
    state: State<'_, AppState>,
    path: String,
) -> AppResult<TaskReport> {
    let settings = state.settings();
    crate::app::projects::install_versions(&settings, &path).await
}

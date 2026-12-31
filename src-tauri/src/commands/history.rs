//! Historial con deshacer, puntos de restauración y herramientas recomendadas.

use tauri::{AppHandle, Emitter, State};

use crate::PROGRESS_EVENT;
use crate::app::action_log::{self, ActionEntry};
use crate::app::recommended::{self, RecommendedTool};
use crate::app::restore_points::{self, SnapshotList, TimeshiftStatus};
use crate::app::startup;
use crate::domain::apt::FullUpgrade;
use crate::domain::service::{ServiceAction, ServiceScope};
use crate::error::{AppError, AppResult};
use crate::helper::TaskReport;
use crate::infra::privileged;
use crate::infra::systemd::UnitName;
use crate::state::AppState;

pub(super) async fn root_one(app: &AppHandle, task: String) -> AppResult<TaskReport> {
    let mut reports = privileged::run_root_tasks(&[task], |r| {
        let _ = app.emit(PROGRESS_EVENT, r);
    })
    .await?;
    reports
        .pop()
        .ok_or_else(|| AppError::Internal("sin resultado".into()))
}

// ── Historial ──

#[tauri::command]
pub async fn list_actions() -> AppResult<Vec<ActionEntry>> {
    Ok(tokio::task::spawn_blocking(action_log::list).await?)
}

#[tauri::command]
pub async fn clear_actions() -> AppResult<()> {
    tokio::task::spawn_blocking(action_log::clear).await?
}

fn parse_scope(s: &str) -> AppResult<ServiceScope> {
    match s {
        "system" => Ok(ServiceScope::System),
        "user" => Ok(ServiceScope::User),
        _ => Err(AppError::InvalidInput(format!("ámbito no válido: {s}"))),
    }
}

fn parse_service_action(s: &str) -> AppResult<ServiceAction> {
    match s {
        "start" => Ok(ServiceAction::Start),
        "stop" => Ok(ServiceAction::Stop),
        "enable" => Ok(ServiceAction::Enable),
        "disable" => Ok(ServiceAction::Disable),
        _ => Err(AppError::InvalidInput(format!("acción no válida: {s}"))),
    }
}

pub fn service_action_name(a: ServiceAction) -> &'static str {
    match a {
        ServiceAction::Start => "start",
        ServiceAction::Stop => "stop",
        ServiceAction::Restart => "restart",
        ServiceAction::Enable => "enable",
        ServiceAction::Disable => "disable",
    }
}

pub fn scope_name(s: ServiceScope) -> &'static str {
    match s {
        ServiceScope::System => "system",
        ServiceScope::User => "user",
    }
}

/// Inversa de una acción sobre un servicio, según su estado previo.
pub fn service_undo(
    scope: ServiceScope,
    unit: &str,
    action: ServiceAction,
    was_active: bool,
    was_enabled: bool,
) -> Option<String> {
    let inverse = match action {
        ServiceAction::Start if !was_active => "stop",
        ServiceAction::Stop if was_active => "start",
        ServiceAction::Enable if !was_enabled => "disable",
        ServiceAction::Disable if was_enabled => "enable",
        _ => return None,
    };
    Some(format!("service:{}:{inverse}:{unit}", scope_name(scope)))
}

pub fn service_title(unit: &str, action: ServiceAction) -> String {
    let verb = match action {
        ServiceAction::Start => "iniciado",
        ServiceAction::Stop => "detenido",
        ServiceAction::Restart => "reiniciado",
        ServiceAction::Enable => "activado al arrancar",
        ServiceAction::Disable => "desactivado al arrancar",
    };
    format!("{unit}: {verb}")
}

/// Ejecuta una acción de deshacer. Todas las formas se validan de nuevo aquí.
async fn run_undo(app: &AppHandle, state: &AppState, spec: &str) -> AppResult<TaskReport> {
    if let Some(id) = spec.strip_prefix("flatpak-install:") {
        return recommended::flatpak(id, true).await;
    }
    if let Some(id) = spec.strip_prefix("flatpak-uninstall:") {
        return recommended::flatpak(id, false).await;
    }
    if let Some(rest) = spec.strip_prefix("service:") {
        let mut parts = rest.splitn(3, ':');
        let (Some(scope), Some(action), Some(unit)) = (parts.next(), parts.next(), parts.next())
        else {
            return Err(AppError::InvalidInput(
                "acción de servicio mal formada".into(),
            ));
        };
        let scope = parse_scope(scope)?;
        let action = parse_service_action(action)?;
        let unit = UnitName::parse(unit)?;
        let before = state.systemd.unit_status(scope, &unit).await.ok();
        state
            .systemd
            .perform(scope, std::slice::from_ref(&unit), action)
            .await?;
        let title = service_title(unit.as_str(), action);
        let undo = before.and_then(|b| {
            service_undo(
                scope,
                unit.as_str(),
                action,
                b.is_active(),
                b.unit_file_state.as_deref() == Some("enabled"),
            )
        });
        action_log::record(&title, spec, true, undo);
        return Ok(TaskReport {
            task: spec.to_owned(),
            ok: true,
            message: title,
            freed_bytes: 0,
            kept_back: 0,
            output: String::new(),
        });
    }
    if let Some(rest) = spec.strip_prefix("startup:") {
        let (on, file) = rest
            .split_once(':')
            .ok_or_else(|| AppError::InvalidInput("acción de inicio mal formada".into()))?;
        let enabled = match on {
            "on" => true,
            "off" => false,
            _ => {
                return Err(AppError::InvalidInput(
                    "acción de inicio mal formada".into(),
                ));
            }
        };
        let file = file.to_owned();
        let f = file.clone();
        tokio::task::spawn_blocking(move || set_startup_logged(&f, enabled)).await??;
        return Ok(TaskReport {
            task: spec.to_owned(),
            ok: true,
            message: format!(
                "{file}: {}",
                if enabled {
                    "se abrirá al iniciar"
                } else {
                    "ya no se abre al iniciar"
                }
            ),
            freed_bytes: 0,
            kept_back: 0,
            output: String::new(),
        });
    }
    // Cualquier otra cosa debe ser una tarea de la lista cerrada del helper.
    let _guard = state.try_maintenance()?;
    root_one(app, spec.to_owned()).await
}

/// Activa/desactiva una app de inicio y lo anota con su inversa.
pub fn set_startup_logged(file: &str, enabled: bool) -> AppResult<()> {
    let before = startup::list()
        .ok()
        .and_then(|l| l.into_iter().find(|a| a.file == file));
    startup::set_enabled(file, enabled)?;
    let name = before.as_ref().map_or(file.to_owned(), |a| a.name.clone());
    let undo = before
        .filter(|a| a.enabled != enabled)
        .map(|_| format!("startup:{}:{file}", if enabled { "off" } else { "on" }));
    action_log::record(
        &format!(
            "{name}: {}",
            if enabled {
                "se abrirá al iniciar"
            } else {
                "ya no se abre al iniciar"
            }
        ),
        &format!("startup:{}:{file}", if enabled { "on" } else { "off" }),
        true,
        undo,
    );
    Ok(())
}

#[tauri::command]
pub async fn undo_action(
    app: AppHandle,
    state: State<'_, AppState>,
    id: u64,
) -> AppResult<TaskReport> {
    let entry = tokio::task::spawn_blocking(move || action_log::get(id)).await??;
    if entry.undone {
        return Err(AppError::InvalidInput("esta acción ya se deshizo".into()));
    }
    let spec = entry
        .undo
        .ok_or_else(|| AppError::InvalidInput("esta acción no se puede deshacer".into()))?;
    tracing::info!(%spec, "deshacer acción");
    let report = run_undo(&app, &state, &spec).await?;
    if report.ok {
        tokio::task::spawn_blocking(move || action_log::mark_undone(id)).await??;
    }
    Ok(report)
}

// ── Puntos de restauración ──

#[tauri::command]
pub async fn timeshift_status() -> AppResult<TimeshiftStatus> {
    Ok(tokio::task::spawn_blocking(restore_points::status).await?)
}

#[tauri::command]
pub async fn timeshift_list(app: AppHandle) -> AppResult<SnapshotList> {
    let r = root_one(&app, "timeshift-list".into()).await?;
    if !r.ok {
        return Err(AppError::Internal(format!(
            "Timeshift no pudo listar los puntos: {}",
            r.output.trim()
        )));
    }
    Ok(restore_points::parse_list(&r.output))
}

#[tauri::command]
pub async fn timeshift_create(app: AppHandle, state: State<'_, AppState>) -> AppResult<TaskReport> {
    let _guard = state.try_maintenance()?;
    root_one(&app, "timeshift-create".into()).await
}

#[tauri::command]
pub async fn timeshift_delete(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
) -> AppResult<TaskReport> {
    let _guard = state.try_maintenance()?;
    // El helper vuelve a validar el nombre (AAAA-MM-DD_HH-MM-SS).
    root_one(&app, format!("timeshift-delete:{name}")).await
}

/// Actualiza el sistema; si está activado y Timeshift configurado, crea antes
/// un punto de restauración y no actualiza si falla.
#[tauri::command]
pub async fn system_update(app: AppHandle, state: State<'_, AppState>) -> AppResult<TaskReport> {
    update_system(app, state, "system-update", "system-update-snapshot").await
}

/// Como [`system_update`], pero con `full-upgrade` (la interfaz pide
/// confirmación mostrando lo que se instalará y se quitará, y el ayudante no
/// hace nada que se salga de eso).
#[tauri::command]
pub async fn system_full_upgrade(
    app: AppHandle,
    state: State<'_, AppState>,
    approved: FullUpgrade,
) -> AppResult<TaskReport> {
    if !approved.is_valid() {
        return Err(AppError::InvalidInput(
            "lista de cambios aprobados no válida".into(),
        ));
    }
    let spec = approved.to_spec();
    update_system(
        app,
        state,
        &format!("system-full-upgrade:{spec}"),
        &format!("system-full-upgrade-snapshot:{spec}"),
    )
    .await
}

async fn update_system(
    app: AppHandle,
    state: State<'_, AppState>,
    plain: &str,
    with_snapshot: &str,
) -> AppResult<TaskReport> {
    let wanted = state.settings().restore_point_before_update;
    let configured = tokio::task::spawn_blocking(|| restore_points::status().configured).await?;
    crate::app::updates::invalidate_cache();
    let task = if wanted && configured {
        with_snapshot
    } else {
        plain
    };
    let _guard = state.try_maintenance()?;
    root_one(&app, task.into()).await
}

/// Abre Timeshift (para configurarlo o restaurar un punto).
#[tauri::command]
pub async fn open_timeshift() -> AppResult<()> {
    crate::app::apps_catalog::launch("timeshift-gtk").await
}

// ── Herramientas recomendadas ──

#[tauri::command]
pub async fn list_recommended_tools() -> AppResult<Vec<RecommendedTool>> {
    tokio::task::spawn_blocking(recommended::list).await?
}

#[tauri::command]
pub async fn install_recommended_tool(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> AppResult<TaskReport> {
    let (apt_task, flatpak) = recommended::resolve(&id)?;
    match (apt_task, flatpak) {
        (Some(task), _) => {
            let _guard = state.try_maintenance()?;
            root_one(&app, task).await
        }
        (_, Some(fid)) => recommended::flatpak(&fid, true).await,
        _ => Err(AppError::Config(format!("herramienta mal definida: {id}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn service_inverses_depend_on_previous_state() {
        let s = ServiceScope::User;
        assert_eq!(
            service_undo(s, "a.service", ServiceAction::Start, false, false),
            Some("service:user:stop:a.service".into())
        );
        assert_eq!(
            service_undo(s, "a.service", ServiceAction::Start, true, false),
            None
        );
        assert_eq!(
            service_undo(
                ServiceScope::System,
                "a.service",
                ServiceAction::Disable,
                false,
                true
            ),
            Some("service:system:enable:a.service".into())
        );
        assert_eq!(
            service_undo(s, "a.service", ServiceAction::Restart, true, true),
            None
        );
    }
}

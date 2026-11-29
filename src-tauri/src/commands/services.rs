use tauri::State;

use crate::domain::service::{DevService, ServiceAction, ServiceScope, UnitStatus};
use crate::error::AppResult;
use crate::infra::systemd::UnitName;
use crate::state::AppState;

#[tauri::command]
pub async fn list_dev_services(state: State<'_, AppState>) -> AppResult<Vec<DevService>> {
    state.dev_services.list().await
}

#[tauri::command]
pub async fn dev_service_action(
    state: State<'_, AppState>,
    id: String,
    action: ServiceAction,
) -> AppResult<DevService> {
    tracing::info!(%id, ?action, "acción sobre servicio de desarrollo");
    state.dev_services.perform(&id, action).await
}

#[tauri::command]
pub async fn list_system_services(
    state: State<'_, AppState>,
    scope: ServiceScope,
) -> AppResult<Vec<UnitStatus>> {
    state.systemd.list_services(scope).await
}

#[tauri::command]
pub async fn system_service_action(
    state: State<'_, AppState>,
    unit: String,
    scope: ServiceScope,
    action: ServiceAction,
) -> AppResult<UnitStatus> {
    let unit = UnitName::parse(&unit)?;
    tracing::info!(
        unit = unit.as_str(),
        ?scope,
        ?action,
        "acción sobre unidad de systemd"
    );
    let before = state.systemd.unit_status(scope, &unit).await.ok();
    state
        .systemd
        .perform(scope, std::slice::from_ref(&unit), action)
        .await?;
    let undo = before.and_then(|b| {
        super::history::service_undo(
            scope,
            unit.as_str(),
            action,
            b.is_active(),
            b.unit_file_state.as_deref() == Some("enabled"),
        )
    });
    crate::app::action_log::record(
        &super::history::service_title(unit.as_str(), action),
        &format!(
            "service:{}:{}:{}",
            super::history::scope_name(scope),
            super::history::service_action_name(action),
            unit.as_str()
        ),
        true,
        undo,
    );
    state.systemd.unit_status(scope, &unit).await
}

use tauri::State;

use crate::domain::service::ServiceScope;
use crate::error::AppResult;
use crate::infra::journal;
use crate::infra::systemd::UnitName;
use crate::state::AppState;

#[tauri::command]
pub async fn service_logs(unit: String, scope: ServiceScope, lines: u32) -> AppResult<Vec<String>> {
    let unit = UnitName::parse(&unit)?;
    journal::unit_logs(scope, &unit, lines).await
}

#[tauri::command]
pub async fn container_logs(
    state: State<'_, AppState>,
    id: String,
    lines: u32,
) -> AppResult<Vec<String>> {
    state.docker.logs(&id, lines).await
}

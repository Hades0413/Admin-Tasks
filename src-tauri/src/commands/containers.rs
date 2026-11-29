use tauri::State;

use crate::domain::container::{ContainerAction, ContainerInfo};
use crate::error::AppResult;
use crate::state::AppState;

#[tauri::command]
pub async fn list_containers(state: State<'_, AppState>) -> AppResult<Vec<ContainerInfo>> {
    state.docker.list().await
}

#[tauri::command]
pub async fn container_action(
    state: State<'_, AppState>,
    id: String,
    action: ContainerAction,
) -> AppResult<()> {
    tracing::info!(%id, ?action, "acción sobre contenedor");
    state.docker.perform(&id, action).await
}

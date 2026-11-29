use std::sync::Arc;

use tauri::State;

use crate::domain::process::{KillMode, ProcessInfo};
use crate::error::{AppError, AppResult};
use crate::state::AppState;

#[tauri::command]
pub async fn list_processes(state: State<'_, AppState>) -> AppResult<Vec<ProcessInfo>> {
    let tracker = Arc::clone(&state.processes);
    tokio::task::spawn_blocking(move || {
        tracker
            .lock()
            .map(|mut t| t.snapshot())
            .map_err(|_| AppError::Internal("monitor de procesos bloqueado".into()))
    })
    .await?
}

#[tauri::command]
pub async fn kill_process(state: State<'_, AppState>, pid: u32, mode: KillMode) -> AppResult<()> {
    let tracker = Arc::clone(&state.processes);
    tokio::task::spawn_blocking(move || {
        tracker
            .lock()
            .map_err(|_| AppError::Internal("monitor de procesos bloqueado".into()))?
            .signal(pid, mode)
    })
    .await?
}

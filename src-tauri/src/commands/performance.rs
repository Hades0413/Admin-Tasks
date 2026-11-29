use tauri::State;

use crate::domain::performance::{DiskInfo, PerformanceSample, SystemInfo};
use crate::error::AppResult;
use crate::infra::sysmon;
use crate::state::AppState;

#[tauri::command]
pub async fn get_system_info() -> AppResult<SystemInfo> {
    Ok(tokio::task::spawn_blocking(sysmon::system_info).await?)
}

#[tauri::command]
pub fn get_performance_history(state: State<'_, AppState>) -> Vec<PerformanceSample> {
    state.performance.snapshot()
}

#[tauri::command]
pub async fn list_disks() -> AppResult<Vec<DiskInfo>> {
    Ok(tokio::task::spawn_blocking(sysmon::disks).await?)
}

/// La interfaz muestra gráficas en tiempo real (Rendimiento o Procesos).
pub static LIVE_METRICS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// La interfaz avisa si la pestaña visible necesita muestras cada segundo
/// (si no, el muestreador va cada 2 s con la ventana visible).
#[tauri::command]
pub fn set_live_metrics(live: bool) {
    LIVE_METRICS.store(live, std::sync::atomic::Ordering::Relaxed);
}

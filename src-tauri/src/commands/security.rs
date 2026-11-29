use serde::Serialize;
use tauri::State;

use crate::app::security::{fixes, ports, trivy};
use crate::app::settings::Settings;
use crate::domain::security::Connection;
use crate::domain::security::{ListeningSocket, SecurityReport};
use crate::domain::service::ServiceScope;
use crate::error::AppResult;
use crate::helper::TaskReport;
use crate::infra::systemd::UnitName;
use crate::state::AppState;

/// Última auditoría completa (Inicio la reutiliza si es reciente).
static LAST_SCAN: crate::util::Cached<SecurityReport> = crate::util::Cached::new();

#[tauri::command]
pub async fn run_security_scan(
    state: State<'_, AppState>,
    max_age_secs: Option<u64>,
) -> AppResult<SecurityReport> {
    if let Some(s) = max_age_secs.filter(|s| *s > 0)
        && let Some(report) = LAST_SCAN.get(std::time::Duration::from_secs(s))
    {
        return Ok(report);
    }
    // Si ya hay uno en curso (p. ej. Inicio y Seguridad a la vez), se espera y se
    // reutiliza su resultado en lugar de lanzar otro o devolver un error.
    let _guard = match state.scan_lock.try_lock() {
        Ok(g) => g,
        Err(_) => {
            let g = state.scan_lock.lock().await;
            if let Some(report) = LAST_SCAN.get(std::time::Duration::from_secs(60)) {
                return Ok(report);
            }
            g
        }
    };
    let report = state
        .scanner
        .run(&state.systemd, &state.docker, state.settings())
        .await?;
    LAST_SCAN.set(report.clone());
    Ok(report)
}

/// Unidad instalada del catálogo para un puerto (caché de 60 s: no cambia a menudo).
async fn unit_for_port(state: &AppState, port: u16) -> Option<(String, ServiceScope, String)> {
    type Map = std::collections::HashMap<u16, Option<(String, ServiceScope, String)>>;
    static CACHE: std::sync::Mutex<Option<(std::time::Instant, Map)>> = std::sync::Mutex::new(None);
    if let Ok(mut c) = CACHE.lock() {
        if c.as_ref().is_some_and(|(t, _)| t.elapsed().as_secs() >= 60) {
            *c = None;
        }
        if let Some(hit) = c.as_ref().and_then(|(_, m)| m.get(&port)) {
            return hit.clone();
        }
    }
    let mut found = None;
    'outer: for entry in state.dev_services.by_port(port) {
        for unit in &entry.units {
            let Ok(name) = UnitName::parse(unit) else {
                continue;
            };
            if let Ok(st) = state.systemd.unit_status(entry.scope, &name).await
                && st.load_state == "loaded"
            {
                found = Some((unit.clone(), entry.scope, entry.name.clone()));
                break 'outer;
            }
        }
    }
    if let Ok(mut c) = CACHE.lock() {
        c.get_or_insert_with(|| (std::time::Instant::now(), Map::new()))
            .1
            .insert(port, found.clone());
    }
    found
}

#[tauri::command]
pub async fn list_listening_ports(state: State<'_, AppState>) -> AppResult<Vec<ListeningSocket>> {
    let containers = state.docker.list().await.ok();
    let mut sockets =
        tokio::task::spawn_blocking(move || ports::listening_sockets(containers.as_deref()))
            .await?;
    // Quién abre cada puerto: el servicio del proceso (cgroup) o, si es de root
    // (no se ve su proceso), el servicio del catálogo que usa ese puerto.
    for s in sockets.iter_mut().filter(|s| s.container.is_none()) {
        let resolved = match s.pid {
            Some(pid) => ports::unit_of_pid(pid).map(|(u, sc)| (u, sc, None)),
            None => unit_for_port(&state, s.port)
                .await
                .map(|(u, sc, n)| (u, sc, Some(n))),
        };
        if let Some((unit, scope, name)) = resolved {
            s.unit = Some(unit);
            s.unit_scope = Some(scope);
            s.service = name;
        }
    }
    Ok(sockets)
}

#[tauri::command]
pub fn firewall_status() -> crate::domain::security::FirewallStatus {
    ports::firewall_status()
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigPaths {
    pub config_dir: Option<String>,
    pub scan_roots: Vec<String>,
}

#[tauri::command]
pub fn get_config_paths(state: State<'_, AppState>) -> ConfigPaths {
    ConfigPaths {
        config_dir: Settings::config_dir().map(|p| p.display().to_string()),
        scan_roots: state.settings().scan_roots,
    }
}

#[tauri::command]
pub async fn list_connections() -> AppResult<Vec<Connection>> {
    Ok(tokio::task::spawn_blocking(ports::connections).await?)
}

#[tauri::command]
pub async fn apply_security_fix(state: State<'_, AppState>, fix: String) -> AppResult<TaskReport> {
    let _guard = state.try_maintenance()?;
    tracing::info!(%fix, "aplicando arreglo de seguridad");
    LAST_SCAN.clear();
    crate::app::updates::invalidate_cache();
    fixes::apply(&fix, &state.settings(), &state.systemd).await
}

#[tauri::command]
pub fn trivy_engine() -> Option<&'static str> {
    trivy::engine()
}

/// Escanea las imágenes de los contenedores en ejecución (una a una, con progreso).
#[tauri::command]
pub async fn scan_container_images(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> AppResult<Vec<trivy::ImageScan>> {
    use tauri::Emitter;
    let _guard = state.try_maintenance()?;
    let containers = state.docker.list().await?;
    let mut images: Vec<String> = containers
        .into_iter()
        .filter(|c| c.state == "running")
        .map(|c| c.image)
        .collect();
    images.sort();
    images.dedup();
    let mut out = Vec::new();
    for (i, image) in images.iter().enumerate() {
        let _ = app.emit(crate::PROGRESS_EVENT, serde_json::json!({ "task": "trivy", "message": format!("Analizando {image} ({}/{})", i + 1, images.len()) }));
        out.push(trivy::scan_image(image).await);
    }
    Ok(out)
}

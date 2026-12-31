//! Estado compartido de la aplicación (inyección de dependencias manual).

use std::collections::VecDeque;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, RwLock};

use crate::app::catalog::Catalog;
use crate::app::dev_services::DevServices;
use crate::app::maintenance::cleanup::Cleanup;
use crate::app::security::Scanner;
use crate::app::settings::Settings;
use crate::domain::performance::PerformanceSample;
use crate::error::{AppError, AppResult};
use crate::infra::docker::DockerClient;
use crate::infra::history::HistoryStore;
use crate::infra::sysmon::ProcessTracker;
use crate::infra::systemd::SystemdClient;

/// Muestras de rendimiento retenidas (1 por segundo → 2 minutos).
pub const HISTORY_CAPACITY: usize = 120;

#[derive(Clone, Default)]
pub struct PerformanceHistory(Arc<RwLock<VecDeque<PerformanceSample>>>);

impl PerformanceHistory {
    pub fn push(&self, sample: PerformanceSample) {
        if let Ok(mut buf) = self.0.write() {
            if buf.len() == HISTORY_CAPACITY {
                buf.pop_front();
            }
            buf.push_back(sample);
        }
    }

    pub fn snapshot(&self) -> Vec<PerformanceSample> {
        self.0
            .read()
            .map(|b| b.iter().cloned().collect())
            .unwrap_or_default()
    }
}

pub struct AppState {
    /// Ajustes editables en caliente desde la interfaz.
    pub settings: Arc<RwLock<Settings>>,
    pub systemd: SystemdClient,
    pub docker: DockerClient,
    pub dev_services: DevServices,
    pub scanner: Scanner,
    pub processes: Arc<Mutex<ProcessTracker>>,
    pub performance: PerformanceHistory,
    /// `None` si la base de datos no se pudo abrir (la app sigue funcionando).
    pub history: Option<Arc<HistoryStore>>,
    pub cleanup: Cleanup,
    /// Evita lanzar dos auditorías a la vez.
    pub scan_lock: tokio::sync::Mutex<()>,
    /// Evita solapar tareas de mantenimiento/perfiles (apt no admite concurrencia).
    pub maintenance_lock: tokio::sync::Mutex<()>,
    /// Los cambios de tema llegan por señal (no hace falta sondear).
    pub appearance_watched: AtomicBool,
}

impl AppState {
    pub async fn init() -> AppResult<Self> {
        let settings = Settings::load();
        let systemd = SystemdClient::connect().await?;
        let catalog = Catalog::load()?;
        let home = dirs::home_dir().ok_or_else(|| AppError::Internal("sin HOME".into()))?;
        let history = dirs::data_dir()
            .map(|d| d.join("admin-tasks/metrics.db"))
            .and_then(|path| match HistoryStore::open(&path) {
                Ok(store) => Some(Arc::new(store)),
                Err(err) => {
                    tracing::error!("historial deshabilitado: {err}");
                    None
                }
            });

        Ok(Self {
            dev_services: DevServices::new(catalog, systemd.clone()),
            settings: Arc::new(RwLock::new(settings)),
            history,
            cleanup: Cleanup::new(home, DockerClient),
            systemd,
            docker: DockerClient,
            scanner: Scanner::with_default_checks(),
            processes: Arc::new(Mutex::new(ProcessTracker::new())),
            appearance_watched: AtomicBool::new(false),
            performance: PerformanceHistory::default(),
            scan_lock: tokio::sync::Mutex::new(()),
            maintenance_lock: tokio::sync::Mutex::new(()),
        })
    }

    /// Suelta lo que solo sirve a la interfaz (se ha destruido la ventana).
    pub fn release_ui_caches(&self) {
        if let Ok(mut processes) = self.processes.lock() {
            processes.release();
        }
    }

    /// Copia de los ajustes actuales.
    pub fn settings(&self) -> Settings {
        self.settings.read().map(|s| s.clone()).unwrap_or_default()
    }

    pub fn try_maintenance(&self) -> AppResult<tokio::sync::MutexGuard<'_, ()>> {
        self.maintenance_lock.try_lock().map_err(|_| {
            AppError::InvalidInput("ya hay una tarea de mantenimiento en curso".into())
        })
    }
}

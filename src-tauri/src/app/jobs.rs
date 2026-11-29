//! Tareas largas en segundo plano (rescate de datos, copias de seguridad).
//!
//! Cada tipo de tarea tiene un único hueco: no se pueden lanzar dos a la vez.
//! La interfaz consulta el estado solo mientras hay una en marcha.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use serde::Serialize;

use crate::error::{AppError, AppResult};

const MAX_LOG_LINES: usize = 200;

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct JobStatus {
    pub kind: String,
    pub running: bool,
    /// 0.0 – 1.0 si se conoce.
    pub progress: Option<f64>,
    /// Línea de estado legible («1,2 GB de 40 GB · 35 MB/s»).
    pub message: String,
    /// Resultado final (`None` mientras corre).
    pub ok: Option<bool>,
    pub summary: String,
    /// Avisos acumulados (p. ej. archivos que no se pudieron leer).
    pub problems: Vec<String>,
    pub started_ms: u64,
    pub finished_ms: Option<u64>,
}

struct Slot {
    status: JobStatus,
    cancel: Arc<AtomicBool>,
}

fn slots() -> &'static Mutex<HashMap<String, Slot>> {
    static SLOTS: OnceLock<Mutex<HashMap<String, Slot>>> = OnceLock::new();
    SLOTS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Manejador que la tarea usa para informar de su avance.
#[derive(Clone)]
pub struct JobHandle {
    kind: String,
    cancel: Arc<AtomicBool>,
}

impl JobHandle {
    pub fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    fn with(&self, f: impl FnOnce(&mut JobStatus)) {
        if let Ok(mut s) = slots().lock()
            && let Some(slot) = s.get_mut(&self.kind)
        {
            f(&mut slot.status);
        }
    }

    pub fn progress(&self, progress: Option<f64>, message: impl Into<String>) {
        let message = message.into();
        self.with(|s| {
            s.progress = progress.map(|p| p.clamp(0.0, 1.0));
            s.message = message;
        });
    }

    pub fn problem(&self, line: impl Into<String>) {
        let line = line.into();
        self.with(|s| {
            if s.problems.len() < MAX_LOG_LINES && !s.problems.contains(&line) {
                s.problems.push(line);
            }
        });
    }

    pub fn finish(&self, ok: bool, summary: impl Into<String>) {
        let summary = summary.into();
        self.with(|s| {
            s.running = false;
            s.ok = Some(ok);
            s.summary = summary;
            s.finished_ms = Some(crate::util::now_ms());
            if ok {
                s.progress = Some(1.0);
            }
        });
    }
}

/// Reserva el hueco de `kind`; falla si ya hay una tarea de ese tipo en marcha.
pub fn start(kind: &str, message: &str) -> AppResult<JobHandle> {
    let mut s = slots()
        .lock()
        .map_err(|_| AppError::Internal("tareas bloqueadas".into()))?;
    if s.get(kind).is_some_and(|slot| slot.status.running) {
        return Err(AppError::InvalidInput(
            "ya hay una tarea de este tipo en marcha".into(),
        ));
    }
    let cancel = Arc::new(AtomicBool::new(false));
    s.insert(
        kind.to_owned(),
        Slot {
            status: JobStatus {
                kind: kind.to_owned(),
                running: true,
                message: message.to_owned(),
                started_ms: crate::util::now_ms(),
                ..Default::default()
            },
            cancel: cancel.clone(),
        },
    );
    Ok(JobHandle {
        kind: kind.to_owned(),
        cancel,
    })
}

pub fn status(kind: &str) -> Option<JobStatus> {
    slots().lock().ok()?.get(kind).map(|s| s.status.clone())
}

pub fn cancel(kind: &str) {
    if let Ok(s) = slots().lock()
        && let Some(slot) = s.get(kind)
    {
        slot.cancel.store(true, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_job_per_kind() {
        let h = start("test-a", "empezando").unwrap();
        assert!(start("test-a", "otra").is_err());
        h.progress(Some(0.5), "mitad");
        h.problem("archivo.txt");
        h.problem("archivo.txt");
        assert_eq!(status("test-a").unwrap().problems.len(), 1);
        cancel("test-a");
        assert!(h.cancelled());
        h.finish(false, "cancelado");
        let s = status("test-a").unwrap();
        assert!(!s.running && s.ok == Some(false));
        // Terminada: se puede volver a lanzar
        assert!(start("test-a", "de nuevo").is_ok());
    }
}

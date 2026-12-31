//! Ventana principal bajo demanda.
//!
//! La interfaz (WebKit) solo hace falta mientras se ve: la vigilancia, las
//! alertas y las tareas viven en el proceso principal. Por eso:
//! - Al arrancar minimizada (inicio con el sistema) no se crea la ventana.
//! - Si se cierra a la bandeja y sigue oculta [`UNLOAD_AFTER`], se destruye y
//!   se libera toda la memoria de WebKit; al volver a abrirla se crea de nuevo.
//! - Lo que haya que mostrar mientras se crea (abrir una pestaña desde una
//!   notificación, la vista previa de un modo) queda pendiente y la interfaz lo
//!   recoge al cargar con [`take_pending`].

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, WebviewWindow, WebviewWindowBuilder};

pub const MAIN: &str = "main";
/// Tiempo oculta en la bandeja antes de liberar la interfaz.
const UNLOAD_AFTER: Duration = Duration::from_secs(60);

/// Cambia cada vez que la ventana se muestra u oculta: un temporizador de
/// liberación solo actúa si nadie la ha vuelto a abrir desde entonces.
static GENERATION: AtomicU64 = AtomicU64::new(0);
static PENDING: Mutex<Vec<PendingEvent>> = Mutex::new(Vec::new());

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct PendingEvent {
    pub event: String,
    pub payload: String,
}

fn create(app: &AppHandle) -> tauri::Result<WebviewWindow> {
    let config = app
        .config()
        .app
        .windows
        .iter()
        .find(|w| w.label == MAIN)
        .cloned()
        .ok_or_else(|| tauri::Error::WindowNotFound)?;
    let window = WebviewWindowBuilder::from_config(app, &config)?.build()?;
    crate::infra::webview::tune(&window);
    Ok(window)
}

/// Muestra la ventana (creándola si hace falta). Devuelve `true` si se creó:
/// en ese caso la interfaz aún no escucha eventos y hay que usar [`send`].
pub fn show(app: &AppHandle) -> bool {
    GENERATION.fetch_add(1, Ordering::Relaxed);
    let (window, created) = match app.get_webview_window(MAIN) {
        Some(w) => (w, false),
        None => match create(app) {
            Ok(w) => (w, true),
            Err(err) => {
                tracing::error!("no se pudo crear la ventana: {err}");
                return false;
            }
        },
    };
    let _ = window.show();
    let _ = window.unminimize();
    let _ = window.set_focus();
    created
}

/// Envía un evento a la interfaz; si la ventana se acaba de crear, lo deja
/// pendiente para que lo recoja al cargar.
pub fn send(app: &AppHandle, just_created: bool, event: &str, payload: &str) {
    if just_created {
        if let Ok(mut p) = PENDING.lock() {
            p.push(PendingEvent {
                event: event.to_owned(),
                payload: payload.to_owned(),
            });
        }
    } else {
        let _ = app.emit(event, payload);
    }
}

/// Eventos que llegaron mientras se creaba la ventana (una sola vez).
pub fn take_pending() -> Vec<PendingEvent> {
    PENDING
        .lock()
        .map(|mut p| std::mem::take(&mut *p))
        .unwrap_or_default()
}

/// Oculta la ventana en la bandeja y programa liberar la interfaz.
pub fn hide_to_tray(window: &WebviewWindow) {
    let _ = window.hide();
    let generation = GENERATION.fetch_add(1, Ordering::Relaxed) + 1;
    let app = window.app_handle().clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(UNLOAD_AFTER).await;
        if GENERATION.load(Ordering::Relaxed) != generation {
            return; // se volvió a abrir (u ocultar) entretanto
        }
        if let Some(w) = app.get_webview_window(MAIN)
            && !w.is_visible().unwrap_or(true)
        {
            tracing::info!("interfaz liberada (oculta en la bandeja)");
            crate::infra::webview::terminate(&w);
            let _ = w.destroy();
            if let Some(state) = app.try_state::<crate::state::AppState>() {
                state.release_ui_caches();
            }
            // glibc se queda la memoria liberada «por si acaso»: devolverla al
            // sistema una vez cerrada la interfaz.
            tokio::time::sleep(Duration::from_secs(2)).await;
            // SAFETY: malloc_trim no tiene precondiciones.
            unsafe {
                libc::malloc_trim(0);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_events_are_taken_once() {
        if let Ok(mut p) = PENDING.lock() {
            p.push(PendingEvent {
                event: "app://navigate".into(),
                payload: "disks".into(),
            });
        }
        let first = take_pending();
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].payload, "disks");
        assert!(take_pending().is_empty());
    }
}

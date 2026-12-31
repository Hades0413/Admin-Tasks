//! Ajustes del motor web (WebKitGTK) para una app de escritorio, no un navegador.
//!
//! - Modelo de caché «visor de documentos»: WebKit no guarda páginas ni recursos
//!   para navegar atrás/adelante (la app es una sola página local).
//! - Se apagan funciones que la interfaz no usa (WebGL, audio/vídeo, WebRTC,
//!   prefetch de DNS…): menos memoria y menos superficie de ataque.
//!
//! El almacenamiento local (localStorage) sigue activo: guarda las preferencias.

use tauri::WebviewWindow;

#[cfg(target_os = "linux")]
pub fn tune(window: &WebviewWindow) {
    use webkit2gtk::{CacheModel, SettingsExt, WebContextExt, WebViewExt};
    let result = window.with_webview(|platform| {
        let view = platform.inner();
        if let Some(ctx) = view.context() {
            ctx.set_cache_model(CacheModel::DocumentViewer);
        }
        if let Some(s) = WebViewExt::settings(&view) {
            s.set_enable_webgl(false);
            s.set_enable_webaudio(false);
            s.set_enable_media_stream(false);
            s.set_enable_mediasource(false);
            s.set_enable_encrypted_media(false);
            s.set_enable_page_cache(false);
            s.set_enable_offline_web_application_cache(false);
            s.set_enable_html5_database(false);
            s.set_enable_dns_prefetching(false);
            s.set_enable_hyperlink_auditing(false);
            s.set_enable_back_forward_navigation_gestures(false);
            s.set_media_playback_requires_user_gesture(true);
        }
    });
    if let Err(err) = result {
        tracing::warn!("no se pudieron ajustar los parámetros de WebKit: {err}");
    }
}

/// Termina el proceso web de la ventana. Se llama justo antes de destruirla:
/// en WebKitGTK `destroy()` puede dejar vivo el `WebKitWebProcess`.
#[cfg(target_os = "linux")]
pub fn terminate(window: &WebviewWindow) {
    use webkit2gtk::WebViewExt;
    if let Err(err) = window.with_webview(|platform| platform.inner().terminate_web_process()) {
        tracing::warn!("no se pudo terminar el proceso web: {err}");
    }
}

#[cfg(not(target_os = "linux"))]
pub fn tune(_window: &WebviewWindow) {}

#[cfg(not(target_os = "linux"))]
pub fn terminate(_window: &WebviewWindow) {}

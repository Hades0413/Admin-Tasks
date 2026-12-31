//! Admin Tasks — administrador de tareas para Ubuntu.
//!
//! Capas (dependencias solo hacia abajo):
//! - `commands`: frontera con el frontend (Tauri IPC).
//! - `app`: casos de uso (servicios de desarrollo, auditoría de seguridad).
//! - `infra`: adaptadores al SO (systemd por D-Bus, Docker API, /proc).
//! - `domain`: modelos puros y serializables.

mod app;
mod commands;
mod domain;
mod error;
pub mod helper;
mod infra;
mod state;
mod util;
mod window;

use std::collections::HashSet;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures_util::StreamExt;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, WindowEvent};
use tauri_plugin_notification::NotificationExt;

use crate::app::alerts::{Alert, AlertEngine};
use crate::domain::service::ServiceScope;
use crate::error::AppResult;
use crate::helper::TaskReport;
use crate::infra::history::MinuteAggregator;
use crate::infra::sysmon::PerformanceMonitor;
use crate::state::AppState;

pub const PERFORMANCE_EVENT: &str = "performance://sample";
/// Solo CPU y RAM (pie del menú) cuando no hay gráficas en tiempo real.
pub const PERFORMANCE_LITE_EVENT: &str = "performance://lite";
/// Progreso de tareas largas (limpieza, perfiles, mantenimiento, trivy).
/// Pide a la interfaz que muestre la vista previa de un modo (desde la bandeja).
/// La ventana pasó a estar visible (true) u oculta/minimizada (false).
pub const VISIBILITY_EVENT: &str = "app://visibility";
pub const MODE_PREVIEW_EVENT: &str = "modes://preview";
pub const PROGRESS_EVENT: &str = "tasks://progress";
pub const ALERT_EVENT: &str = "alerts://new";
/// Cambió el tema o el modo claro/oscuro del escritorio.
pub const APPEARANCE_EVENT: &str = "appearance://changed";
/// Pide a la interfaz que abra una pestaña (al pulsar una notificación).
pub const NAVIGATE_EVENT: &str = "app://navigate";
/// Muestreo con una pestaña de gráficas en tiempo real a la vista.
const LIVE_INTERVAL: Duration = Duration::from_secs(1);
/// Muestreo con la ventana visible en otra pestaña (solo el pie del menú).
const SAMPLE_INTERVAL: Duration = Duration::from_secs(2);
/// Muestreo en segundo plano (ventana minimizada u oculta): historial y alertas.
const BACKGROUND_INTERVAL: Duration = Duration::from_secs(15);
const SLOW_CHECKS_INTERVAL: Duration = Duration::from_secs(30);

const TRAY_ID: &str = "main";
/// Silencio que cierra una ráfaga de cambios de apariencia.
const APPEARANCE_SETTLE: Duration = Duration::from_millis(300);

/// Auditoría sin interfaz gráfica: imprime el informe en JSON por stdout.
/// Útil para cron o CI: `admin-tasks --audit | jq '.score'`.
pub fn run_cli_audit() -> i32 {
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(err) => {
            eprintln!("no se pudo crear el runtime: {err}");
            return 2;
        }
    };
    runtime.block_on(async {
        let result = async {
            let state = AppState::init().await?;
            state
                .scanner
                .run(&state.systemd, &state.docker, state.settings())
                .await
        }
        .await;
        match result.and_then(|r| {
            serde_json::to_string_pretty(&r).map_err(|e| error::AppError::Internal(e.to_string()))
        }) {
            Ok(json) => {
                println!("{json}");
                0
            }
            Err(err) => {
                eprintln!("{err}");
                1
            }
        }
    })
}

/// Archivo de proveedor EGL de NVIDIA si **todas** las gráficas del equipo son
/// NVIDIA y su controlador está cargado; si no, `None` (no se cambia nada).
pub fn nvidia_only_egl_vendor() -> Option<std::path::PathBuf> {
    const NVIDIA: &str = "0x10de";
    if !std::path::Path::new("/sys/module/nvidia_drm").exists() {
        return None;
    }
    let vendors: Vec<String> = std::fs::read_dir("/sys/class/drm")
        .ok()?
        .flatten()
        .filter(|e| {
            let n = e.file_name();
            let n = n.to_string_lossy();
            n.starts_with("card") && !n.contains('-')
        })
        .filter_map(|e| std::fs::read_to_string(e.path().join("device/vendor")).ok())
        .map(|v| v.trim().to_owned())
        .collect();
    if vendors.is_empty() || vendors.iter().any(|v| v != NVIDIA) {
        return None;
    }
    std::fs::read_dir("/usr/share/glvnd/egl_vendor.d")
        .ok()?
        .flatten()
        .map(|e| e.path())
        .find(|p| {
            p.file_name()
                .is_some_and(|n| n.to_string_lossy().contains("nvidia"))
        })
}

/// Copia de seguridad sin interfaz (la lanza el temporizador de systemd).
pub fn run_cli_backup() -> i32 {
    let settings = app::settings::Settings::load();
    app::backup::run_cli(&settings.backup)
}

/// Runtime asíncrono con 2 hilos de trabajo (por defecto, uno por núcleo):
/// las tareas de la app esperan a procesos y E/S, no calculan.
fn install_runtime() {
    // glibc crea un «arena» de memoria por hilo y casi nunca lo devuelve: con dos
    // basta para una app que pasa casi todo el tiempo en la bandeja.
    // SAFETY: mallopt solo ajusta parámetros del asignador; se llama antes de crear hilos.
    unsafe {
        libc::mallopt(libc::M_ARENA_MAX, 2);
    }
    match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("tokio-rt-worker")
        .enable_all()
        .build()
    {
        Ok(rt) => {
            // Vive toda la ejecución de la app.
            let rt: &'static tokio::runtime::Runtime = Box::leak(Box::new(rt));
            tauri::async_runtime::set(rt.handle().clone());
        }
        Err(err) => tracing::warn!("runtime por defecto: {err}"),
    }
}

pub fn run() {
    install_runtime();
    let start_minimized = std::env::args().any(|a| a == "--minimized");
    // Pruebas de extremo a extremo (tauri-driver): permiten una segunda instancia
    // aunque la app ya esté abierta. No cambia nada más del comportamiento.
    let e2e = std::env::var_os("ADMIN_TASKS_E2E").is_some();
    let mut builder = tauri::Builder::default();
    if !e2e {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show_main_window(app)
        }));
    }
    builder
        .plugin(tauri_plugin_notification::init())
        .setup(move |app| {
            let state = tauri::async_runtime::block_on(AppState::init())?;
            let alerts = Arc::new(Mutex::new(AlertEngine::default()));
            spawn_sampler(app.handle().clone(), Arc::clone(&alerts));
            spawn_slow_checks(app.handle().clone(), alerts);
            app.manage(state);
            spawn_appearance_watcher(app.handle().clone());
            build_tray(app.handle())?;
            // Iniciada con el sistema (--minimized): la interfaz no se crea
            // hasta que se abre desde la bandeja.
            if !start_minimized {
                window::show(app.handle());
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                let to_tray = window
                    .app_handle()
                    .try_state::<AppState>()
                    .is_some_and(|s| s.settings().close_to_tray);
                if to_tray {
                    api.prevent_close();
                    if let Some(w) = window.app_handle().get_webview_window(window.label()) {
                        window::hide_to_tray(&w);
                    }
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::performance::get_system_info,
            commands::performance::get_performance_history,
            commands::performance::list_disks,
            commands::processes::list_processes,
            commands::processes::kill_process,
            commands::services::list_dev_services,
            commands::services::dev_service_action,
            commands::services::list_system_services,
            commands::services::system_service_action,
            commands::containers::list_containers,
            commands::containers::container_action,
            commands::security::run_security_scan,
            commands::security::list_listening_ports,
            commands::security::firewall_status,
            commands::security::get_config_paths,
            commands::security::list_connections,
            commands::security::apply_security_fix,
            commands::security::trivy_engine,
            commands::security::scan_container_images,
            commands::maintenance::scan_cleanup,
            commands::maintenance::run_cleanup,
            commands::maintenance::run_diagnostics,
            commands::maintenance::run_maintenance_action,
            commands::maintenance::smart_report,
            commands::logs::service_logs,
            commands::logs::container_logs,
            commands::system::get_settings,
            commands::system::save_settings,
            commands::system::get_app_autostart,
            commands::system::set_app_autostart,
            commands::system::read_config_file,
            commands::system::write_config_file,
            commands::system::get_history,
            commands::system::list_startup_apps,
            commands::system::set_startup_app,
            commands::system::reset_startup_app,
            commands::system::list_profiles,
            commands::system::apply_profile,
            commands::system_tools::list_block_devices,
            commands::system_tools::disk_mount,
            commands::system_tools::disk_automount,
            commands::system_tools::disk_rename,
            commands::system_tools::list_installables,
            commands::system_tools::package_sha256,
            commands::system_tools::install_deb,
            commands::system_tools::install_appimage,
            commands::system_tools::list_appimages,
            commands::system_tools::remove_appimage,
            commands::ai::ai_status,
            commands::ai::ai_set_key,
            commands::ai::ai_delete_key,
            commands::ai::ai_list_models,
            commands::ai::ai_ask,
            commands::ai::ai_execute,
            commands::insights::get_health_summary,
            commands::insights::get_desktop_appearance,
            commands::history::list_actions,
            commands::history::clear_actions,
            commands::history::undo_action,
            commands::history::timeshift_status,
            commands::history::timeshift_list,
            commands::history::timeshift_create,
            commands::history::timeshift_delete,
            commands::history::system_update,
            commands::history::system_full_upgrade,
            commands::history::list_recommended_tools,
            commands::history::install_recommended_tool,
            commands::history::open_timeshift,
            commands::performance::set_live_metrics,
            commands::system::take_pending_events,
            commands::backup::job_status,
            commands::backup::job_cancel,
            commands::backup::backup_status,
            commands::backup::backup_configure,
            commands::backup::backup_init,
            commands::backup::backup_start,
            commands::backup::backup_snapshots,
            commands::backup::backup_restore,
            commands::backup::backup_check,
            commands::backup::backup_reveal_password,
            commands::backup::backup_set_password,
            commands::backup::rescue_plan,
            commands::backup::rescue_start,
            commands::backup::config_default_path,
            commands::backup::export_config,
            commands::backup::import_config,
            commands::insights::get_identity,
            commands::insights::check_updates,
            commands::insights::run_update,
            commands::insights::update_debs,
            commands::insights::analyze_space,
            commands::modes::list_mode_apps,
            commands::modes::set_always_on,
            commands::modes::current_mode,
            commands::modes::preview_mode,
            commands::modes::apply_mode,
            commands::modes::force_close_apps,
            commands::modes::restore_mode,
            commands::toolkit::list_toolchains,
            commands::toolkit::toolchain_action,
            commands::toolkit::list_version_managers,
            commands::toolkit::list_projects,
            commands::toolkit::clean_project_artifacts,
            commands::toolkit::install_project_versions,
            commands::toolkit::shell_integration_status,
            commands::toolkit::set_shell_integration,
            commands::toolkit::list_accounts,
            commands::toolkit::account_action,
            commands::toolkit::sudo_audit,
            commands::toolkit::open_users_settings,
            commands::toolkit::list_security_levels,
            commands::toolkit::apply_security_level,
            commands::toolkit::migration_suggested_destination,
            commands::toolkit::check_migration_destination,
            commands::toolkit::export_environment,
            commands::toolkit::list_applications,
            commands::toolkit::uninstall_plan,
            commands::toolkit::uninstall_application,
        ])
        .build(tauri::generate_context!())
        .expect("error al iniciar Admin Tasks")
        .run(|_app, event| {
            // Liberar la interfaz (destruir la ventana) no debe cerrar la app:
            // sigue vigilando desde la bandeja. Salir es «Salir» (código explícito).
            if let tauri::RunEvent::ExitRequested { api, code, .. } = event
                && code.is_none()
            {
                api.prevent_exit();
            }
        });
}

fn show_main_window(app: &AppHandle) {
    window::show(app);
}

/// Icono de bandeja con acceso rápido a los perfiles de entorno.
fn build_tray(app: &AppHandle) -> tauri::Result<()> {
    let show = MenuItem::with_id(app, "show", "Mostrar Admin Tasks", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Salir", true, None::<&str>)?;
    let profiles = app::profiles::load().unwrap_or_default();
    let profile_items: Vec<MenuItem<tauri::Wry>> = profiles
        .iter()
        .filter_map(|p| {
            MenuItem::with_id(
                app,
                format!("profile:{}", p.id),
                &p.name,
                true,
                None::<&str>,
            )
            .ok()
        })
        .collect();
    let refs: Vec<&dyn tauri::menu::IsMenuItem<tauri::Wry>> = profile_items
        .iter()
        .map(|i| i as &dyn tauri::menu::IsMenuItem<tauri::Wry>)
        .collect();
    let restore = MenuItem::with_id(app, "restore-mode", "Salir del modo", true, None::<&str>)?;
    let submenu = Submenu::with_items(app, "Modos", !refs.is_empty(), &refs)?;
    let menu = Menu::with_items(
        app,
        &[
            &show,
            &PredefinedMenuItem::separator(app)?,
            &submenu,
            &restore,
            &PredefinedMenuItem::separator(app)?,
            &quit,
        ],
    )?;

    let mut builder = TrayIconBuilder::with_id(TRAY_ID)
        .tooltip("Admin Tasks")
        .menu(&menu)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "show" => show_main_window(app),
            "quit" => app.exit(0),
            "restore-mode" => {
                let app = app.clone();
                tauri::async_runtime::spawn(async move { restore_mode_from_tray(app).await });
            }
            id => {
                if let Some(profile) = id.strip_prefix("profile:") {
                    let app = app.clone();
                    let profile = profile.to_owned();
                    tauri::async_runtime::spawn(async move {
                        apply_profile_from_tray(app, profile).await
                    });
                }
            }
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main_window(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    builder.build(app)?;
    Ok(())
}

/// Un modo que cierra apps no se aplica a ciegas: se abre la ventana con la
/// vista previa para confirmarlo. El resto se aplica directamente.
async fn apply_profile_from_tray(app: AppHandle, id: String) {
    let closes_apps = app::profiles::load()
        .unwrap_or_default()
        .iter()
        .any(|p| p.id == id && p.closes_apps());
    if closes_apps {
        let created = window::show(&app);
        window::send(&app, created, MODE_PREVIEW_EVENT, &id);
        return;
    }
    let state = app.state::<AppState>();
    let Ok(_guard) = state.try_maintenance() else {
        return;
    };
    let always = state.settings().always_on_apps;
    let result = app::modes::apply(&id, &state.dev_services, &state.docker, &always, |r| {
        let _ = app.emit(PROGRESS_EVENT, r);
    })
    .await;
    notify_reports(&app, "Modo aplicado", "No se pudo aplicar el modo", result);
}

async fn restore_mode_from_tray(app: AppHandle) {
    let state = app.state::<AppState>();
    let Ok(_guard) = state.try_maintenance() else {
        return;
    };
    let result = app::modes::restore(&state.dev_services, |r| {
        let _ = app.emit(PROGRESS_EVENT, r);
    })
    .await;
    notify_reports(
        &app,
        "Modo desactivado",
        "No se pudo salir del modo",
        result,
    );
}

fn notify_reports(
    app: &AppHandle,
    ok_title: &str,
    err_title: &str,
    result: AppResult<Vec<TaskReport>>,
) {
    let (title, body) = match result {
        Ok(reports) => {
            let failed = reports.iter().filter(|r| !r.ok).count();
            (
                ok_title.to_owned(),
                if failed == 0 {
                    format!("{} acciones completadas", reports.len())
                } else {
                    format!("{failed} acciones fallaron")
                },
            )
        }
        Err(e) => (err_title.to_owned(), e.to_string()),
    };
    let _ = app.notification().builder().title(title).body(body).show();
}

/// Pestaña donde se resuelve cada tipo de aviso.
fn alert_view(key: &str) -> &'static str {
    match key.split(['-', ':']).next().unwrap_or("") {
        "cpu" | "mem" | "gpu" => "performance",
        "disk" => "space",
        "failed" => "services",
        "port" => "network",
        "io" => "disks",
        "backup" => "backups",
        "updates" => "updates",
        _ => "home",
    }
}

/// Notificación de escritorio con botón «Ver en Admin Tasks» que abre la
/// pestaña donde se resuelve el aviso.
fn notify(app: &AppHandle, alert: &Alert) {
    let view = alert_view(&alert.key);
    let (title, body) = (alert.title.clone(), alert.body.clone());
    let handle = app.clone();
    let spawned = std::thread::Builder::new()
        .name("notification".into())
        .spawn(move || {
            let shown = notify_rust::Notification::new()
                .appname("Admin Tasks")
                .summary(&title)
                .body(&body)
                .icon("admin-tasks")
                .action("default", "Abrir")
                .action("open", "Ver en Admin Tasks")
                .show();
            match shown {
                Ok(n) => n.wait_for_action(|action| {
                    if action == "default" || action == "open" {
                        let created = window::show(&handle);
                        window::send(&handle, created, NAVIGATE_EVENT, view);
                    }
                }),
                Err(_) => {
                    let _ = handle
                        .notification()
                        .builder()
                        .title(&title)
                        .body(&body)
                        .show();
                }
            }
        });
    if spawned.is_err() {
        let _ = app
            .notification()
            .builder()
            .title(&alert.title)
            .body(&alert.body)
            .show();
    }
    let _ = app.emit(ALERT_EVENT, alert);
}

/// ¿La ventana principal está a la vista? (oculta en la bandeja o minimizada = no)
fn main_window_visible(app: &AppHandle) -> bool {
    // Sin ventana (interfaz liberada) cuenta como oculta.
    app.get_webview_window(window::MAIN)
        .is_some_and(|w| w.is_visible().unwrap_or(true) && !w.is_minimized().unwrap_or(false))
}

/// Avisa a la interfaz de los cambios de apariencia que publica el portal. Sin
/// portal, `appearance_watched` queda en `false` y la interfaz sondea.
fn spawn_appearance_watcher(handle: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let state = handle.state::<AppState>();
        let Some(session) = state.systemd.session() else {
            return;
        };
        let changes = match infra::portal::setting_changes(session).await {
            Ok(changes) => changes,
            Err(err) => {
                tracing::info!("sin portal de ajustes, el tema se consulta por sondeo: {err}");
                return;
            }
        };
        let mut changes = changes.filter(|(namespace, key)| {
            std::future::ready(app::appearance::affects_appearance(namespace, key))
        });
        state.appearance_watched.store(true, Ordering::Relaxed);
        while changes.next().await.is_some() {
            util::settle(&mut changes, APPEARANCE_SETTLE).await;
            let _ = handle.emit(APPEARANCE_EVENT, ());
        }
        state.appearance_watched.store(false, Ordering::Relaxed);
    });
}

/// Hilo dedicado que muestrea el rendimiento cada segundo: alimenta las
/// gráficas (evento push), el historial SQLite y las alertas.
fn spawn_sampler(handle: AppHandle, alerts: Arc<Mutex<AlertEngine>>) {
    std::thread::Builder::new()
        .name("perf-sampler".into())
        .spawn(move || {
            let mut monitor = PerformanceMonitor::new();
            let mut aggregator = MinuteAggregator::default();
            let mut last_disk_check = Instant::now();
            let mut last_prune: Option<Instant> = None;
            let mut last_tooltip = Instant::now() - Duration::from_secs(60);
            let mut was_visible: Option<bool> = None;
            loop {
                // Con la ventana oculta no hay nadie mirando las gráficas: se
                // muestrea cada 15 s y no se envía nada a la interfaz (ahorra CPU).
                let visible = main_window_visible(&handle);
                if was_visible != Some(visible) {
                    // WebKit no marca la página como oculta al minimizar: se avisa
                    // a la interfaz para que pause sus consultas periódicas.
                    let _ = handle.emit(VISIBILITY_EVENT, visible);
                    was_visible = Some(visible);
                }
                let live = visible && commands::performance::LIVE_METRICS.load(Ordering::Relaxed);
                std::thread::sleep(if !visible {
                    BACKGROUND_INTERVAL
                } else if live {
                    LIVE_INTERVAL
                } else {
                    SAMPLE_INTERVAL
                });
                let sample = monitor.sample(live);
                let Some(state) = handle.try_state::<AppState>() else {
                    continue;
                };
                state.performance.push(sample.clone());
                if live {
                    let _ = handle.emit(PERFORMANCE_EVENT, &sample);
                } else if visible {
                    // Sin gráficas a la vista basta lo que muestra el pie del
                    // menú: menos datos que serializar y que procesar en WebKit.
                    let _ = handle.emit(
                        PERFORMANCE_LITE_EVENT,
                        serde_json::json!({
                            "timestampMs": sample.timestamp_ms,
                            "cpuTotal": sample.cpu_total,
                            "memUsed": sample.mem_used,
                            "memTotal": sample.mem_total,
                        }),
                    );
                }

                let settings = state.settings();
                if let Some(store) = &state.history {
                    if let Some(point) = aggregator.push(&sample)
                        && let Err(err) = store.insert(&point)
                    {
                        tracing::warn!("{err}");
                    }
                    if last_prune.is_none_or(|t| t.elapsed() >= Duration::from_secs(3600)) {
                        last_prune = Some(Instant::now());
                        let cutoff = (sample.timestamp_ms / 1000) as i64
                            - i64::from(settings.history_days) * 86_400;
                        let _ = store.prune(cutoff);
                    }
                }

                let now = Instant::now();
                let mut fired = alerts
                    .lock()
                    .map(|mut e| e.on_sample(&sample, &settings.alerts, now))
                    .unwrap_or_default();
                if last_disk_check.elapsed() >= Duration::from_secs(60) {
                    last_disk_check = now;
                    let volumes: Vec<(String, f32)> = infra::sysmon::disks()
                        .into_iter()
                        .filter(|d| !d.removable && d.total > 0)
                        .map(|d| (d.mount_point, d.available as f32 / d.total as f32 * 100.0))
                        .collect();
                    fired.extend(
                        alerts
                            .lock()
                            .map(|mut e| e.on_disks(&volumes, &settings.alerts, now))
                            .unwrap_or_default(),
                    );
                }
                for alert in &fired {
                    notify(&handle, alert);
                }
                if last_tooltip.elapsed() >= Duration::from_secs(5)
                    && let Some(tray) = handle.tray_by_id(TRAY_ID)
                {
                    last_tooltip = Instant::now();
                    let mem = if sample.mem_total > 0 {
                        sample.mem_used as f64 / sample.mem_total as f64 * 100.0
                    } else {
                        0.0
                    };
                    let _ = tray.set_tooltip(Some(format!(
                        "Admin Tasks · CPU {:.0} % · RAM {mem:.0} %",
                        sample.cpu_total
                    )));
                }
            }
        })
        .expect("no se pudo crear el hilo de muestreo");
}

/// Comprobaciones lentas cada 30 s: servicios caídos y puertos nuevos expuestos.
fn spawn_slow_checks(handle: AppHandle, alerts: Arc<Mutex<AlertEngine>>) {
    tauri::async_runtime::spawn(async move {
        let started = Instant::now();
        let mut skipped = false;
        let mut last_disk_io: Option<Instant> = None;
        let mut last_backup_check: Option<Instant> = None;
        let mut last_updates_check: Option<Instant> = None;
        loop {
            tokio::time::sleep(SLOW_CHECKS_INTERVAL).await;
            // Minimizada: cada 60 s en vez de cada 30 s.
            if !main_window_visible(&handle) && !skipped {
                skipped = true;
                continue;
            }
            skipped = false;
            let Some(state) = handle.try_state::<AppState>() else {
                continue;
            };
            let settings = state.settings();
            if !settings.alerts.enabled {
                continue;
            }
            let now = Instant::now();
            let mut fired = Vec::new();
            if let Ok(names) = state.systemd.failed_services(ServiceScope::System).await {
                let failed: HashSet<String> = names.into_iter().collect();
                fired.extend(
                    alerts
                        .lock()
                        .map(|mut e| e.on_failed_services(failed, &settings.alerts, now))
                        .unwrap_or_default(),
                );
            }
            // Solo hace falta el número de puerto: sin buscar el proceso dueño
            // (recorrer los archivos abiertos de todos los procesos es lo caro).
            let exposed: HashSet<u16> =
                tokio::task::spawn_blocking(infra::procfs::read_listening_sockets)
                    .await
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|s| !s.loopback && s.protocol.starts_with("tcp"))
                    .map(|s| s.port)
                    .collect();
            fired.extend(
                alerts
                    .lock()
                    .map(|mut e| e.on_exposed_ports(exposed, &settings.alerts, now))
                    .unwrap_or_default(),
            );
            // Errores de disco: cada 5 min (lee el registro del kernel ya filtrado).
            if last_disk_io.is_none_or(|t| t.elapsed() >= Duration::from_secs(300)) {
                last_disk_io = Some(Instant::now());
                let (counts, health) = tokio::task::spawn_blocking(|| {
                    (app::disks::io_errors(), app::disks::health_events())
                })
                .await
                .unwrap_or_default();
                fired.extend(
                    alerts
                        .lock()
                        .map(|mut e| {
                            let mut v = e.on_disk_io(&counts, &settings.alerts, now);
                            v.extend(e.on_disk_health(&health, &settings.alerts, now));
                            v
                        })
                        .unwrap_or_default(),
                );
            }
            // Copias: cada 30 min, solo si están configuradas.
            if !settings.backup.repo.trim().is_empty()
                && last_backup_check.is_none_or(|t| t.elapsed() >= Duration::from_secs(1800))
            {
                last_backup_check = Some(Instant::now());
                let last = app::backup::last_run();
                let now_ms = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis() as u64)
                    .unwrap_or_default();
                fired.extend(
                    alerts.lock().ok().and_then(|mut e| {
                        e.on_backup(last.as_ref(), now_ms, &settings.alerts, now)
                    }),
                );
            }
            // Actualizaciones: cada 6 h (la primera, 10 min después de arrancar).
            if settings.alerts.check_updates
                && last_updates_check.map_or(started.elapsed() >= Duration::from_secs(600), |t| {
                    t.elapsed() >= Duration::from_secs(6 * 3600)
                })
            {
                last_updates_check = Some(Instant::now());
                let sources = app::updates::check_background().await;
                let total: usize = sources.iter().map(|s| s.items.len()).sum();
                let security = sources
                    .iter()
                    .flat_map(|s| &s.items)
                    .filter(|i| i.security)
                    .count();
                fired.extend(
                    alerts
                        .lock()
                        .ok()
                        .and_then(|mut e| e.on_updates(security, total, &settings.alerts, now)),
                );
            }
            for alert in &fired {
                notify(&handle, alert);
            }
        }
    });
}

//! Modos (juego, desarrollo…): un perfil ampliado que además de servicios y
//! contenedores cierra apps por categoría, ajusta energía, «No molestar» y la
//! indexación, y recuerda el estado anterior para poder deshacerlo.
//!
//! Flujo: `preview` (qué va a pasar, para confirmarlo) → `apply` → `restore`.
//! Las apps marcadas como «siempre activas» nunca se cierran.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::app::apps_catalog::{self, AppStatus};
use crate::app::dev_services::DevServices;
use crate::app::profiles::{self, Profile};
use crate::app::settings::Settings;
use crate::app::toolchains::run_program;
use crate::domain::service::ServiceAction;
use crate::error::{AppError, AppResult};
use crate::helper::TaskReport;
use crate::infra::docker::DockerClient;

/// Tiempo que se espera a que las apps se cierren de forma ordenada.
const CLOSE_WAIT: Duration = Duration::from_secs(10);
/// Unidades de indexación de GNOME según la versión (Tracker 3 / LocalSearch).
const INDEXERS: &[&str] = &["localsearch-3.service", "tracker-miner-fs-3.service"];

/// Lo que hizo el último modo, para poder deshacerlo.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModeState {
    pub profile_id: String,
    pub profile_name: String,
    pub applied_at: u64,
    /// Lanzadores de las apps que se cerraron (para reabrirlas).
    pub closed_apps: Vec<String>,
    pub power_before: Option<String>,
    pub dnd_before: Option<bool>,
    pub indexer_paused: Option<String>,
    pub stopped_services: Vec<String>,
    pub started_services: Vec<String>,
}

/// Vista previa de un modo antes de aplicarlo.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModePreview {
    pub profile: Profile,
    /// Apps abiertas que se cerrarán.
    pub close_apps: Vec<AppStatus>,
    /// Apps abiertas de esas categorías que se mantienen por ser «siempre activas».
    pub kept_apps: Vec<AppStatus>,
    pub stop_services: Vec<String>,
    pub start_services: Vec<String>,
    pub power_profile: Option<String>,
    pub do_not_disturb: Option<bool>,
    pub pause_indexing: bool,
}

fn state_file() -> Option<PathBuf> {
    Settings::config_dir().map(|d| d.join("mode-state.json"))
}

pub fn current() -> Option<ModeState> {
    let raw = fs::read_to_string(state_file()?).ok()?;
    serde_json::from_str(&raw).ok()
}

fn save_state(state: &ModeState) -> AppResult<()> {
    let path =
        state_file().ok_or_else(|| AppError::Config("sin carpeta de configuración".into()))?;
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    fs::write(
        &tmp,
        serde_json::to_vec_pretty(state).map_err(|e| AppError::Internal(e.to_string()))?,
    )?;
    fs::rename(tmp, path)?;
    Ok(())
}

fn clear_state() {
    if let Some(p) = state_file() {
        let _ = fs::remove_file(p);
    }
}

fn find_profile(id: &str) -> AppResult<Profile> {
    profiles::load()?
        .into_iter()
        .find(|p| p.id == id)
        .ok_or_else(|| AppError::NotFound(format!("modo {id}")))
}

/// Apps que el modo cerraría (abiertas, de sus categorías o ids) y las que se salvan.
fn app_targets(profile: &Profile, apps: Vec<AppStatus>) -> (Vec<AppStatus>, Vec<AppStatus>) {
    apps.into_iter()
        .filter(|a| {
            a.running
                && (profile.stop_app_categories.contains(&a.category)
                    || profile.stop_apps.contains(&a.id))
        })
        .partition(|a| !a.always_on)
}

fn running(state: &str) -> bool {
    matches!(state, "active" | "activating" | "reloading")
}

pub async fn preview(id: &str, dev: &DevServices, always_on: &[String]) -> AppResult<ModePreview> {
    let profile = find_profile(id)?;
    let (close_apps, kept_apps) = app_targets(&profile, apps_catalog::status(always_on)?);
    let services = dev.list().await?;
    let names = |ids: &[String], want_running: bool| -> Vec<String> {
        ids.iter()
            .filter_map(|sid| services.iter().find(|s| &s.id == sid && s.installed))
            .filter(|s| running(&s.active_state) == want_running)
            .map(|s| s.name.clone())
            .collect()
    };
    Ok(ModePreview {
        stop_services: names(&profile.stop_services, true),
        start_services: names(&profile.start_services, false),
        power_profile: profile.power_profile.clone(),
        do_not_disturb: profile.do_not_disturb,
        pause_indexing: profile.pause_indexing,
        close_apps,
        kept_apps,
        profile,
    })
}

fn report(task: impl Into<String>, ok: bool, message: impl Into<String>) -> TaskReport {
    TaskReport {
        task: task.into(),
        ok,
        message: message.into(),
        freed_bytes: 0,
        kept_back: 0,
        output: String::new(),
    }
}

async fn cmd(program: &str, args: &[&str]) -> Option<String> {
    let out = run_program(Path::new(program), args, Duration::from_secs(10))
        .await
        .ok()?;
    out.success.then(|| out.output.trim().to_owned())
}

async fn power_get() -> Option<String> {
    cmd("/usr/bin/powerprofilesctl", &["get"]).await
}

async fn power_set(profile: &str) -> bool {
    profiles::POWER_PROFILES.contains(&profile)
        && cmd("/usr/bin/powerprofilesctl", &["set", profile])
            .await
            .is_some()
}

const NOTIFY_SCHEMA: &str = "org.gnome.desktop.notifications";

async fn dnd_get() -> Option<bool> {
    // «No molestar» = no mostrar avisos emergentes.
    cmd(
        "/usr/bin/gsettings",
        &["get", NOTIFY_SCHEMA, "show-banners"],
    )
    .await
    .map(|v| v == "false")
}

async fn dnd_set(on: bool) -> bool {
    let banners = if on { "false" } else { "true" };
    cmd(
        "/usr/bin/gsettings",
        &["set", NOTIFY_SCHEMA, "show-banners", banners],
    )
    .await
    .is_some()
}

async fn user_unit(action: &str, unit: &str) -> bool {
    cmd("/usr/bin/systemctl", &["--user", action, unit])
        .await
        .is_some()
}

async fn active_indexer() -> Option<&'static str> {
    for unit in INDEXERS {
        if cmd("/usr/bin/systemctl", &["--user", "is-active", unit])
            .await
            .as_deref()
            == Some("active")
        {
            return Some(unit);
        }
    }
    None
}

fn push<F: FnMut(&TaskReport)>(on_report: &mut F, reports: &mut Vec<TaskReport>, r: TaskReport) {
    on_report(&r);
    reports.push(r);
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default()
}

/// Aplica un modo. Las apps que no se cierran solas se informan con
/// `task = "app:<id>"` y `ok = false` para que el usuario decida si forzarlas.
pub async fn apply<F>(
    id: &str,
    dev: &DevServices,
    docker: &DockerClient,
    always_on: &[String],
    mut on_report: F,
) -> AppResult<Vec<TaskReport>>
where
    F: FnMut(&TaskReport) + Send,
{
    let profile = find_profile(id)?;
    let mut reports = Vec::new();
    // Si ya había un modo activo se conserva su estado previo «original»
    // (p. ej. juego → desarrollo → salir devuelve el estado de antes del juego).
    let previous = current();
    let mut state = ModeState {
        profile_id: profile.id.clone(),
        profile_name: profile.name.clone(),
        applied_at: now(),
        ..Default::default()
    };
    if let Some(prev) = &previous {
        state.power_before = prev.power_before.clone();
        state.dnd_before = prev.dnd_before;
        state.indexer_paused = prev.indexer_paused.clone();
        state.closed_apps = prev.closed_apps.clone();
        state.stopped_services = prev.stopped_services.clone();
        state.started_services = prev.started_services.clone();
    }

    // 1. Apps
    let (close_apps, _) = app_targets(&profile, apps_catalog::status(always_on)?);
    if !close_apps.is_empty() {
        let ids: Vec<String> = close_apps.iter().map(|a| a.id.clone()).collect();
        let still = apps_catalog::close(&ids, CLOSE_WAIT).await?;
        for a in &close_apps {
            if still.contains(&a.id) {
                push(
                    &mut on_report,
                    &mut reports,
                    report(
                        format!("app:{}", a.id),
                        false,
                        format!("{} sigue abierta (puede tener cambios sin guardar)", a.name),
                    ),
                );
            } else {
                if let Some(d) = &a.desktop_id
                    && !state.closed_apps.contains(d)
                {
                    state.closed_apps.push(d.clone());
                }
                push(
                    &mut on_report,
                    &mut reports,
                    report(format!("app:{}", a.id), true, format!("{} cerrada", a.name)),
                );
            }
        }
    }

    // 2. Servicios y contenedores (lógica de perfiles existente)
    let service_reports = profiles::apply(id, dev, docker, &mut on_report).await?;
    for r in &service_reports {
        if let Some(sid) = r.task.strip_prefix("service:").filter(|_| r.ok) {
            let sid = sid.to_owned();
            if profile.stop_services.contains(&sid) {
                // Si este modo para lo que otro había arrancado, ya no hay que restaurarlo
                state.started_services.retain(|s| s != &sid);
                if !state.stopped_services.contains(&sid) {
                    state.stopped_services.push(sid);
                }
            } else if profile.start_services.contains(&sid) {
                state.stopped_services.retain(|s| s != &sid);
                if !state.started_services.contains(&sid) {
                    state.started_services.push(sid);
                }
            }
        }
    }
    reports.extend(service_reports);

    // 3. Energía
    if let Some(target) = &profile.power_profile {
        let before = power_get().await;
        if before.as_deref() != Some(target.as_str()) {
            let ok = power_set(target).await;
            if ok && state.power_before.is_none() {
                state.power_before = before;
            }
            push(
                &mut on_report,
                &mut reports,
                report(
                    "power",
                    ok,
                    if ok {
                        format!("Energía: {target}")
                    } else {
                        "No se pudo cambiar el perfil de energía".into()
                    },
                ),
            );
        }
    }

    // 4. No molestar
    if let Some(on) = profile.do_not_disturb {
        let before = dnd_get().await;
        if before != Some(on) {
            let ok = dnd_set(on).await;
            if ok && state.dnd_before.is_none() {
                state.dnd_before = before;
            }
            push(
                &mut on_report,
                &mut reports,
                report(
                    "dnd",
                    ok,
                    if on {
                        "No molestar activado"
                    } else {
                        "No molestar desactivado"
                    },
                ),
            );
        }
    }

    // 5. Indexación
    if profile.pause_indexing
        && let Some(unit) = active_indexer().await
    {
        let ok = user_unit("stop", unit).await;
        if ok && state.indexer_paused.is_none() {
            state.indexer_paused = Some(unit.to_owned());
        }
        push(
            &mut on_report,
            &mut reports,
            report("indexing", ok, "Indexación de archivos en pausa"),
        );
    }

    save_state(&state)?;
    Ok(reports)
}

/// Fuerza el cierre de apps que no respondieron (solo a petición del usuario).
pub fn force_close(ids: &[String]) -> AppResult<Vec<TaskReport>> {
    if let Some(bad) = ids.iter().find(|i| !apps_catalog::valid_id(i)) {
        return Err(AppError::InvalidInput(format!(
            "id de app no válido: {bad}"
        )));
    }
    apps_catalog::force_close(ids)?;
    Ok(ids
        .iter()
        .map(|i| report(format!("app:{i}"), true, format!("{i}: cierre forzado")))
        .collect())
}

/// Deshace el último modo: reabre apps y restaura energía, avisos, indexación y servicios.
pub async fn restore<F>(dev: &DevServices, mut on_report: F) -> AppResult<Vec<TaskReport>>
where
    F: FnMut(&TaskReport) + Send,
{
    let Some(state) = current() else {
        return Ok(Vec::new());
    };
    let mut reports = Vec::new();

    for (ids, action, verb) in [
        (&state.stopped_services, ServiceAction::Start, "iniciado"),
        (&state.started_services, ServiceAction::Stop, "detenido"),
    ] {
        for sid in ids {
            let r = dev.perform(sid, action).await.map(|_| ());
            let auth_rejected = matches!(r, Err(AppError::AuthRejected));
            push(
                &mut on_report,
                &mut reports,
                match r {
                    Ok(()) => report(format!("service:{sid}"), true, format!("{sid} {verb}")),
                    Err(e) => report(format!("service:{sid}"), false, e.to_string()),
                },
            );
            if auth_rejected {
                // El usuario canceló la contraseña: se conserva el estado para reintentar.
                return Ok(reports);
            }
        }
    }
    if let Some(p) = &state.power_before {
        let ok = power_set(p).await;
        push(
            &mut on_report,
            &mut reports,
            report("power", ok, format!("Energía: {p}")),
        );
    }
    if let Some(on) = state.dnd_before {
        let ok = dnd_set(on).await;
        push(
            &mut on_report,
            &mut reports,
            report(
                "dnd",
                ok,
                if on {
                    "No molestar activado"
                } else {
                    "No molestar desactivado"
                },
            ),
        );
    }
    if let Some(unit) = state
        .indexer_paused
        .as_deref()
        .filter(|u| INDEXERS.contains(u))
    {
        let ok = user_unit("start", unit).await;
        push(
            &mut on_report,
            &mut reports,
            report("indexing", ok, "Indexación de archivos reanudada"),
        );
    }
    let open: Vec<String> = apps_catalog::status(&[])?
        .into_iter()
        .filter(|a| a.running)
        .filter_map(|a| a.desktop_id)
        .collect();
    for d in state.closed_apps.iter().filter(|d| !open.contains(d)) {
        let r = apps_catalog::launch(d).await;
        push(
            &mut on_report,
            &mut reports,
            match r {
                Ok(()) => report(format!("launch:{d}"), true, format!("{d} reabierta")),
                Err(e) => report(format!("launch:{d}"), false, e.to_string()),
            },
        );
    }
    clear_state();
    Ok(reports)
}

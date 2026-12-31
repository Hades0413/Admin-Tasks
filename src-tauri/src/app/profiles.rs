//! Perfiles de entorno: conjuntos de servicios y proyectos compose que se
//! activan o detienen con un clic.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::app::apps_catalog::{self, AppCategory};
use crate::app::dev_services::DevServices;
use crate::app::settings::Settings;
use crate::domain::container::ContainerAction;
use crate::domain::service::ServiceAction;
use crate::error::{AppError, AppResult};
use crate::helper::TaskReport;
use crate::infra::docker::DockerClient;

const DEFAULT_PROFILES: &str = include_str!("../../resources/profiles.toml");

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all(serialize = "camelCase"))]
pub struct Profile {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub start_services: Vec<String>,
    #[serde(default)]
    pub stop_services: Vec<String>,
    #[serde(default)]
    pub start_compose: Vec<String>,
    #[serde(default)]
    pub stop_compose: Vec<String>,
    #[serde(default)]
    pub stop_all_compose: bool,
    /// Categorías de apps que este modo cierra (p. ej. `["dev"]` en Modo juego).
    #[serde(default)]
    pub stop_app_categories: Vec<AppCategory>,
    /// Apps concretas (ids del catálogo de apps) que este modo cierra.
    #[serde(default)]
    pub stop_apps: Vec<String>,
    /// Perfil de energía: "performance", "balanced" o "power-saver".
    #[serde(default)]
    pub power_profile: Option<String>,
    /// Activa (true) o desactiva (false) «No molestar» mientras dure el modo.
    #[serde(default)]
    pub do_not_disturb: Option<bool>,
    /// Pausa la indexación de archivos de GNOME mientras dure el modo.
    #[serde(default)]
    pub pause_indexing: bool,
}

impl Profile {
    /// ¿Cierra aplicaciones? (entonces hay que confirmarlo antes de aplicarlo).
    pub fn closes_apps(&self) -> bool {
        !self.stop_app_categories.is_empty() || !self.stop_apps.is_empty()
    }
}

pub const POWER_PROFILES: &[&str] = &["performance", "balanced", "power-saver"];

#[derive(Debug, Deserialize)]
struct ProfilesFile {
    #[serde(default)]
    profile: Vec<Profile>,
}

pub fn parse(raw: &str) -> AppResult<Vec<Profile>> {
    let file: ProfilesFile = toml::from_str(raw).map_err(|e| AppError::Config(e.to_string()))?;
    for p in &file.profile {
        let valid = !p.id.is_empty()
            && p.id.len() <= 64
            && p.id
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
        if !valid {
            return Err(AppError::Config(format!(
                "id de perfil no válido: {:?}",
                p.id
            )));
        }
        if let Some(pp) = p
            .power_profile
            .as_deref()
            .filter(|pp| !POWER_PROFILES.contains(pp))
        {
            return Err(AppError::Config(format!(
                "{}: perfil de energía no válido: {pp:?}",
                p.id
            )));
        }
        if let Some(bad) = p.stop_apps.iter().find(|a| !apps_catalog::valid_id(a)) {
            return Err(AppError::Config(format!(
                "{}: id de app no válido: {bad:?}",
                p.id
            )));
        }
    }
    Ok(file.profile)
}

pub fn user_file() -> Option<std::path::PathBuf> {
    Settings::config_dir().map(|d| d.join("profiles.toml"))
}

/// Perfiles por defecto + los del usuario (combinados por `id`).
pub fn load() -> AppResult<Vec<Profile>> {
    let mut profiles = parse(DEFAULT_PROFILES)?;
    if let Some(path) = user_file().filter(|p| p.exists()) {
        let user = parse(&std::fs::read_to_string(&path)?)?;
        let index: HashMap<String, usize> = profiles
            .iter()
            .enumerate()
            .map(|(i, p)| (p.id.clone(), i))
            .collect();
        for p in user {
            match index.get(&p.id) {
                Some(&i) => profiles[i] = p,
                None => profiles.push(p),
            }
        }
    }
    Ok(profiles)
}

/// Aplica un perfil y devuelve un informe por acción. Orden:
/// detener contenedores → detener servicios → arrancar servicios → arrancar contenedores.
pub async fn apply<F>(
    id: &str,
    dev: &DevServices,
    docker: &DockerClient,
    mut on_report: F,
) -> AppResult<Vec<TaskReport>>
where
    F: FnMut(&TaskReport) + Send,
{
    let profile = load()?
        .into_iter()
        .find(|p| p.id == id)
        .ok_or_else(|| AppError::NotFound(format!("perfil {id}")))?;
    let mut reports = Vec::new();
    let mut push = |task: String, result: AppResult<()>, ok_msg: String| {
        let report = match result {
            Ok(()) => TaskReport {
                task,
                ok: true,
                message: ok_msg,
                freed_bytes: 0,
                kept_back: 0,
                output: String::new(),
            },
            Err(e) => TaskReport {
                task,
                ok: false,
                message: e.to_string(),
                freed_bytes: 0,
                kept_back: 0,
                output: String::new(),
            },
        };
        on_report(&report);
        reports.push(report);
    };

    // 1. Contenedores a detener (si Docker no está activo no hay nada que parar).
    if let Ok(containers) = docker.list().await {
        let running = |c: &&crate::domain::container::ContainerInfo| {
            c.state == "running" || c.state == "restarting"
        };
        for c in containers.iter().filter(running).filter(|c| {
            profile.stop_all_compose
                || c.compose_project
                    .as_ref()
                    .is_some_and(|p| profile.stop_compose.contains(p))
        }) {
            let r = docker.perform(&c.id, ContainerAction::Stop).await;
            push(
                format!("container:{}", c.name),
                r,
                format!("Contenedor {} detenido", c.name),
            );
        }
    }

    // 2/3. Servicios (solo los instalados y que necesiten el cambio).
    let services = dev.list().await?;
    let by_id: HashMap<&str, _> = services.iter().map(|s| (s.id.as_str(), s)).collect();
    let is_running = |state: &str| matches!(state, "active" | "activating" | "reloading");
    for (ids, action) in [
        (&profile.stop_services, ServiceAction::Stop),
        (&profile.start_services, ServiceAction::Start),
    ] {
        for sid in ids {
            let Some(svc) = by_id.get(sid.as_str()).filter(|s| s.installed) else {
                continue;
            };
            let needed = match action {
                ServiceAction::Stop => is_running(&svc.active_state),
                _ => !is_running(&svc.active_state),
            };
            if !needed {
                continue;
            }
            let verb = if action == ServiceAction::Stop {
                "detenido"
            } else {
                "iniciado"
            };
            let r = dev.perform(sid, action).await.map(|_| ());
            let auth_rejected = matches!(r, Err(AppError::AuthRejected));
            push(format!("service:{sid}"), r, format!("{} {verb}", svc.name));
            if auth_rejected {
                return Ok(reports);
            }
        }
    }

    // 4. Contenedores a arrancar.
    if !profile.start_compose.is_empty() {
        match docker.list().await {
            Ok(containers) => {
                for c in containers.iter().filter(|c| {
                    c.state != "running"
                        && c.compose_project
                            .as_ref()
                            .is_some_and(|p| profile.start_compose.contains(p))
                }) {
                    let r = docker.perform(&c.id, ContainerAction::Start).await;
                    push(
                        format!("container:{}", c.name),
                        r,
                        format!("Contenedor {} iniciado", c.name),
                    );
                }
            }
            Err(e) => push("docker".into(), Err(e), String::new()),
        }
    }
    Ok(reports)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_profiles_are_valid() {
        let p = parse(DEFAULT_PROFILES).unwrap();
        assert!(p.iter().any(|x| x.id == "ligero" && x.stop_all_compose));
    }

    #[test]
    fn gaming_profile_stops_only_known_services() {
        let catalog = include_str!("../../resources/catalog.toml");
        let p = parse(DEFAULT_PROFILES).unwrap();
        let juego = p.iter().find(|x| x.id == "juego").expect("perfil juego");
        assert!(juego.stop_all_compose && juego.start_services.is_empty());
        assert!(juego.stop_services.iter().any(|s| s == "docker"));
        for s in &juego.stop_services {
            assert!(
                catalog.contains(&format!("id = \"{s}\"")),
                "servicio desconocido: {s}"
            );
        }
    }

    #[test]
    fn rejects_bad_ids_and_unknown_fields() {
        assert!(parse("[[profile]]\nid = \"Bad Id\"\nname = \"x\"").is_err());
        assert!(parse("[[profile]]\nid = \"x\"\nname = \"x\"\nrun = \"rm -rf /\"").is_err());
    }
}

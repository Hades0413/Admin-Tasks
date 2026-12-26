//! Acceso a Docker Engine por su API (socket Unix), sin invocar el CLI.

use std::sync::OnceLock;

use bollard::Docker;
use bollard::query_parameters::{
    DataUsageOptions, ListContainersOptions, LogsOptions, PruneBuildOptions,
    PruneContainersOptions, PruneImagesOptions, PruneVolumesOptions, RestartContainerOptions,
    StopContainerOptions,
};
use futures_util::StreamExt;
use regex::Regex;
use serde::Serialize;

use crate::domain::container::{ContainerAction, ContainerInfo, PortMapping};
use crate::error::{AppError, AppResult};

const STOP_TIMEOUT_SECS: i32 = 15;

#[derive(Clone, Default)]
pub struct DockerClient;

impl DockerClient {
    /// La conexión es perezosa: crearla no falla aunque Docker esté parado,
    /// así la app arranca igual y el error aparece solo al usar la vista.
    fn connect(&self) -> AppResult<Docker> {
        Ok(Docker::connect_with_local_defaults()?)
    }

    pub async fn list(&self) -> AppResult<Vec<ContainerInfo>> {
        let docker = self.connect()?;
        let options = ListContainersOptions {
            all: true,
            ..Default::default()
        };
        let summaries = docker.list_containers(Some(options)).await?;

        let mut containers: Vec<ContainerInfo> = summaries
            .into_iter()
            .map(|c| {
                let labels = c.labels.unwrap_or_default();
                let mut ports: Vec<PortMapping> = c
                    .ports
                    .unwrap_or_default()
                    .into_iter()
                    .map(|p| PortMapping {
                        host_ip: p.ip,
                        host_port: p.public_port,
                        container_port: p.private_port,
                        protocol: p.typ.map(|t| t.to_string()).unwrap_or_else(|| "tcp".into()),
                    })
                    .collect();
                ports.sort_by_key(|p| (p.container_port, p.host_port));
                ports.dedup_by_key(|p| (p.container_port, p.host_port, p.protocol.clone()));

                ContainerInfo {
                    id: c.id.unwrap_or_default(),
                    name: c
                        .names
                        .and_then(|n| n.into_iter().next())
                        .map(|n| n.trim_start_matches('/').to_owned())
                        .unwrap_or_default(),
                    image: c.image.unwrap_or_default(),
                    state: c.state.map(|s| s.to_string()).unwrap_or_default(),
                    status: c.status.unwrap_or_default(),
                    ports,
                    compose_project: labels.get("com.docker.compose.project").cloned(),
                    created: c.created.unwrap_or_default(),
                }
            })
            .collect();

        containers
            .sort_by(|a, b| (&a.compose_project, &a.name).cmp(&(&b.compose_project, &b.name)));
        Ok(containers)
    }

    pub async fn perform(&self, id: &str, action: ContainerAction) -> AppResult<()> {
        validate_container_id(id)?;
        let docker = self.connect()?;
        // Desde bollard 0.22, start/stop distinguen «hecho ahora» de «ya estaba así» (HTTP 304).
        // Ambos cuentan como éxito: el contenedor queda en el estado pedido.
        match action {
            ContainerAction::Start => {
                docker.start_container(id, None).await?;
            }
            ContainerAction::Stop => {
                let options = StopContainerOptions {
                    t: Some(STOP_TIMEOUT_SECS),
                    ..Default::default()
                };
                docker.stop_container(id, Some(options)).await?;
            }
            ContainerAction::Restart => {
                let options = RestartContainerOptions {
                    t: Some(STOP_TIMEOUT_SECS),
                    ..Default::default()
                };
                docker.restart_container(id, Some(options)).await?;
            }
        }
        Ok(())
    }
}

/// Espacio recuperable por categoría (`docker system df`).
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DockerUsage {
    pub build_cache: Option<u64>,
    pub images: Option<u64>,
    pub containers: Option<u64>,
    pub volumes: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PruneKind {
    BuildCache,
    StoppedContainers,
    DanglingImages,
    UnusedVolumes,
}

const MAX_LOG_LINES: u32 = 2000;

impl DockerClient {
    pub async fn usage(&self) -> AppResult<DockerUsage> {
        let docker = self.connect()?;
        let df = docker.df(None::<DataUsageOptions>).await?;
        let r = |v: Option<i64>| v.and_then(|x| u64::try_from(x).ok());
        Ok(DockerUsage {
            build_cache: df.build_cache_usage.and_then(|u| r(u.reclaimable)),
            images: df.image_usage.and_then(|u| r(u.reclaimable)),
            containers: df.container_usage.and_then(|u| r(u.reclaimable)),
            volumes: df.volume_usage.and_then(|u| r(u.reclaimable)),
        })
    }

    /// Ejecuta un `prune` y devuelve los bytes liberados.
    pub async fn prune(&self, kind: PruneKind) -> AppResult<u64> {
        let docker = self.connect()?;
        let freed = match kind {
            PruneKind::BuildCache => {
                let options = PruneBuildOptions {
                    all: Some(true),
                    ..Default::default()
                };
                docker.prune_build(Some(options)).await?.space_reclaimed
            }
            PruneKind::StoppedContainers => {
                docker
                    .prune_containers(None::<PruneContainersOptions>)
                    .await?
                    .space_reclaimed
            }
            PruneKind::DanglingImages => {
                docker
                    .prune_images(None::<PruneImagesOptions>)
                    .await?
                    .space_reclaimed
            }
            PruneKind::UnusedVolumes => {
                docker
                    .prune_volumes(None::<PruneVolumesOptions>)
                    .await?
                    .space_reclaimed
            }
        };
        Ok(freed.and_then(|v| u64::try_from(v).ok()).unwrap_or(0))
    }

    /// Últimas líneas de log de un contenedor (stdout + stderr) con marca de tiempo.
    pub async fn logs(&self, id: &str, lines: u32) -> AppResult<Vec<String>> {
        validate_container_id(id)?;
        let docker = self.connect()?;
        let options = LogsOptions {
            stdout: true,
            stderr: true,
            timestamps: true,
            tail: lines.clamp(1, MAX_LOG_LINES).to_string(),
            ..Default::default()
        };
        let mut stream = docker.logs(id, Some(options));
        let mut out = Vec::new();
        while let Some(chunk) = stream.next().await {
            let text = chunk?.to_string();
            out.extend(text.lines().map(str::to_owned));
        }
        Ok(out)
    }
}

/// Solo se aceptan identificadores hexadecimales (cortos o completos).
fn validate_container_id(id: &str) -> AppResult<()> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"^[a-f0-9]{12,64}$").expect("regex válida"));
    if re.is_match(id) {
        Ok(())
    } else {
        Err(AppError::InvalidInput(
            "identificador de contenedor no válido".into(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::validate_container_id;

    #[test]
    fn container_ids() {
        assert!(validate_container_id("a1b2c3d4e5f6").is_ok());
        assert!(validate_container_id(&"f".repeat(64)).is_ok());
        assert!(validate_container_id("abc").is_err());
        assert!(validate_container_id("my_container").is_err());
        assert!(validate_container_id("a1b2c3d4e5f6/../x").is_err());
    }
}

use std::collections::HashMap;
use std::path::PathBuf;

use crate::app::security::ports;
use crate::app::settings::Settings;
use crate::domain::container::ContainerInfo;
use crate::domain::security::ListeningSocket;
use crate::domain::service::{ServiceScope, UnitStatus};
use crate::error::{AppError, AppResult};
use crate::infra::docker::DockerClient;
use crate::infra::systemd::SystemdClient;

/// Hechos del sistema recogidos antes de evaluar las comprobaciones.
pub struct ScanContext {
    pub home: PathBuf,
    pub username: String,
    pub groups: Vec<String>,
    pub settings: Settings,
    pub system_units: HashMap<String, UnitStatus>,
    pub user_units: HashMap<String, UnitStatus>,
    /// `None` si Docker no está disponible.
    pub containers: Option<Vec<ContainerInfo>>,
    pub sockets: Vec<ListeningSocket>,
}

impl ScanContext {
    pub async fn gather(
        systemd: &SystemdClient,
        docker: &DockerClient,
        settings: Settings,
    ) -> AppResult<Self> {
        let home = dirs::home_dir()
            .ok_or_else(|| AppError::Internal("no se pudo determinar HOME".into()))?;
        let username = std::env::var("USER").unwrap_or_default();

        let (system, user, containers) = tokio::join!(
            systemd.list_services(ServiceScope::System),
            systemd.list_services(ServiceScope::User),
            docker.list(),
        );
        let containers = containers.ok();
        let sockets = {
            let containers = containers.clone();
            tokio::task::spawn_blocking(move || ports::listening_sockets(containers.as_deref()))
                .await?
        };
        let groups = user_groups(&username);

        let index = |v: Vec<UnitStatus>| v.into_iter().map(|u| (u.name.clone(), u)).collect();
        Ok(Self {
            home,
            username,
            groups,
            settings,
            system_units: index(system?),
            user_units: index(user.unwrap_or_default()),
            containers,
            sockets,
        })
    }

    pub fn system_unit(&self, name: &str) -> Option<&UnitStatus> {
        self.system_units
            .get(name)
            .filter(|u| u.load_state != "not-found")
    }

    pub fn in_group(&self, group: &str) -> bool {
        self.groups.iter().any(|g| g == group)
    }
}

/// Grupos suplementarios del usuario según `/etc/group`.
fn user_groups(username: &str) -> Vec<String> {
    let Ok(content) = std::fs::read_to_string("/etc/group") else {
        return Vec::new();
    };
    parse_groups(&content, username)
}

pub(crate) fn parse_groups(content: &str, username: &str) -> Vec<String> {
    content
        .lines()
        .filter_map(|line| {
            let mut parts = line.split(':');
            let name = parts.next()?;
            let members = parts.nth(2)?;
            members
                .split(',')
                .any(|m| m == username)
                .then(|| name.to_owned())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::parse_groups;

    #[test]
    fn groups() {
        let etc = "root:x:0:\nsudo:x:27:hades\ndocker:x:999:alice,hades\nusers:x:100:bob";
        assert_eq!(parse_groups(etc, "hades"), ["sudo", "docker"]);
        assert!(parse_groups(etc, "hade").is_empty());
    }
}

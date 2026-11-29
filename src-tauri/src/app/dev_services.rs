//! Caso de uso: servicios de desarrollo (catálogo + estado real de systemd).

use std::collections::HashMap;

use crate::app::catalog::{Catalog, CatalogEntry};
use crate::app::detection;
use crate::domain::service::{DevService, ServiceAction, ServiceScope, UnitStatus};
use crate::error::{AppError, AppResult};
use crate::infra::systemd::{SystemdClient, UnitName};

pub struct DevServices {
    catalog: Catalog,
    systemd: SystemdClient,
}

impl DevServices {
    pub fn new(catalog: Catalog, systemd: SystemdClient) -> Self {
        Self { catalog, systemd }
    }

    /// Servicios del catálogo que usan ese puerto.
    pub fn by_port(&self, port: u16) -> Vec<crate::app::catalog::CatalogEntry> {
        self.catalog
            .entries()
            .iter()
            .filter(|e| e.ports.contains(&port))
            .cloned()
            .collect()
    }

    /// Unidades del sistema y del usuario. Un fallo del bus de sesión no debe
    /// ocultar los servicios del sistema.
    async fn snapshot(&self) -> AppResult<(Vec<UnitStatus>, Vec<UnitStatus>)> {
        let (system, user) = tokio::join!(
            self.systemd.list_services(ServiceScope::System),
            self.systemd.list_services(ServiceScope::User)
        );
        Ok((system?, user.unwrap_or_default()))
    }

    /// Catálogo fijo + servicios detectados automáticamente en este equipo.
    fn effective_catalog(&self, system: &[UnitStatus], user: &[UnitStatus]) -> Catalog {
        let covered = self.catalog.covered_units();
        let all: Vec<UnitStatus> = system.iter().chain(user).cloned().collect();
        let detected = detection::detect(&all, &covered);
        self.catalog.clone().with_entries(detected)
    }

    pub async fn list(&self) -> AppResult<Vec<DevService>> {
        let (system_list, user_list) = self.snapshot().await?;
        let catalog = self.effective_catalog(&system_list, &user_list);
        let system = index(system_list);
        let user = index(user_list);

        Ok(catalog
            .entries()
            .iter()
            .map(|entry| {
                let units = match entry.scope {
                    ServiceScope::System => &system,
                    ServiceScope::User => &user,
                };
                resolve(entry, units)
            })
            .collect())
    }

    pub async fn perform(&self, id: &str, action: ServiceAction) -> AppResult<DevService> {
        // El id debe existir en el catálogo efectivo: nunca se acepta un nombre de unidad libre.
        let (system_list, user_list) = self.snapshot().await?;
        let catalog = self.effective_catalog(&system_list, &user_list);
        let entry = catalog
            .get(id)
            .ok_or_else(|| AppError::NotFound(format!("servicio {id:?} no está en el catálogo")))?;

        let installed = index(match entry.scope {
            ServiceScope::System => system_list,
            ServiceScope::User => user_list,
        });
        let resolved = resolve(entry, &installed);
        let unit = resolved.unit.as_deref().ok_or_else(|| {
            AppError::NotFound(format!("{} no está instalado en este equipo", entry.name))
        })?;

        let mut units = vec![UnitName::parse(unit)?];
        if matches!(
            action,
            ServiceAction::Stop | ServiceAction::Enable | ServiceAction::Disable
        ) {
            for related in &entry.related {
                if installed.contains_key(related.as_str()) || related.ends_with(".socket") {
                    units.push(UnitName::parse(related)?);
                }
            }
        }
        // Enable/Disable solo opera sobre unidades con archivo propio.
        if action.changes_unit_files() {
            units.retain(|u| {
                installed
                    .get(u.as_str())
                    .is_some_and(|s| s.unit_file_state.is_some())
            });
            if units.is_empty() {
                return Err(AppError::InvalidInput(format!(
                    "{unit} no admite habilitar/deshabilitar"
                )));
            }
        }

        self.systemd.perform(entry.scope, &units, action).await?;

        let refreshed = index(self.systemd.list_services(entry.scope).await?);
        Ok(resolve(entry, &refreshed))
    }
}

fn index(units: Vec<UnitStatus>) -> HashMap<String, UnitStatus> {
    units.into_iter().map(|u| (u.name.clone(), u)).collect()
}

/// Elige la primera unidad candidata que exista realmente en el sistema.
fn resolve(entry: &CatalogEntry, units: &HashMap<String, UnitStatus>) -> DevService {
    let found = entry
        .units
        .iter()
        .filter_map(|name| units.get(name.as_str()))
        .find(|u| {
            u.load_state != "not-found" && (u.unit_file_state.is_some() || u.load_state == "loaded")
        });

    DevService {
        id: entry.id.clone(),
        name: entry.name.clone(),
        category: entry.category.clone(),
        description: entry.description.clone(),
        ports: entry.ports.clone(),
        scope: entry.scope,
        unit: found.map(|u| u.name.clone()),
        installed: found.is_some(),
        active_state: found
            .map(|u| u.active_state.clone())
            .unwrap_or_else(|| "inactive".into()),
        sub_state: found.map(|u| u.sub_state.clone()).unwrap_or_default(),
        unit_file_state: found.and_then(|u| u.unit_file_state.clone()),
        risk_note: entry.risk.clone(),
        auto_detected: entry.auto_detected,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unit(name: &str, active: &str, file: Option<&str>) -> UnitStatus {
        UnitStatus {
            name: name.into(),
            description: String::new(),
            load_state: "loaded".into(),
            active_state: active.into(),
            sub_state: String::new(),
            unit_file_state: file.map(Into::into),
            unit_file_path: None,
            scope: ServiceScope::System,
        }
    }

    #[test]
    fn resolves_first_existing_candidate() {
        let catalog = Catalog::parse(
            r#"[[service]]
            id = "mysql"
            name = "MySQL"
            category = "BD"
            units = ["mysql.service", "mariadb.service"]"#,
        )
        .unwrap();
        let units = index(vec![unit("mariadb.service", "active", Some("enabled"))]);
        let svc = resolve(&catalog.entries()[0], &units);
        assert!(svc.installed);
        assert_eq!(svc.unit.as_deref(), Some("mariadb.service"));
        assert_eq!(svc.active_state, "active");

        let none = resolve(&catalog.entries()[0], &HashMap::new());
        assert!(!none.installed);
    }
}

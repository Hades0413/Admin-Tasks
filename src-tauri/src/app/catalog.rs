//! Catálogo de servicios de desarrollo: valores por defecto embebidos en el
//! binario + fusión opcional con el catálogo del usuario.

use std::collections::HashMap;

use serde::Deserialize;

use crate::app::settings::Settings;
use crate::domain::service::ServiceScope;
use crate::error::{AppError, AppResult};
use crate::infra::systemd::UnitName;

const DEFAULT_CATALOG: &str = include_str!("../../resources/catalog.toml");

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CatalogEntry {
    pub id: String,
    pub name: String,
    pub category: String,
    pub units: Vec<String>,
    #[serde(default)]
    pub related: Vec<String>,
    #[serde(default)]
    pub ports: Vec<u16>,
    #[serde(default)]
    pub scope: ServiceScope,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub risk: Option<String>,
    /// Generada por la detección automática, no por el catálogo.
    #[serde(skip)]
    pub auto_detected: bool,
}

#[derive(Debug, Deserialize)]
struct CatalogFile {
    #[serde(default)]
    service: Vec<CatalogEntry>,
}

#[derive(Debug, Clone)]
pub struct Catalog {
    entries: Vec<CatalogEntry>,
}

impl Catalog {
    pub fn load() -> AppResult<Self> {
        let mut catalog = Self::parse(DEFAULT_CATALOG)?;
        if let Some(path) = Settings::config_dir().map(|d| d.join("catalog.toml"))
            && path.exists()
        {
            match std::fs::read_to_string(&path)
                .map_err(AppError::from)
                .and_then(|raw| Self::parse(&raw))
            {
                Ok(user) => catalog.merge(user),
                Err(err) => {
                    tracing::error!("catálogo de usuario ignorado ({}): {err}", path.display())
                }
            }
        }
        Ok(catalog)
    }

    pub fn parse(raw: &str) -> AppResult<Self> {
        let file: CatalogFile = toml::from_str(raw).map_err(|e| AppError::Config(e.to_string()))?;
        for entry in &file.service {
            validate(entry)?;
        }
        Ok(Self {
            entries: file.service,
        })
    }

    /// Las entradas del usuario sustituyen a las de igual `id` y añaden el resto.
    pub fn merge(&mut self, other: Catalog) {
        let index: HashMap<String, usize> = self
            .entries
            .iter()
            .enumerate()
            .map(|(i, e)| (e.id.clone(), i))
            .collect();
        for entry in other.entries {
            match index.get(&entry.id) {
                Some(&i) => self.entries[i] = entry,
                None => self.entries.push(entry),
            }
        }
    }

    pub fn entries(&self) -> &[CatalogEntry] {
        &self.entries
    }

    /// Unidades ya cubiertas por el catálogo (principales y relacionadas).
    pub fn covered_units(&self) -> std::collections::HashSet<&str> {
        self.entries
            .iter()
            .flat_map(|e| e.units.iter().chain(&e.related))
            .map(String::as_str)
            .collect()
    }

    pub fn with_entries(mut self, extra: Vec<CatalogEntry>) -> Self {
        self.entries.extend(extra);
        self
    }

    pub fn get(&self, id: &str) -> Option<&CatalogEntry> {
        self.entries.iter().find(|e| e.id == id)
    }
}

fn validate(entry: &CatalogEntry) -> AppResult<()> {
    let id_ok = !entry.id.is_empty()
        && entry.id.len() <= 64
        && entry
            .id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if !id_ok {
        return Err(AppError::Config(format!(
            "id de servicio no válido: {:?}",
            entry.id
        )));
    }
    if entry.units.is_empty() {
        return Err(AppError::Config(format!(
            "{}: `units` no puede estar vacío",
            entry.id
        )));
    }
    for unit in entry.units.iter().chain(&entry.related) {
        UnitName::parse(unit).map_err(|e| AppError::Config(format!("{}: {e}", entry.id)))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_catalog_is_valid() {
        let catalog = Catalog::parse(DEFAULT_CATALOG).expect("catálogo por defecto válido");
        assert!(catalog.get("mysql").is_some());
        assert!(
            catalog
                .get("docker")
                .is_some_and(|d| d.related == ["docker.socket"])
        );
        let mut ids: Vec<_> = catalog.entries().iter().map(|e| &e.id).collect();
        let total = ids.len();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), total, "ids duplicados en el catálogo");
    }

    #[test]
    fn merge_overrides_and_appends() {
        let mut base = Catalog::parse(DEFAULT_CATALOG).unwrap();
        let user = Catalog::parse(
            r#"
            [[service]]
            id = "mysql"
            name = "Mi MySQL"
            category = "BD"
            units = ["mysql.service"]

            [[service]]
            id = "rabbitmq"
            name = "RabbitMQ"
            category = "Mensajería"
            units = ["rabbitmq-server.service"]
            ports = [5672]
            "#,
        )
        .unwrap();
        let before = base.entries().len();
        base.merge(user);
        assert_eq!(base.entries().len(), before + 1);
        assert_eq!(base.get("mysql").unwrap().name, "Mi MySQL");
    }

    #[test]
    fn rejects_malicious_units() {
        let bad = r#"
            [[service]]
            id = "x"
            name = "x"
            category = "x"
            units = ["../../evil.service"]
        "#;
        assert!(Catalog::parse(bad).is_err());
    }
}

//! Registro de comprobaciones de seguridad, agrupadas por dominio.

pub(crate) mod credentials;
mod network;
pub(crate) mod services;
pub(crate) mod system;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::Arc;

use super::SecurityCheck;

/// Declara id, categoría y título de una comprobación.
macro_rules! meta {
    ($id:literal, $category:expr, $title:literal) => {
        fn id(&self) -> &'static str {
            $id
        }
        fn category(&self) -> &'static str {
            $category
        }
        fn title(&self) -> &'static str {
            $title
        }
    };
}
pub(crate) use meta;

pub const CAT_NETWORK: &str = "Red";
pub const CAT_CREDENTIALS: &str = "Credenciales y secretos";
pub const CAT_SYSTEM: &str = "Sistema";
pub const CAT_SERVICES: &str = "Servicios";

pub fn all() -> Vec<Arc<dyn SecurityCheck>> {
    vec![
        Arc::new(network::Firewall),
        Arc::new(network::ExposedPorts),
        Arc::new(network::DockerExposure),
        Arc::new(credentials::SshKeys),
        Arc::new(credentials::GitCredentials),
        Arc::new(credentials::EnvFiles),
        Arc::new(credentials::HistorySecrets),
        Arc::new(credentials::SensitiveFiles),
        Arc::new(system::SecureBoot),
        Arc::new(system::DiskEncryption),
        Arc::new(system::KernelHardening),
        Arc::new(system::AppArmor),
        Arc::new(system::PendingUpdates),
        Arc::new(system::AutomaticUpdates),
        Arc::new(system::EndOfLifeSoftware),
        Arc::new(system::PrivilegedAccounts),
        Arc::new(system::PathHijack),
        Arc::new(services::RemoteAccess),
        Arc::new(services::SshServer),
        Arc::new(services::UnneededServices),
    ]
}

// ── utilidades compartidas ─────────────────────────────────────

/// Modo de permisos (sin seguir enlaces simbólicos).
pub(crate) fn mode(path: &Path) -> Option<u32> {
    fs::symlink_metadata(path)
        .ok()
        .map(|m| m.permissions().mode() & 0o7777)
}

/// Legible por grupo u otros.
pub(crate) fn readable_by_others(mode: u32) -> bool {
    mode & 0o044 != 0
}

/// Ruta relativa a HOME para no mostrar rutas absolutas largas.
pub(crate) fn display_path(path: &Path, home: &Path) -> String {
    match path.strip_prefix(home) {
        Ok(rel) => format!("~/{}", rel.display()),
        Err(_) => path.display().to_string(),
    }
}

/// Lee un archivo de texto con límite de tamaño para no cargar binarios enormes.
pub(crate) fn read_limited(path: &Path, max_bytes: u64) -> Option<String> {
    let meta = fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > max_bytes {
        return None;
    }
    fs::read(path)
        .ok()
        .map(|b| String::from_utf8_lossy(&b).into_owned())
}

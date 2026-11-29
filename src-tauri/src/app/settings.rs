//! Ajustes de usuario en `~/.config/admin-tasks/settings.toml`.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{AppError, AppResult};

pub const APP_DIR: &str = "admin-tasks";
const MAX_SCAN_DEPTH_LIMIT: usize = 12;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AlertSettings {
    pub enabled: bool,
    /// CPU por encima de este % …
    pub cpu_percent: f32,
    /// … durante al menos estos segundos.
    pub cpu_seconds: u64,
    pub memory_percent: f32,
    /// Aviso cuando un volumen tiene menos de este % libre.
    pub disk_free_percent: f32,
    pub gpu_temperature_c: u32,
    pub failed_services: bool,
    pub new_exposed_ports: bool,
    /// Avisar de errores de lectura nuevos en los discos (cada 5 min).
    pub disk_errors: bool,
    /// Comprobar actualizaciones cada 6 h y avisar si hay de seguridad.
    pub check_updates: bool,
    /// Avisar si la última copia de seguridad tiene más de 7 días.
    pub stale_backup: bool,
}

impl Default for AlertSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            cpu_percent: 90.0,
            cpu_seconds: 120,
            memory_percent: 92.0,
            disk_free_percent: 8.0,
            gpu_temperature_c: 85,
            failed_services: true,
            new_exposed_ports: true,
            disk_errors: true,
            check_updates: true,
            stale_backup: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "snake_case")]
pub struct Settings {
    /// Carpetas donde buscar archivos `.env` con permisos laxos. `~` = HOME.
    pub scan_roots: Vec<String>,
    /// Profundidad máxima del recorrido de carpetas.
    pub max_scan_depth: usize,
    /// Carpetas que nunca se recorren.
    pub skip_dirs: Vec<String>,
    /// Al cerrar la ventana la app sigue en la bandeja del sistema.
    pub close_to_tray: bool,
    /// Días de historial de métricas que se conservan.
    pub history_days: u32,
    pub alerts: AlertSettings,
    /// Apps (ids del catálogo de apps) que ningún modo cierra nunca.
    pub always_on_apps: Vec<String>,
    /// Carpetas donde buscar proyectos (repositorios git). `~` = HOME.
    pub project_roots: Vec<String>,
    /// Profundidad máxima de búsqueda de proyectos dentro de cada carpeta.
    pub project_scan_depth: usize,
    /// Asistente de instalación con IA (las claves van en el llavero, no aquí).
    pub ai: crate::app::ai::AiSettings,
    /// Crear un punto de restauración (Timeshift) antes de actualizar el sistema.
    pub restore_point_before_update: bool,
    /// Copias de seguridad con restic.
    pub backup: crate::app::backup::BackupSettings,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            scan_roots: vec!["~".into()],
            max_scan_depth: 6,
            skip_dirs: [
                "node_modules",
                ".git",
                ".cache",
                "target",
                "vendor",
                ".venv",
                "venv",
                "__pycache__",
                ".npm",
                ".cargo",
                ".rustup",
                ".gradle",
                ".m2",
                ".nvm",
                "snap",
                ".local",
                ".var",
                "dist",
                "build",
                ".next",
                ".android",
                "Android",
                ".pub-cache",
                ".vscode",
                ".vscode-server",
                ".devin",
                ".cursor",
                ".windsurf",
                ".config",
            ]
            .map(String::from)
            .to_vec(),
            close_to_tray: true,
            history_days: 30,
            alerts: AlertSettings::default(),
            always_on_apps: Vec::new(),
            project_roots: [
                "~/Proyectos",
                "~/projects",
                "~/dev",
                "~/code",
                "~/src",
                "~/workspace",
            ]
            .map(String::from)
            .to_vec(),
            project_scan_depth: 4,
            ai: crate::app::ai::AiSettings::default(),
            restore_point_before_update: false,
            backup: crate::app::backup::BackupSettings::default(),
        }
    }
}

impl Settings {
    pub fn config_dir() -> Option<PathBuf> {
        dirs::config_dir().map(|d| d.join(APP_DIR))
    }

    /// Carga los ajustes; si no existen o están mal formados se usan los
    /// predeterminados (se registra el error, la app no debe caerse por ello).
    pub fn load() -> Self {
        let Some(path) = Self::config_dir().map(|d| d.join("settings.toml")) else {
            return Self::default();
        };
        match Self::load_from(&path) {
            Ok(Some(settings)) => settings,
            Ok(None) => Self::default(),
            Err(err) => {
                tracing::error!("{}: {err}", path.display());
                Self::default()
            }
        }
    }

    fn load_from(path: &Path) -> AppResult<Option<Self>> {
        if !path.exists() {
            return Ok(None);
        }
        let raw = std::fs::read_to_string(path)?;
        let settings: Self = toml::from_str(&raw).map_err(|e| AppError::Config(e.to_string()))?;
        Ok(Some(settings.sanitized()))
    }

    /// Acota valores a rangos razonables (la UI y el archivo pueden traer cualquier cosa).
    pub fn sanitized(mut self) -> Self {
        self.max_scan_depth = self.max_scan_depth.clamp(1, MAX_SCAN_DEPTH_LIMIT);
        self.history_days = self.history_days.clamp(1, 365);
        self.scan_roots
            .retain(|r| !r.trim().is_empty() && (r.starts_with('~') || r.starts_with('/')));
        self.scan_roots.truncate(20);
        self.project_roots
            .retain(|r| !r.trim().is_empty() && (r.starts_with('~') || r.starts_with('/')));
        self.project_roots.truncate(20);
        self.project_scan_depth = self.project_scan_depth.clamp(1, 8);
        self.always_on_apps
            .retain(|id| crate::app::apps_catalog::valid_id(id));
        self.always_on_apps.sort();
        self.always_on_apps.dedup();
        self.ai = self.ai.sanitized();
        let b = &mut self.backup;
        if !matches!(b.schedule.as_str(), "off" | "daily" | "weekly") {
            b.schedule = "off".into();
        }
        b.keep_daily = b.keep_daily.clamp(1, 60);
        b.keep_weekly = b.keep_weekly.clamp(0, 52);
        b.keep_monthly = b.keep_monthly.clamp(0, 60);
        b.paths.retain(|p| p.starts_with('~') || p.starts_with('/'));
        if b.paths.is_empty() {
            b.paths.push("~".into());
        }
        b.paths.truncate(20);
        b.excludes
            .retain(|e| !e.trim().is_empty() && e.len() <= 300);
        b.excludes.truncate(100);
        let a = &mut self.alerts;
        a.cpu_percent = a.cpu_percent.clamp(10.0, 100.0);
        a.cpu_seconds = a.cpu_seconds.clamp(10, 3600);
        a.memory_percent = a.memory_percent.clamp(10.0, 100.0);
        a.disk_free_percent = a.disk_free_percent.clamp(1.0, 50.0);
        a.gpu_temperature_c = a.gpu_temperature_c.clamp(50, 110);
        self
    }

    /// Guarda los ajustes en `settings.toml` (escritura atómica).
    pub fn save(&self) -> AppResult<()> {
        let dir = Self::config_dir()
            .ok_or_else(|| AppError::Config("sin carpeta de configuración".into()))?;
        std::fs::create_dir_all(&dir)?;
        let body = toml::to_string_pretty(self).map_err(|e| AppError::Config(e.to_string()))?;
        let tmp = dir.join("settings.toml.tmp");
        std::fs::write(
            &tmp,
            format!("# Ajustes de Admin Tasks (también editables desde la app)\n{body}"),
        )?;
        std::fs::rename(tmp, dir.join("settings.toml"))?;
        Ok(())
    }

    /// Raíces de búsqueda resueltas y existentes.
    pub fn resolved_project_roots(&self, home: &Path) -> Vec<PathBuf> {
        resolve_roots(&self.project_roots, home)
    }

    pub fn resolved_scan_roots(&self, home: &Path) -> Vec<PathBuf> {
        resolve_roots(&self.scan_roots, home)
    }
}

/// Expande `~` y devuelve solo carpetas absolutas que existen.
fn resolve_roots(roots: &[String], home: &Path) -> Vec<PathBuf> {
    roots
        .iter()
        .map(|root| match root.strip_prefix('~') {
            Some(rest) => home.join(rest.trim_start_matches('/')),
            None => PathBuf::from(root),
        })
        .filter(|p| p.is_absolute() && p.is_dir())
        .collect()
}

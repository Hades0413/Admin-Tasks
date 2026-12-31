//! Cliente de systemd por D-Bus.
//!
//! No se ejecuta `systemctl` ni ninguna shell: se habla directamente con
//! `org.freedesktop.systemd1`. Para el bus del sistema se activa el flag
//! `ALLOW_INTERACTIVE_AUTH`, de modo que polkit muestra su diálogo nativo
//! de contraseña cuando la acción lo requiere. La aplicación nunca ve ni
//! almacena credenciales y nunca se ejecuta como root.

use std::collections::HashMap;
use std::sync::OnceLock;
use std::time::Duration;

use regex::Regex;
use zbus::proxy::MethodFlags;

use zbus::{Connection, OwnedObjectPath, Proxy};

use crate::domain::service::{ServiceAction, ServiceScope, UnitStatus};
use crate::error::{AppError, AppResult};

const DESTINATION: &str = "org.freedesktop.systemd1";
const PATH: &str = "/org/freedesktop/systemd1";
const MANAGER: &str = "org.freedesktop.systemd1.Manager";
const SETTLE_TIMEOUT: Duration = Duration::from_secs(45);

/// Nombre de unidad validado. Solo admite `.service`, `.socket` y `.path` con el
/// juego de caracteres permitido por systemd, lo que impide inyectar
/// patrones, rutas u otros tipos de unidad.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct UnitName(String);

impl UnitName {
    pub fn parse(raw: &str) -> AppResult<Self> {
        static RE: OnceLock<Regex> = OnceLock::new();
        let re = RE.get_or_init(|| {
            Regex::new(r"^[A-Za-z0-9:_.\\@-]{1,250}\.(service|socket|path)$").expect("regex válida")
        });
        if re.is_match(raw) && !raw.contains("..") {
            Ok(Self(raw.to_owned()))
        } else {
            Err(AppError::InvalidInput(format!(
                "nombre de unidad no permitido: {raw:?}"
            )))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Tupla devuelta por `ListUnits*`: (name, description, load, active, sub,
/// following, unit_path, job_id, job_type, job_path).
type RawUnit = (
    String,
    String,
    String,
    String,
    String,
    String,
    OwnedObjectPath,
    u32,
    String,
    OwnedObjectPath,
);

/// Cuánto vale la lista de archivos de unidad (lo que cambie fuera de la app,
/// p. ej. `systemctl enable` en una terminal, se ve como mucho tras este tiempo).
const UNIT_FILES_TTL: std::time::Duration = std::time::Duration::from_secs(60);
static SYSTEM_UNIT_FILES: crate::util::Cached<Vec<(String, String)>> = crate::util::Cached::new();
static USER_UNIT_FILES: crate::util::Cached<Vec<(String, String)>> = crate::util::Cached::new();

fn unit_files_cache(scope: ServiceScope) -> &'static crate::util::Cached<Vec<(String, String)>> {
    match scope {
        ServiceScope::System => &SYSTEM_UNIT_FILES,
        ServiceScope::User => &USER_UNIT_FILES,
    }
}

/// Tras habilitar o deshabilitar unidades por otra vía (systemctl), olvidar la caché.
pub fn invalidate_unit_files() {
    SYSTEM_UNIT_FILES.clear();
    USER_UNIT_FILES.clear();
}

#[derive(Clone)]
pub struct SystemdClient {
    system: Connection,
    session: Option<Connection>,
}

impl SystemdClient {
    pub async fn connect() -> AppResult<Self> {
        let system = Connection::system().await?;
        let session = match Connection::session().await {
            Ok(conn) => Some(conn),
            Err(err) => {
                tracing::warn!("sin bus de sesión, servicios de usuario deshabilitados: {err}");
                None
            }
        };
        Ok(Self { system, session })
    }

    /// Conexión al bus de sesión (la comparten otros adaptadores).
    pub fn session(&self) -> Option<&Connection> {
        self.session.as_ref()
    }

    fn connection(&self, scope: ServiceScope) -> AppResult<&Connection> {
        match scope {
            ServiceScope::System => Ok(&self.system),
            ServiceScope::User => self
                .session
                .as_ref()
                .ok_or_else(|| AppError::Systemd("no hay bus de sesión disponible".into())),
        }
    }

    async fn manager(&self, scope: ServiceScope) -> AppResult<Proxy<'static>> {
        Ok(Proxy::new(self.connection(scope)?, DESTINATION, PATH, MANAGER).await?)
    }

    /// Archivos de unidad y su estado (enabled, disabled…). Pedirlos obliga a
    /// systemd a leer todos del disco (~0,5 s de CPU de PID 1), y Servicios de
    /// desarrollo los pedía cada 5 s: se guardan [`UNIT_FILES_TTL`] y se olvidan
    /// en cuanto la app habilita o deshabilita algo.
    async fn unit_files(
        &self,
        scope: ServiceScope,
        manager: &Proxy<'static>,
    ) -> zbus::Result<Vec<(String, String)>> {
        let cache = unit_files_cache(scope);
        if let Some(files) = cache.get(UNIT_FILES_TTL) {
            return Ok(files);
        }
        let args: (Vec<&str>, Vec<&str>) = (Vec::new(), vec!["*.service"]);
        let files: Vec<(String, String)> = manager.call("ListUnitFilesByPatterns", &args).await?;
        cache.set(files.clone());
        Ok(files)
    }

    /// Solo los nombres de los servicios en estado «failed». Mucho más barato que
    /// [`Self::list_services`]: no pide la lista de archivos de unidad, que obliga
    /// a systemd a leerlos todos del disco (~0,5 s de CPU de PID 1 en cada llamada).
    /// Es lo que usan las alertas periódicas.
    pub async fn failed_services(&self, scope: ServiceScope) -> AppResult<Vec<String>> {
        let manager = self.manager(scope).await?;
        let args: (Vec<&str>, Vec<&str>) = (vec!["failed"], vec!["*.service"]);
        let units: Vec<RawUnit> = manager.call("ListUnitsByPatterns", &args).await?;
        Ok(units.into_iter().map(|u| u.0).collect())
    }

    /// Todas las unidades de servicio: las cargadas en memoria más las que
    /// solo existen como archivo (p. ej. servicios deshabilitados y parados).
    pub async fn list_services(&self, scope: ServiceScope) -> AppResult<Vec<UnitStatus>> {
        let manager = self.manager(scope).await?;
        // (estados, patrones): sin filtro de estado, solo servicios.
        let args: (Vec<&str>, Vec<&str>) = (Vec::new(), vec!["*.service"]);

        let (loaded, files) = tokio::try_join!(
            manager.call::<_, _, Vec<RawUnit>>("ListUnitsByPatterns", &args),
            self.unit_files(scope, &manager),
        )?;

        let file_states: HashMap<String, (String, String)> = files
            .into_iter()
            .filter_map(|(path, state)| {
                let name = path.rsplit('/').next()?.to_owned();
                Some((name, (state, path)))
            })
            .collect();

        let mut units: HashMap<String, UnitStatus> = loaded
            .into_iter()
            .map(|raw| {
                let status = to_status(raw, scope, None);
                (status.name.clone(), status)
            })
            .collect();

        for (name, (state, path)) in &file_states {
            units
                .entry(name.clone())
                .and_modify(|u| {
                    u.unit_file_state = Some(state.clone());
                    u.unit_file_path = Some(path.clone());
                })
                .or_insert_with(|| UnitStatus {
                    name: name.clone(),
                    description: String::new(),
                    load_state: "not-loaded".into(),
                    active_state: "inactive".into(),
                    sub_state: "dead".into(),
                    unit_file_state: Some(state.clone()),
                    unit_file_path: Some(path.clone()),
                    scope,
                });
        }

        // Las plantillas (`foo@.service`) no son ejecutables por sí mismas.
        let mut list: Vec<UnitStatus> = units
            .into_values()
            .filter(|u| !u.name.ends_with("@.service"))
            .collect();
        list.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(list)
    }

    /// Reloj sincronizado por NTP (`org.freedesktop.timedate1`).
    pub async fn ntp_synchronized(&self) -> AppResult<bool> {
        let proxy = Proxy::new(
            &self.system,
            "org.freedesktop.timedate1",
            "/org/freedesktop/timedate1",
            "org.freedesktop.timedate1",
        )
        .await?;
        Ok(proxy.get_property::<bool>("NTPSynchronized").await?)
    }

    /// Estado actual de una unidad concreta.
    pub async fn unit_status(&self, scope: ServiceScope, unit: &UnitName) -> AppResult<UnitStatus> {
        let manager = self.manager(scope).await?;
        let mut raw: Vec<RawUnit> = manager
            .call("ListUnitsByNames", &(vec![unit.as_str()],))
            .await?;
        let file_state: Option<String> = manager
            .call("GetUnitFileState", &(unit.as_str(),))
            .await
            .ok();
        let first = raw
            .pop()
            .ok_or_else(|| AppError::NotFound(unit.as_str().into()))?;
        Ok(to_status(first, scope, file_state))
    }

    /// Ejecuta la acción. En el bus del sistema polkit pedirá autorización.
    pub async fn perform(
        &self,
        scope: ServiceScope,
        units: &[UnitName],
        action: ServiceAction,
    ) -> AppResult<()> {
        let Some(primary) = units.first() else {
            return Err(AppError::InvalidInput("no se indicó ninguna unidad".into()));
        };
        let manager = self.manager(scope).await?;
        let flags = match scope {
            ServiceScope::System => MethodFlags::ALLOW_INTERACTIVE_AUTH,
            ServiceScope::User => MethodFlags::empty(),
        };
        let names: Vec<&str> = units.iter().map(UnitName::as_str).collect();

        match action {
            ServiceAction::Start => {
                manager
                    .call_with_flags::<_, _, OwnedObjectPath>(
                        "StartUnit",
                        flags,
                        &(primary.as_str(), "replace"),
                    )
                    .await?;
            }
            ServiceAction::Restart => {
                manager
                    .call_with_flags::<_, _, OwnedObjectPath>(
                        "RestartUnit",
                        flags,
                        &(primary.as_str(), "replace"),
                    )
                    .await?;
            }
            ServiceAction::Stop => {
                // Se paran primero las unidades relacionadas (p. ej. docker.socket)
                // para que no vuelvan a activar el servicio por socket.
                for name in names.iter().rev() {
                    match manager
                        .call_with_flags::<_, _, OwnedObjectPath>(
                            "StopUnit",
                            flags,
                            &(*name, "replace"),
                        )
                        .await
                    {
                        Ok(_) => {}
                        Err(zbus::Error::MethodError(err, ..))
                            if err.as_str() == "org.freedesktop.systemd1.NoSuchUnit" => {}
                        Err(err) => return Err(err.into()),
                    }
                }
            }
            ServiceAction::Enable => {
                manager
                    .call_with_flags::<_, _, (bool, Vec<(String, String, String)>)>(
                        "EnableUnitFiles",
                        flags,
                        &(names.clone(), false, false),
                    )
                    .await?;
                manager
                    .call_with_flags::<_, _, ()>("Reload", flags, &())
                    .await?;
            }
            ServiceAction::Disable => {
                manager
                    .call_with_flags::<_, _, Vec<(String, String, String)>>(
                        "DisableUnitFiles",
                        flags,
                        &(names.clone(), false),
                    )
                    .await?;
                manager
                    .call_with_flags::<_, _, ()>("Reload", flags, &())
                    .await?;
            }
        }

        if action.changes_unit_files() {
            unit_files_cache(scope).clear();
        } else {
            self.wait_until_settled(scope, primary).await?;
        }
        Ok(())
    }

    /// Espera a que la unidad salga de los estados transitorios para que la UI
    /// muestre el resultado real y no un "activating" intermedio.
    async fn wait_until_settled(&self, scope: ServiceScope, unit: &UnitName) -> AppResult<()> {
        let deadline = tokio::time::Instant::now() + SETTLE_TIMEOUT;
        loop {
            let status = self.unit_status(scope, unit).await?;
            match status.active_state.as_str() {
                "activating" | "deactivating" | "reloading" | "refreshing" => {}
                "failed" => {
                    return Err(AppError::Systemd(format!(
                        "{} ha fallado ({}). Revisa: journalctl -u {}",
                        unit.as_str(),
                        status.sub_state,
                        unit.as_str()
                    )));
                }
                _ => return Ok(()),
            }
            if tokio::time::Instant::now() >= deadline {
                return Err(AppError::Timeout(format!(
                    "{} sigue en {}",
                    unit.as_str(),
                    status.active_state
                )));
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }
}

fn to_status(raw: RawUnit, scope: ServiceScope, unit_file_state: Option<String>) -> UnitStatus {
    let (name, description, load_state, active_state, sub_state, ..) = raw;
    UnitStatus {
        name,
        description,
        load_state,
        active_state,
        sub_state,
        unit_file_state,
        unit_file_path: None,
        scope,
    }
}

#[cfg(test)]
mod tests {
    use super::UnitName;

    #[test]
    fn accepts_valid_units() {
        for name in [
            "mysql.service",
            "docker.socket",
            "postgresql@16-main.service",
            "dbus-org.freedesktop.Avahi.service",
            r"systemd-fsck@dev-disk-by\x2duuid.service",
        ] {
            assert!(UnitName::parse(name).is_ok(), "{name}");
        }
    }

    #[test]
    fn rejects_invalid_units() {
        for name in [
            "",
            "mysql",
            "a.target",
            "../etc/passwd.service",
            "a b.service",
            "x;rm -rf /.service",
            "*.service",
            "foo..service",
        ] {
            assert!(UnitName::parse(name).is_err(), "{name}");
        }
    }

    /// Con systemd real: la consulta barata de fallidos coincide con la lista
    /// completa, y la segunda lista completa sale de la caché (mismo resultado).
    #[tokio::test]
    #[ignore = "usa el systemd de este equipo"]
    async fn failed_matches_full_list_on_this_machine() {
        use super::{SystemdClient, invalidate_unit_files};
        use crate::domain::service::ServiceScope;
        let client = SystemdClient::connect().await.unwrap();
        for scope in [ServiceScope::System, ServiceScope::User] {
            invalidate_unit_files();
            let full = client.list_services(scope).await.unwrap();
            let mut expected: Vec<String> = full
                .iter()
                .filter(|u| u.active_state == "failed")
                .map(|u| u.name.clone())
                .collect();
            let mut cheap = client.failed_services(scope).await.unwrap();
            expected.sort();
            cheap.sort();
            assert_eq!(cheap, expected, "{scope:?}");
            let again = client.list_services(scope).await.unwrap();
            assert_eq!(again.len(), full.len());
        }
    }
}

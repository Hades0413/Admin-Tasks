//! Centro de actualizaciones: apt, Flatpak, Snap, mise, rustup y firmware en un
//! solo lugar. La consulta no necesita root; para actualizar, apt usa la tarea
//! cerrada del ayudante (`system-update`), Flatpak y Snap piden permiso con
//! polkit, y mise/rustup se actualizan en la cuenta del usuario.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Serialize;

use crate::app::toolchains::{CmdOutput, run_low_priority, run_parseable, run_program};
use crate::domain::apt::{self, FullUpgrade};
use crate::error::{AppError, AppResult};
use crate::helper::TaskReport;

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct UpdateItem {
    pub name: String,
    pub current: Option<String>,
    pub available: String,
    /// Actualización de seguridad (repos -security de apt).
    pub security: bool,
    /// Nombre para mostrar si `name` es un identificador (p. ej. «Proton Mail»).
    pub label: Option<String>,
    /// Aviso sobre esta actualización (p. ej. no se puede instalar sola).
    pub note: Option<String>,
    /// Arquitectura (solo apt), para casar con las simulaciones.
    #[serde(skip)]
    pub arch: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateSource {
    /// apt, flatpak, snap, mise, rustup, firmware, deb
    pub id: &'static str,
    pub name: &'static str,
    pub available: bool,
    pub items: Vec<UpdateItem>,
    /// Error al consultar (sin red, herramienta rota…).
    pub error: Option<String>,
    pub can_update: bool,
    pub needs_auth: bool,
    /// Retenidos que solo aplica la actualización completa (solo apt).
    pub held: Vec<String>,
    /// Lo que esa actualización instalaría y quitaría (solo apt).
    pub full_upgrade: FullUpgrade,
}

fn bin(candidates: &[&str]) -> Option<PathBuf> {
    let home = dirs::home_dir().unwrap_or_default();
    candidates
        .iter()
        .map(|c| match c.strip_prefix("~/") {
            Some(rest) => home.join(rest),
            None => PathBuf::from(c),
        })
        .find(|p| p.is_file())
}

/// Quién pide la comprobación: tú (botón) o la app sola (Inicio, segundo plano).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    /// Todas a la vez y a prioridad normal: estás esperando el resultado.
    Interactive,
    /// Una tras otra y a prioridad baja: Flatpak solo ya usa ~500 MB y ~2 s de
    /// CPU; así el pico es menor y nunca compite con lo que estés haciendo.
    Automatic,
}

async fn output(program: &Path, args: &[&str], secs: u64, mode: Mode) -> Result<String, String> {
    let timeout = Duration::from_secs(secs);
    let result = match mode {
        Mode::Interactive => run_program(program, args, timeout).await,
        // Más margen: a prioridad baja puede tardar más si el equipo está ocupado.
        Mode::Automatic => run_low_priority(program, args, timeout * 2).await,
    };
    outcome(result)
}

/// Como [`output`], pero en inglés y sin recortar: para interpretar apt.
async fn output_parseable(
    program: &Path,
    args: &[&str],
    secs: u64,
    mode: Mode,
) -> Result<String, String> {
    let timeout = Duration::from_secs(secs);
    let low = mode == Mode::Automatic;
    let timeout = if low { timeout * 2 } else { timeout };
    outcome(run_parseable(program, args, timeout, low).await)
}

fn outcome(result: AppResult<CmdOutput>) -> Result<String, String> {
    match result {
        Ok(o) if o.success => Ok(o.output),
        Ok(o) => Err(o.output.lines().last().unwrap_or("error").to_owned()),
        Err(e) => Err(e.to_string()),
    }
}

// ── Parsers (puros, con tests) ──

/// `pkg/noble-updates,noble-security 1.2 amd64 [upgradable from: 1.1]`
fn parse_apt(raw: &str) -> Vec<UpdateItem> {
    raw.lines()
        .filter(|l| l.contains("[upgradable from:") || l.contains("[actualizable desde:"))
        .filter_map(|l| {
            let (name_suite, rest) = l.split_once(' ')?;
            let (name, suite) = name_suite.split_once('/')?;
            let available = rest.split_whitespace().next()?.to_owned();
            let current = l
                .rsplit_once(": ")
                .map(|(_, v)| v.trim_end_matches(']').to_owned());
            Some(UpdateItem {
                name: name.to_owned(),
                current,
                available,
                security: suite.contains("-security"),
                arch: rest
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or_default()
                    .to_owned(),
                ..Default::default()
            })
        })
        .collect()
}

/// Columnas `application\tversion` de `flatpak remote-ls --updates`.
fn parse_flatpak(raw: &str) -> Vec<UpdateItem> {
    raw.lines()
        .filter_map(|l| {
            let mut cols = l.split('\t');
            let name = cols.next()?.trim();
            (!name.is_empty() && name.contains('.')).then(|| UpdateItem {
                name: name.to_owned(),
                current: None,
                available: cols.next().unwrap_or("").trim().to_owned(),
                security: false,
                ..Default::default()
            })
        })
        .collect()
}

/// Tabla de `snap refresh --list` (cabecera + filas «nombre versión rev …»).
fn parse_snap(raw: &str) -> Vec<UpdateItem> {
    raw.lines()
        .skip_while(|l| !l.starts_with("Name") && !l.starts_with("Nombre"))
        .skip(1)
        .filter_map(|l| {
            let mut c = l.split_whitespace();
            Some(UpdateItem {
                name: c.next()?.to_owned(),
                current: None,
                available: c.next()?.to_owned(),
                security: false,
                ..Default::default()
            })
        })
        .collect()
}

/// `mise outdated --json`: `{ "node": { "current": "24.1", "latest": "24.2", … } }`
fn parse_mise(raw: &str) -> Vec<UpdateItem> {
    let Ok(serde_json::Value::Object(map)) = serde_json::from_str::<serde_json::Value>(raw) else {
        return Vec::new();
    };
    map.iter()
        .filter_map(|(tool, v)| {
            let latest = v.get("latest")?.as_str()?.to_owned();
            let current = v.get("current").and_then(|c| c.as_str()).map(str::to_owned);
            (current.as_deref() != Some(latest.as_str())).then(|| UpdateItem {
                name: tool.clone(),
                current,
                available: latest,
                security: false,
                ..Default::default()
            })
        })
        .collect()
}

/// `stable-x86_64-unknown-linux-gnu - Update available : 1.85.0 (…) -> 1.86.0 (…)`
fn parse_rustup(raw: &str) -> Vec<UpdateItem> {
    raw.lines()
        .filter(|l| l.contains("Update available"))
        .filter_map(|l| {
            let (toolchain, rest) = l.split_once(" - ")?;
            let (from, to) = rest.split_once(':')?.1.split_once("->")?;
            Some(UpdateItem {
                name: toolchain.trim().to_owned(),
                current: from.split_whitespace().next().map(str::to_owned),
                available: to.split_whitespace().next()?.to_owned(),
                security: false,
                ..Default::default()
            })
        })
        .collect()
}

/// Como `parse_rustup`, pero sin la línea del propio rustup (cuando lo instala apt).
fn parse_rustup_toolchains(raw: &str) -> Vec<UpdateItem> {
    parse_rustup(raw)
        .into_iter()
        .filter(|i| i.name != "rustup")
        .collect()
}

/// `fwupdmgr get-updates --json`: dispositivos con versiones nuevas.
fn parse_fwupd(raw: &str) -> Vec<UpdateItem> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(raw) else {
        return Vec::new();
    };
    v.get("Devices")
        .and_then(|d| d.as_array())
        .into_iter()
        .flatten()
        .filter_map(|d| {
            let release = d.get("Releases")?.as_array()?.first()?;
            Some(UpdateItem {
                name: d.get("Name")?.as_str()?.to_owned(),
                current: d.get("Version").and_then(|x| x.as_str()).map(str::to_owned),
                available: release.get("Version")?.as_str()?.to_owned(),
                security: false,
                ..Default::default()
            })
        })
        .collect()
}

// ── Consulta ──

fn source(
    id: &'static str,
    name: &'static str,
    can_update: bool,
    needs_auth: bool,
) -> UpdateSource {
    UpdateSource {
        id,
        name,
        available: false,
        items: Vec::new(),
        error: None,
        can_update,
        needs_auth,
        held: Vec::new(),
        full_upgrade: FullUpgrade::default(),
    }
}

/// apt: lo pendiente y, si `upgrade` dejaría algo fuera, lo que exigiría la
/// actualización completa. Las simulaciones no necesitan root.
async fn check_apt(mode: Mode) -> UpdateSource {
    let mut s = source("apt", "Sistema (apt)", true, true);
    let Some(apt_bin) = bin(&["/usr/bin/apt"]) else {
        return s;
    };
    s.available = true;
    match output_parseable(&apt_bin, &["list", "--upgradable"], 60, mode).await {
        Ok(out) => s.items = parse_apt(&out),
        Err(e) => s.error = Some(e),
    }
    if s.items.is_empty() {
        return s;
    }
    if let Some(apt_get) = bin(&["/usr/bin/apt-get"]) {
        match simulate_held(&apt_get, &s.items, mode).await {
            Ok((held, plan)) => (s.held, s.full_upgrade) = (held, plan),
            // Sin este dato la lista sigue valiendo; el ayudante informa al actualizar.
            Err(e) => tracing::warn!(error = %e, "no se pudieron calcular los retenidos"),
        }
    }
    s
}

async fn simulate_held(
    apt_get: &Path,
    items: &[UpdateItem],
    mode: Mode,
) -> Result<(Vec<String>, FullUpgrade), String> {
    let simulate = |command: &'static str| async move {
        let args = ["-s", "-o", "Debug::NoLocking=1", command];
        output_parseable(apt_get, &args, 60, mode).await
    };
    let upgrade = simulate("upgrade").await?;
    let applied: std::collections::HashSet<(&str, &str)> = apt::installs(&upgrade)
        .map(|p| (apt::package_name(p.token), p.arch))
        .collect();
    let upgradable: Vec<(&str, &str)> = items
        .iter()
        .map(|i| (i.name.as_str(), i.arch.as_str()))
        .collect();
    // Si `upgrade` lo aplica todo, no hace falta la segunda simulación.
    if upgradable.iter().all(|k| applied.contains(k)) {
        return Ok(Default::default());
    }
    let full = simulate("full-upgrade").await?;
    Ok(apt::held_back(&upgradable, &upgrade, &full))
}

async fn check(
    mut s: UpdateSource,
    program: Option<PathBuf>,
    args: &[&str],
    secs: u64,
    parse: fn(&str) -> Vec<UpdateItem>,
    mode: Mode,
) -> UpdateSource {
    let Some(p) = program else { return s };
    s.available = true;
    match output(&p, args, secs, mode).await {
        Ok(out) => s.items = parse(&out),
        Err(e) => s.error = Some(e),
    }
    s
}

/// Última comprobación (la usan Inicio y las alertas en segundo plano).
static LAST_CHECK: crate::util::Cached<Vec<UpdateSource>> = crate::util::Cached::new();

/// Solo una comprobación a la vez: si Inicio, Actualizaciones y las alertas la
/// piden juntas, las demás esperan y reutilizan el resultado (antes se lanzaban
/// varias tandas idénticas de apt, flatpak, snap… en paralelo).
static IN_FLIGHT: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Resultado reciente (menos de `max_age`) o una comprobación nueva automática
/// (Inicio y Actualizaciones al abrirse).
pub async fn check_cached(max_age: Duration) -> Vec<UpdateSource> {
    if let Some(v) = LAST_CHECK.get(max_age) {
        return v;
    }
    run_single(Mode::Automatic, max_age).await
}

/// Comprobación nueva pedida con el botón: a prioridad normal.
pub async fn check_all() -> Vec<UpdateSource> {
    run_single(Mode::Interactive, Duration::ZERO).await
}

/// Comprobación nueva de las alertas en segundo plano: a prioridad baja.
pub async fn check_background() -> Vec<UpdateSource> {
    run_single(Mode::Automatic, Duration::ZERO).await
}

async fn run_single(mode: Mode, max_age: Duration) -> Vec<UpdateSource> {
    let waiting_since = std::time::Instant::now();
    let _turn = IN_FLIGHT.lock().await;
    // Si otra terminó mientras se esperaba turno, su resultado es tan nuevo
    // como el que daría repetirla.
    if let Some(v) = LAST_CHECK.get(max_age.max(waiting_since.elapsed())) {
        return v;
    }
    let result = check_all_uncached(mode).await;
    LAST_CHECK.set(result.clone());
    result
}

/// Tras actualizar el sistema por otra vía (helper), olvidar la última comprobación.
pub fn invalidate_cache() {
    LAST_CHECK.clear();
}

async fn check_all_uncached(mode: Mode) -> Vec<UpdateSource> {
    let apt = check_apt(mode);
    let flatpak = check(
        source("flatpak", "Flatpak", true, true),
        bin(&["/usr/bin/flatpak"]),
        &["remote-ls", "--updates", "--columns=application,version"],
        90,
        parse_flatpak,
        mode,
    );
    let snap = async {
        // «All snaps up to date» sale con código 0 pero sin tabla.
        let mut s = source("snap", "Snap", true, true);
        if let Some(p) = bin(&["/usr/bin/snap"]) {
            s.available = true;
            match output(&p, &["refresh", "--list"], 60, mode).await {
                Ok(out) => s.items = parse_snap(&out),
                Err(e) if e.contains("up to date") || e.contains("al día") => {}
                Err(e) => s.error = Some(e),
            }
        }
        s
    };
    let mise = check(
        source("mise", "Lenguajes (mise)", true, false),
        bin(&["/usr/bin/mise", "~/.local/bin/mise"]),
        &["outdated", "--json"],
        90,
        parse_mise,
        mode,
    );
    let rustup_bin = bin(&["~/.cargo/bin/rustup", "/usr/bin/rustup"]);
    // El rustup de Ubuntu (apt) tiene desactivado «rustup self update»: se actualiza
    // con el sistema. Mostrarlo aquí dejaba un pendiente que «Actualizar» nunca quita.
    let distro_rustup = rustup_bin
        .as_deref()
        .is_some_and(|p| !p.starts_with(dirs::home_dir().unwrap_or_default()));
    let rustup = check(
        source("rustup", "Rust (rustup)", true, false),
        rustup_bin,
        &["check"],
        60,
        if distro_rustup {
            parse_rustup_toolchains
        } else {
            parse_rustup
        },
        mode,
    );
    let firmware = check(
        source("firmware", "Firmware (fwupd)", false, true),
        bin(&["/usr/bin/fwupdmgr"]),
        &["get-updates", "--json", "--no-unreported-check"],
        60,
        parse_fwupd,
        mode,
    );
    // Apps instaladas con un .deb suelto: solo consultas por HTTPS, sin procesos pesados.
    let deb = crate::app::deb_updates::check();
    let (a, f, s, m, r, fw, d) = match mode {
        Mode::Interactive => tokio::join!(apt, flatpak, snap, mise, rustup, firmware, deb),
        // Los futuros no hacen nada hasta que se esperan: así van de uno en uno.
        Mode::Automatic => (
            apt.await,
            flatpak.await,
            snap.await,
            mise.await,
            rustup.await,
            firmware.await,
            deb.await,
        ),
    };
    vec![a, f, s, m, r, fw, d]
        .into_iter()
        .filter(|s| s.available)
        .collect()
}

// ── Actualizar (las que no usan el ayudante root) ──

fn report(task: &str, out: crate::app::toolchains::CmdOutput, ok_msg: &str) -> TaskReport {
    TaskReport {
        task: task.to_owned(),
        ok: out.success,
        message: if out.success {
            ok_msg.to_owned()
        } else {
            format!("{task}: la actualización falló")
        },
        freed_bytes: 0,
        kept_back: 0,
        output: out.output,
    }
}

/// apt se actualiza con la tarea `system-update` del ayudante (pestaña Mantenimiento).
pub async fn update(id: &str) -> AppResult<TaskReport> {
    // Lo pendiente cambia: la próxima consulta debe ser nueva.
    LAST_CHECK.clear();
    let long = Duration::from_secs(30 * 60);
    let (program, args, msg): (Option<PathBuf>, &[&str], &str) = match id {
        "flatpak" => (
            bin(&["/usr/bin/flatpak"]),
            &["update", "-y", "--noninteractive"],
            "Flatpak actualizado",
        ),
        "snap" => (bin(&["/usr/bin/snap"]), &["refresh"], "Snaps actualizados"),
        "mise" => (
            bin(&["/usr/bin/mise", "~/.local/bin/mise"]),
            &["upgrade", "--yes"],
            "Lenguajes actualizados (dentro de su versión fijada)",
        ),
        "rustup" => (
            bin(&["~/.cargo/bin/rustup", "/usr/bin/rustup"]),
            &["update"],
            "Rust actualizado",
        ),
        other => {
            return Err(AppError::InvalidInput(format!(
                "origen no actualizable desde aquí: {other}"
            )));
        }
    };
    let program = program.ok_or_else(|| AppError::NotFound(id.to_owned()))?;
    Ok(report(id, run_program(&program, args, long).await?, msg))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apt_lines() {
        let raw = "Listando... Hecho\nopenssl/noble-updates,noble-security 3.0.13-0ubuntu3.6 amd64 [upgradable from: 3.0.13-0ubuntu3.5]\nvim/noble-updates 2:9.1 amd64 [upgradable from: 2:9.0]\n";
        let v = parse_apt(raw);
        assert_eq!(v.len(), 2);
        assert_eq!(
            (v[0].name.as_str(), v[0].security, v[0].current.as_deref()),
            ("openssl", true, Some("3.0.13-0ubuntu3.5"))
        );
        assert!(!v[1].security);
        assert_eq!(v[0].arch, "amd64");
    }

    #[test]
    fn other_parsers() {
        assert_eq!(
            parse_flatpak(
                "com.discordapp.Discord\t0.0.80\norg.freedesktop.Platform.GL.nvidia-595\t\n"
            )
            .len(),
            2
        );
        assert_eq!(parse_snap("Name     Version  Rev   Size   Publisher  Notes\nfirefox  161.0-1  9269  300MB  mozilla**  -\n")[0].name, "firefox");
        assert!(parse_snap("").is_empty());
        let m = parse_mise(
            r#"{"node":{"requested":"24","current":"24.1.0","latest":"24.2.0"},"java":{"current":"21","latest":"21"}}"#,
        );
        assert_eq!((m.len(), m[0].available.as_str()), (1, "24.2.0"));
        let r = parse_rustup(
            "stable-x86_64-unknown-linux-gnu - Update available : 1.85.0 (a 2025) -> 1.86.0 (b 2025)\nrustup - Up to date : 1.28\n",
        );
        assert_eq!((r.len(), r[0].available.as_str()), (1, "1.86.0"));
        let distro = "stable-x86_64-unknown-linux-gnu - Up to date : 1.100.1\nrustup - Update available : 1.26.0 -> 1.29.4\n";
        assert_eq!(parse_rustup(distro).len(), 1);
        assert!(parse_rustup_toolchains(distro).is_empty());
        let f = parse_fwupd(
            r#"{"Devices":[{"Name":"SSD","Version":"1.0","Releases":[{"Version":"1.1"}]},{"Name":"CPU"}]}"#,
        );
        assert_eq!((f.len(), f[0].available.as_str()), (1, "1.1"));
    }
}

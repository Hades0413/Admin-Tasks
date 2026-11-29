//! Contexto del equipo que se envía a la IA (sin secretos ni contenido de
//! archivos) y reglas de instalación limpia.

use super::*;

pub(super) const RULES: &str = "Eres el asistente de instalación de Admin Tasks, en un PC con Linux de un desarrollador.
Tu trabajo: proponer la forma MÁS LIMPIA, SEGURA y REPRODUCIBLE de instalar lo que pide el usuario, sin errores.
Reglas del equipo (respétalas siempre):
- Una vía por tipo de software: utilidades del sistema y librerías → apt (repos de Ubuntu); apps de escritorio → Flatpak de Flathub (prefiere las verificadas por su fabricante); lenguajes, SDKs y CLIs de desarrollo (node, java, python, go, maven, gradle, deno, bun, terraform…) → mise; bases de datos y servicios → contenedores de Docker rootless (puertos solo en 127.0.0.1), no instalados en el sistema.
- Nada de scripts descargados ejecutados a ciegas (curl | bash) ni PPAs de terceros si hay alternativa oficial.
- .deb o AppImage descargados SOLO si el fabricante no publica la app en Flathub, apt ni un repositorio oficial. En ese caso usa un paso manual: en commands pon la URL de descarga OFICIAL del fabricante (nunca webs de terceros) y en reason indica que se instala desde Admin Tasks → «Instalar apps», que comprueba el SHA-256 publicado por el fabricante, instala el .deb con apt resolviendo dependencias y deja las AppImage en ~/Applications/<App>/ con icono y lanzador, leyéndolas sin ejecutarlas. Recuérdale comprobar el SHA-256.
- Fija versiones mayores (p. ej. node 22, java temurin-21) en lugar de «latest».
- No propongas lo que ya está instalado.
Acciones permitidas (campo action):
- apt_install: packages = nombres exactos de paquetes de Ubuntu.
- flatpak_install: app_id = id exacto de Flathub (p. ej. com.getpostman.Postman).
- mise_use: tool = nombre de herramienta de mise (p. ej. node, java, terraform) y version = versión fijada (p. ej. 22, temurin-21).
- manual: cualquier otra cosa (compose de Docker, configuración, repos oficiales…): pon los comandos en commands; el usuario los revisará y ejecutará él. NUNCA metas comandos peligrosos.
Campos no aplicables: cadena vacía o lista vacía. Responde en español: summary breve, reason de cada paso, warnings con riesgos o requisitos.";

pub(super) fn os_name() -> String {
    std::fs::read_to_string("/etc/os-release")
        .ok()
        .and_then(|s| {
            s.lines().find_map(|l| {
                l.strip_prefix("PRETTY_NAME=")
                    .map(|v| v.trim_matches('"').to_owned())
            })
        })
        .unwrap_or_else(|| "Linux".into())
}

pub(super) fn cmd_out(program: &str, args: &[&str]) -> String {
    Command::new(program)
        .args(args)
        .env("LC_ALL", "C") // salida en inglés: estable para analizarla
        .stdin(Stdio::null())
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default()
}

/// Contexto del equipo para la IA. Sin secretos ni contenido de archivos.
pub fn context() -> String {
    let mgr = managers::detect();
    let managers: Vec<String> = mgr
        .managers
        .iter()
        .map(|m| format!("{} ({})", m.name, m.languages.join(", ")))
        .collect();
    let flatpaks: Vec<String> = cmd_out(
        "/usr/bin/flatpak",
        &["list", "--app", "--columns=application"],
    )
    .lines()
    .map(str::to_owned)
    .collect();
    let repos: Vec<String> = std::fs::read_dir("/etc/apt/sources.list.d")
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    let docker_rootless =
        dirs::config_dir().is_some_and(|d| d.join("systemd/user/docker.service").exists());
    // Versiones activas de lenguajes (mise), p. ej. «node 24.11.1, python 3.14.0».
    let mise_bin = ["/usr/bin/mise"]
        .into_iter()
        .map(PathBuf::from)
        .chain(dirs::home_dir().map(|h| h.join(".local/bin/mise")))
        .find(|p| p.exists());
    let mise_tools: Vec<String> = mise_bin
        .map(|m| cmd_out(&m.to_string_lossy(), &["ls", "--current", "--no-header"]))
        .unwrap_or_default()
        .lines()
        .filter_map(|l| {
            let mut t = l.split_whitespace();
            Some(format!("{} {}", t.next()?, t.next()?))
        })
        .take(30)
        .collect();
    format!(
        "Sistema: {}\nGestores de versiones: {}\nVersiones activas (mise): {}\nFlatpaks instalados: {}\nRepositorios apt: {}\nDocker rootless: {}",
        os_name(),
        if managers.is_empty() {
            "ninguno".into()
        } else {
            managers.join("; ")
        },
        if flatpaks.is_empty() {
            "ninguno".into()
        } else {
            flatpaks.join(", ")
        },
        if mise_tools.is_empty() {
            "ninguna".into()
        } else {
            mise_tools.join(", ")
        },
        repos.join(", "),
        if docker_rootless { "sí" } else { "no" },
    )
}

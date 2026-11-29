//! Node.js, Java y Python gestionados con mise.
//!
//! La versión global activa es la **primera** de la lista de cada herramienta en
//! la configuración global de mise (`~/.config/mise/config.toml`). «Usar» la pone
//! primera con `mise use -g`, conservando las demás, así que el cambio se aplica
//! al instante: mise relee la configuración en cada comando de la terminal y los
//! *shims* hacen lo mismo para las apps gráficas.
//!
//! La detección lee el disco y la configuración directamente (sin lanzar mise);
//! las acciones ejecutan el binario de mise con argumentos fijos, sin shell.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::common::{dir_size, file_name, home, run, subdirs, validate_version};
use super::{ToolAction, Toolchain, ToolchainInfo, VersionInfo, java, node, ok, unsupported};
use crate::error::{AppError, AppResult};
use crate::helper::TaskReport;

/// Herramientas que esta tarjeta gestiona (lista cerrada).
pub const MANAGED: &[&str] = &["node", "java", "python", "dotnet"];

pub struct MiseTool(pub &'static str);

/// Binario de mise (repositorio apt o instalador en ~/.local/bin).
pub fn binary() -> Option<PathBuf> {
    [
        PathBuf::from("/usr/bin/mise"),
        home().join(".local/bin/mise"),
        PathBuf::from("/usr/local/bin/mise"),
    ]
    .into_iter()
    .find(|p| p.is_file())
}

fn data_dir() -> PathBuf {
    std::env::var_os("MISE_DATA_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| home().join(".local/share/mise"))
}

fn global_config() -> PathBuf {
    std::env::var_os("MISE_GLOBAL_CONFIG_FILE")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            dirs::config_dir()
                .unwrap_or_else(|| home().join(".config"))
                .join("mise/config.toml")
        })
}

fn installs_root(tool: &str) -> PathBuf {
    data_dir().join("installs").join(tool)
}

/// Versiones pedidas en la configuración global, en orden (la primera es la activa).
fn requested(tool: &str) -> Vec<String> {
    fs::read_to_string(global_config())
        .map(|raw| parse_requested(&raw, tool))
        .unwrap_or_default()
}

fn parse_requested(raw: &str, tool: &str) -> Vec<String> {
    let Ok(table) = toml::from_str::<toml::Table>(raw) else {
        return Vec::new();
    };
    let one = |v: &toml::Value| -> Option<String> {
        match v {
            toml::Value::String(s) => Some(s.clone()),
            toml::Value::Table(t) => t.get("version")?.as_str().map(str::to_owned),
            _ => None,
        }
    };
    match table.get("tools").and_then(|t| t.get(tool)) {
        Some(toml::Value::Array(items)) => items.iter().filter_map(one).collect(),
        Some(v) => one(v).into_iter().collect(),
        None => Vec::new(),
    }
}

/// ¿Gestiona mise esta herramienta en este equipo?
pub fn manages(tool: &str) -> bool {
    MANAGED.contains(&tool)
        && binary().is_some()
        && (!requested(tool).is_empty() || installs_root(tool).is_dir())
}

/// Lista nueva con `target` primero y el resto en su orden original.
fn promote(list: &[String], target: &str) -> Vec<String> {
    std::iter::once(target.to_owned())
        .chain(list.iter().filter(|v| *v != target).cloned())
        .collect()
}

struct Installed {
    /// Nombre real del directorio (versión exacta, p. ej. `24.22.3`).
    exact: String,
    path: PathBuf,
    /// Versión pedida en la configuración que apunta aquí (p. ej. `24`).
    alias: Option<String>,
}

impl Installed {
    /// Identificador que viaja al frontend: el alias si existe, si no la versión exacta.
    fn id(&self) -> &str {
        self.alias.as_deref().unwrap_or(&self.exact)
    }
}

/// .NET: mise guarda todos los SDK en una carpeta compartida (`dotnet-root`) y
/// crea un enlace por versión (`10.0.404 → dotnet-root`, `10 → ./10.0.404`).
fn installed_dotnet(req: &[String]) -> Vec<Installed> {
    let root = installs_root("dotnet");
    let sdk = data_dir().join("dotnet-root/sdk");
    let target_of = |alias: &str| fs::read_link(root.join(alias)).ok().map(|p| file_name(&p));
    let is_exact = |n: &str| {
        n.split('.').count() == 3
            && n.split('.')
                .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
    };
    let mut out: Vec<Installed> = fs::read_dir(&root)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| file_name(&e.path()))
        .filter(|n| is_exact(n))
        .map(|exact| Installed {
            alias: req
                .iter()
                .find(|a| target_of(a).as_deref() == Some(exact.as_str()))
                .cloned(),
            path: sdk.join(&exact),
            exact,
        })
        .collect();
    out.sort_by_key(|i| {
        i.alias
            .as_ref()
            .and_then(|a| req.iter().position(|r| r == a))
            .unwrap_or(usize::MAX)
    });
    out
}

/// Fin de soporte de .NET (pares: LTS de 3 años; impares: 2 años).
fn dotnet_eol(major: u32) -> Option<String> {
    match major {
        ..=7 => Some("sin soporte".into()),
        8 | 9 => Some("sin soporte desde noviembre de 2026".into()),
        _ => None,
    }
}

fn installed(tool: &str, req: &[String]) -> Vec<Installed> {
    if tool == "dotnet" {
        return installed_dotnet(req);
    }
    let root = installs_root(tool);
    // mise crea enlaces `<pedida>` → `<exacta>` (p. ej. 24 → 24.22.3).
    let resolve = |alias: &str| fs::canonicalize(root.join(alias)).ok();
    let aliases: Vec<(String, PathBuf)> = req
        .iter()
        .filter_map(|a| resolve(a).map(|p| (a.clone(), p)))
        .collect();
    let mut out: Vec<Installed> = subdirs(&root)
        .into_iter()
        .filter(|d| {
            !file_name(d).starts_with('.')
                && !fs::symlink_metadata(d).is_ok_and(|m| m.file_type().is_symlink())
        })
        .filter_map(|d| {
            let canon = fs::canonicalize(&d).ok()?;
            let alias = aliases
                .iter()
                .find(|(_, p)| *p == canon)
                .map(|(a, _)| a.clone());
            Some(Installed {
                exact: file_name(&d),
                path: canon,
                alias,
            })
        })
        .collect();
    // Primero las de la configuración (en su orden), luego el resto.
    out.sort_by_key(|i| {
        i.alias
            .as_ref()
            .and_then(|a| req.iter().position(|r| r == a))
            .unwrap_or(usize::MAX)
    });
    out
}

fn tool_name(tool: &str) -> &'static str {
    match tool {
        "node" => "Node.js",
        "java" => "Java (JDK)",
        "dotnet" => ".NET (SDK)",
        _ => "Python",
    }
}

fn label(tool: &str, exact: &str) -> String {
    match tool {
        "node" => format!("Node {}", major_of(exact)),
        "java" => format!("Java {}", java_major(exact)),
        "dotnet" => format!(".NET {}", major_of(exact)),
        _ => {
            let mm: Vec<&str> = exact.split('.').take(2).collect();
            format!("Python {}", mm.join("."))
        }
    }
}

fn major_of(v: &str) -> u32 {
    v.trim_start_matches('v')
        .split('.')
        .next()
        .and_then(|p| p.parse().ok())
        .unwrap_or(0)
}

/// `temurin-17.0.21.1+2` → 17, `21.0.5` → 21.
fn java_major(v: &str) -> u32 {
    let numeric = v.rsplit_once('-').map_or(v, |(_, n)| n);
    java::major(numeric)
}

fn suggestions(tool: &str) -> (&'static str, Vec<&'static str>) {
    match tool {
        "node" => ("24, 22, lts", vec!["lts", "24", "22", "20"]),
        "java" => (
            "temurin-21, temurin-17",
            vec![
                "temurin-25",
                "temurin-21",
                "temurin-17",
                "temurin-11",
                "temurin-8",
            ],
        ),
        "dotnet" => ("10, 9", vec!["10", "11", "9", "8"]),
        _ => ("3.15, 3.14", vec!["3.15", "3.14", "3.13", "3.12"]),
    }
}

impl Toolchain for MiseTool {
    fn detect(&self) -> Option<ToolchainInfo> {
        let tool = self.0;
        if !manages(tool) {
            return None;
        }
        let req = requested(tool);
        let list = installed(tool, &req);
        let current = req.first().cloned();
        let versions: Vec<VersionInfo> = list
            .iter()
            .map(|i| {
                let is_current = current.is_some() && i.alias == current;
                let (is_lts, eol) = match tool {
                    "node" => {
                        let m = major_of(&i.exact);
                        (node::LTS.contains(&m), node::eol(m))
                    }
                    "java" => (java::LTS.contains(&java_major(&i.exact)), None),
                    "dotnet" => {
                        let m = major_of(&i.exact);
                        (m.is_multiple_of(2), dotnet_eol(m))
                    }
                    _ => (false, None),
                };
                VersionInfo {
                    id: i.id().to_owned(),
                    label: label(tool, &i.exact),
                    version: i.exact.clone(),
                    path: i.path.display().to_string(),
                    size_bytes: Some(dir_size(&i.path)),
                    is_current,
                    is_lts,
                    eol,
                    extra: vec![if i.alias.is_some() {
                        "En tu configuración global".into()
                    } else {
                        "Instalada, fuera de la configuración".into()
                    }],
                    // Los SDK de .NET comparten carpeta: quitarlos va por mise.
                    removable: !is_current && tool != "dotnet",
                    can_wipe: false,
                }
            })
            .collect();
        let (placeholder, sugg) = suggestions(tool);
        let mut notes = vec![
            "El cambio se aplica al instante, también en las terminales abiertas.".to_owned(),
            "Un proyecto con mise.toml, .nvmrc, .python-version o .java-version usa su propia versión al entrar en su carpeta.".to_owned(),
        ];
        if tool == "dotnet" {
            notes.push("Un proyecto fija su SDK con global.json (también lo respeta mise).".into());
            notes.push(
                "Los SDK comparten carpeta (~/.local/share/mise/dotnet-root): para quitar uno usa «mise uninstall dotnet@versión».".into(),
            );
        }
        if tool == "python" {
            notes
                .push("El python3 del sistema (/usr/bin) no se toca: Ubuntu depende de él.".into());
        }
        Some(ToolchainInfo {
            id: tool,
            name: tool_name(tool),
            manager: "mise".into(),
            current: versions
                .iter()
                .find(|v| v.is_current)
                .map(|v| v.label.clone()),
            versions,
            can_switch: true,
            switch_needs_new_shell: false,
            can_install: true,
            install_placeholder: Some(placeholder),
            install_suggestions: sugg,
            can_update: true,
            notes,
            ..Default::default()
        })
    }
}

async fn mise(args: &[String], timeout: Duration) -> AppResult<super::common::CmdOutput> {
    let bin = binary().ok_or_else(|| AppError::NotFound("mise no está instalado".into()))?;
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    run(&bin, &refs, timeout).await
}

/// `mise use -g tool@a tool@b …`: fija la lista global completa en ese orden.
async fn set_global(tool: &str, list: &[String]) -> AppResult<super::common::CmdOutput> {
    let mut args = vec!["use".to_owned(), "--global".to_owned(), "--yes".to_owned()];
    args.extend(list.iter().map(|v| format!("{tool}@{v}")));
    mise(&args, Duration::from_secs(20 * 60)).await
}

fn report(tool: &str, out: super::common::CmdOutput, ok_msg: String) -> TaskReport {
    let mut r = ok(
        tool,
        if out.success {
            ok_msg
        } else {
            "mise devolvió un error".into()
        },
    );
    r.ok = out.success;
    r.output = out.output;
    r
}

pub async fn perform(tool: &str, action: ToolAction, target: &str) -> AppResult<TaskReport> {
    if !MANAGED.contains(&tool) {
        return Err(AppError::InvalidInput(format!(
            "herramienta no gestionada: {tool}"
        )));
    }
    let req = requested(tool);
    let list = installed(tool, &req);
    let find = |t: &str| list.iter().find(|i| i.id() == t || i.exact == t);
    match action {
        ToolAction::Use => {
            validate_version(target)?;
            let i = find(target)
                .ok_or_else(|| AppError::NotFound(format!("{tool} {target} no está instalado")))?;
            let name = label(tool, &i.exact);
            let out = set_global(tool, &promote(&req, i.id())).await?;
            Ok(report(
                tool,
                out,
                format!("{name} es ahora la versión global"),
            ))
        }
        ToolAction::Install => {
            validate_version(target)?;
            if req.iter().any(|r| r == target) {
                return Err(AppError::InvalidInput(format!(
                    "{tool}@{target} ya está en tu configuración"
                )));
            }
            let mut next = req.clone();
            next.push(target.to_owned());
            let out = set_global(tool, &next).await?;
            Ok(report(
                tool,
                out,
                format!(
                    "{} {target} instalado (la versión activa no cambia)",
                    tool_name(tool)
                ),
            ))
        }
        ToolAction::Uninstall if tool == "dotnet" => Err(AppError::InvalidInput(
            "los SDK de .NET comparten carpeta: quítalo con «mise uninstall dotnet@versión»".into(),
        )),
        ToolAction::Uninstall => {
            validate_version(target)?;
            let i = find(target).ok_or_else(|| AppError::NotFound(target.to_owned()))?;
            if i.alias.is_some() && i.alias == req.first().cloned() {
                return Err(AppError::InvalidInput(
                    "no puedes borrar la versión activa; elige otra antes".into(),
                ));
            }
            let freed = dir_size(&i.path);
            if let Some(alias) = &i.alias {
                let next: Vec<String> = req.iter().filter(|r| *r != alias).cloned().collect();
                let out = set_global(tool, &next).await?;
                if !out.success {
                    return Ok(report(tool, out, String::new()));
                }
            }
            let out = mise(
                &["uninstall".to_owned(), format!("{tool}@{}", i.exact)],
                Duration::from_secs(120),
            )
            .await?;
            let mut r = report(tool, out, format!("{} eliminado", label(tool, &i.exact)));
            if r.ok {
                r.freed_bytes = freed;
            }
            Ok(r)
        }
        ToolAction::Update => {
            // Actualiza dentro de lo pedido (24 → último 24.x); nunca salta de versión mayor.
            let out = mise(
                &["upgrade".to_owned(), "--yes".to_owned(), tool.to_owned()],
                Duration::from_secs(20 * 60),
            )
            .await?;
            Ok(report(
                tool,
                out,
                format!("{} actualizado", tool_name(tool)),
            ))
        }
        a => Err(unsupported(tool, a)),
    }
}

/// Raíz de instalaciones de una herramienta (para que otras tarjetas la excluyan).
pub fn is_managed_install_dir(dir: &Path) -> bool {
    MANAGED.iter().any(|t| file_name(dir) == *t) && manages(&file_name(dir))
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONFIG: &str = r#"
[tools]
node = ["24", "22"]
java = ["temurin-17", "temurin-21"]
python = "3.15"
go = { version = "1.24" }
"#;

    #[test]
    fn reads_requested_versions_in_order() {
        assert_eq!(parse_requested(CONFIG, "node"), ["24", "22"]);
        assert_eq!(
            parse_requested(CONFIG, "java"),
            ["temurin-17", "temurin-21"]
        );
        assert_eq!(parse_requested(CONFIG, "python"), ["3.15"]);
        assert_eq!(parse_requested(CONFIG, "go"), ["1.24"]);
        assert!(parse_requested(CONFIG, "ruby").is_empty());
        assert!(parse_requested("no es toml [", "node").is_empty());
    }

    #[test]
    fn promote_keeps_the_rest_in_order() {
        let l: Vec<String> = ["24", "22", "20"].map(String::from).to_vec();
        assert_eq!(promote(&l, "22"), ["22", "24", "20"]);
        assert_eq!(promote(&l, "24"), ["24", "22", "20"]);
        assert_eq!(promote(&l, "18"), ["18", "24", "22", "20"]);
    }

    #[test]
    #[ignore = "lee el mise real del equipo: cargo test -- --ignored --nocapture"]
    fn detects_this_machine() {
        for tool in MANAGED {
            let info = MiseTool(tool)
                .detect()
                .expect("mise debería gestionar la herramienta");
            println!("{} · activa: {:?}", info.name, info.current);
            for v in &info.versions {
                println!(
                    "  {:<12} id={:<12} {} {}",
                    v.label,
                    v.id,
                    v.version,
                    if v.is_current { "← activa" } else { "" }
                );
            }
        }
    }

    #[test]
    fn labels() {
        assert_eq!(label("node", "24.22.3"), "Node 24");
        assert_eq!(label("java", "temurin-17.0.21.1+2"), "Java 17");
        assert_eq!(label("java", "temurin-25.0.5.1+2.0.LTS"), "Java 25");
        assert_eq!(label("python", "3.15.2"), "Python 3.15");
    }
}

#[cfg(test)]
mod dotnet_real {
    #[test]
    #[ignore = "lee los SDK de .NET instalados: cargo test dotnet_real -- --ignored --nocapture"]
    fn lists_dotnet() {
        use super::super::Toolchain;
        if let Some(info) = super::MiseTool("dotnet").detect() {
            println!("{} · actual: {:?}", info.name, info.current);
            for v in info.versions {
                println!(
                    "  {} ({}) lts={} eol={:?} quitar={} {}",
                    v.label, v.version, v.is_lts, v.eol, v.removable, v.path
                );
            }
        }
    }
}

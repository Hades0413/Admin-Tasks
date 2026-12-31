//! Proyectos de desarrollo: busca repositorios (y carpetas con manifiesto) en las
//! carpetas configuradas y muestra, para cada uno, su estado git, las versiones
//! de lenguaje que pide y los artefactos regenerables (node_modules, target…).
//!
//! Solo se consideran artefactos las carpetas que corresponden al tipo de
//! proyecto (p. ej. `target` solo si hay Cargo.toml o pom.xml), para no borrar
//! nunca una carpeta del usuario que casualmente se llame igual.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime};

use serde::Serialize;

use crate::app::settings::Settings;
use crate::app::toolchains::{self, ToolAction, run_program};
use crate::error::{AppError, AppResult};
use crate::helper::TaskReport;

/// Archivos que identifican una carpeta como proyecto aunque no tenga git.
const MANIFESTS: &[&str] = &[
    "package.json",
    "Cargo.toml",
    "pyproject.toml",
    "pom.xml",
    "build.gradle",
    "build.gradle.kts",
    "composer.json",
    "go.mod",
    "pubspec.yaml",
    "mise.toml",
    ".tool-versions",
];

/// (carpeta, archivos que la justifican: basta uno).
const ARTIFACTS: &[(&str, &[&str])] = &[
    ("node_modules", &["package.json"]),
    ("target", &["Cargo.toml", "pom.xml"]),
    (
        ".venv",
        &["pyproject.toml", "requirements.txt", "setup.py", "Pipfile"],
    ),
    (
        "venv",
        &["pyproject.toml", "requirements.txt", "setup.py", "Pipfile"],
    ),
    (
        "build",
        &[
            "build.gradle",
            "build.gradle.kts",
            "CMakeLists.txt",
            "pubspec.yaml",
        ],
    ),
    (
        ".gradle",
        &[
            "build.gradle",
            "build.gradle.kts",
            "settings.gradle",
            "settings.gradle.kts",
        ],
    ),
    (".dart_tool", &["pubspec.yaml"]),
    (".next", &["package.json"]),
    (".nuxt", &["package.json"]),
    (".angular", &["angular.json"]),
    (".svelte-kit", &["package.json"]),
    (".turbo", &["package.json"]),
    (".parcel-cache", &["package.json"]),
    ("vendor", &["composer.json"]),
];

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitInfo {
    pub branch: String,
    pub changed_files: usize,
    pub ahead: u32,
    pub behind: u32,
    pub last_commit: Option<u64>,
    /// El repositorio existe pero git no puede leerlo (objetos vacíos tras un apagón…).
    pub broken: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct VersionReq {
    /// node, python, java, rust, go…
    pub tool: String,
    pub requested: String,
    /// Archivo donde se pide.
    pub source: String,
    /// `None` si no se puede saber (p. ej. ">=18" o "lts").
    pub installed: Option<bool>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Artifact {
    pub name: String,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectInfo {
    pub name: String,
    pub path: String,
    pub git: Option<GitInfo>,
    pub requirements: Vec<VersionReq>,
    pub artifacts: Vec<Artifact>,
    /// Última modificación (último commit o, sin git, la carpeta).
    pub last_activity: Option<u64>,
}

// ── Búsqueda ─────────────────────────────────────────────────────────────────

fn is_project(dir: &Path) -> bool {
    dir.join(".git").exists() || MANIFESTS.iter().any(|m| dir.join(m).is_file())
}

fn find_projects(dir: &Path, depth: usize, skip: &BTreeSet<String>, out: &mut Vec<PathBuf>) {
    if is_project(dir) {
        out.push(dir.to_path_buf());
        return; // no se entra en un proyecto (monorepos: se ve como uno)
    }
    if depth == 0 {
        return;
    }
    for e in fs::read_dir(dir).into_iter().flatten().flatten() {
        let Ok(ft) = e.file_type() else { continue };
        if !ft.is_dir() {
            continue; // ni archivos ni enlaces simbólicos
        }
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') || skip.contains(&name) {
            continue;
        }
        find_projects(&e.path(), depth - 1, skip, out);
    }
}

pub fn project_paths(settings: &Settings) -> Vec<PathBuf> {
    let home = dirs::home_dir().unwrap_or_default();
    let skip: BTreeSet<String> = settings.skip_dirs.iter().cloned().collect();
    let mut out = Vec::new();
    for root in settings.resolved_project_roots(&home) {
        find_projects(&root, settings.project_scan_depth, &skip, &mut out);
    }
    out.sort();
    out.dedup();
    out
}

// ── Git ──────────────────────────────────────────────────────────────────────

fn git(dir: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("/usr/bin/git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_OPTIONAL_LOCKS", "0") // no tocar el índice del repositorio
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

fn parse_git_status(raw: &str) -> (String, usize, u32, u32) {
    let mut branch = String::from("?");
    let (mut ahead, mut behind, mut changed) = (0, 0, 0);
    for line in raw.lines() {
        if let Some(b) = line.strip_prefix("# branch.head ") {
            branch = b.to_owned();
        } else if let Some(ab) = line.strip_prefix("# branch.ab ") {
            for part in ab.split_whitespace() {
                if let Some(n) = part.strip_prefix('+') {
                    ahead = n.parse().unwrap_or(0);
                } else if let Some(n) = part.strip_prefix('-') {
                    behind = n.parse().unwrap_or(0);
                }
            }
        } else if !line.starts_with('#') && !line.is_empty() {
            changed += 1;
        }
    }
    (branch, changed, ahead, behind)
}

fn git_info(dir: &Path) -> Option<GitInfo> {
    if !dir.join(".git").exists() {
        return None;
    }
    let status = match git_checked(dir, &["status", "--porcelain=v2", "--branch"]) {
        Ok(s) => s,
        Err(e) => {
            return Some(GitInfo {
                branch: "?".into(),
                changed_files: 0,
                ahead: 0,
                behind: 0,
                last_commit: None,
                broken: Some(e),
            });
        }
    };
    let (branch, changed_files, ahead, behind) = parse_git_status(&status);
    let last_commit = git(dir, &["log", "-1", "--format=%ct"]).and_then(|s| s.trim().parse().ok());
    Some(GitInfo {
        branch,
        changed_files,
        ahead,
        behind,
        last_commit,
        broken: None,
    })
}

/// Como `git`, pero devuelve la primera línea del error (para avisar de repos dañados).
fn git_checked(dir: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new("/usr/bin/git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
    }
    let err = String::from_utf8_lossy(&out.stderr);
    Err(err
        .lines()
        .rfind(|l| l.starts_with("fatal:") || l.starts_with("error:"))
        .or_else(|| err.lines().next())
        .unwrap_or("git no pudo leer el repositorio")
        .trim()
        .to_owned())
}

// ── Versiones pedidas ────────────────────────────────────────────────────────

fn first_line(path: &Path) -> Option<String> {
    fs::read_to_string(path)
        .ok()?
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.starts_with('#'))
        .map(str::to_owned)
}

fn req(tool: &str, requested: &str, source: &str) -> VersionReq {
    VersionReq {
        tool: tool.to_owned(),
        requested: requested.trim().trim_matches('"').to_owned(),
        source: source.to_owned(),
        installed: None,
    }
}

/// Lee todos los archivos de versión conocidos de un proyecto.
pub fn parse_requirements(dir: &Path) -> Vec<VersionReq> {
    let mut out: Vec<VersionReq> = Vec::new();
    let mut add = |r: VersionReq| {
        if !r.requested.is_empty() && !out.iter().any(|x| x.tool == r.tool) {
            out.push(r);
        }
    };
    // Herramientas multi-lenguaje primero (son las que mandan con mise/asdf)
    if let Ok(raw) = fs::read_to_string(dir.join("mise.toml"))
        .or_else(|_| fs::read_to_string(dir.join(".mise.toml")))
        && let Ok(t) = toml::from_str::<toml::Table>(&raw)
        && let Some(tools) = t.get("tools").and_then(|v| v.as_table())
    {
        for (tool, v) in tools {
            let ver = match v {
                toml::Value::String(s) => Some(s.clone()),
                toml::Value::Array(a) => a.first().and_then(|x| x.as_str()).map(str::to_owned),
                toml::Value::Table(t) => {
                    t.get("version").and_then(|x| x.as_str()).map(str::to_owned)
                }
                _ => None,
            };
            if let Some(ver) = ver {
                add(req(tool, &ver, "mise.toml"));
            }
        }
    }
    if let Ok(raw) = fs::read_to_string(dir.join(".tool-versions")) {
        for line in raw
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
        {
            let mut it = line.split_whitespace();
            if let (Some(tool), Some(ver)) = (it.next(), it.next()) {
                let tool = if tool == "nodejs" { "node" } else { tool };
                add(req(tool, ver, ".tool-versions"));
            }
        }
    }
    for (file, tool) in [
        (".nvmrc", "node"),
        (".node-version", "node"),
        (".python-version", "python"),
        (".java-version", "java"),
        (".ruby-version", "ruby"),
        (".go-version", "go"),
    ] {
        if let Some(v) = first_line(&dir.join(file)) {
            add(req(tool, v.trim_start_matches('v'), file));
        }
    }
    if let Some(java) = fs::read_to_string(dir.join(".sdkmanrc"))
        .ok()
        .and_then(|raw| {
            raw.lines()
                .find_map(|l| l.trim().strip_prefix("java=").map(str::to_owned))
        })
    {
        add(req("java", &java, ".sdkmanrc"));
    }
    if let Some(engine) = fs::read_to_string(dir.join("package.json"))
        .ok()
        .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
        .and_then(|j| {
            j.pointer("/engines/node")
                .and_then(|v| v.as_str())
                .map(str::to_owned)
        })
    {
        add(req("node", &engine, "package.json (engines)"));
    }
    if let Some(ch) = fs::read_to_string(dir.join("rust-toolchain.toml"))
        .ok()
        .and_then(|raw| toml::from_str::<toml::Table>(&raw).ok())
        .and_then(|t| {
            t.get("toolchain")?
                .get("channel")?
                .as_str()
                .map(str::to_owned)
        })
        .or_else(|| first_line(&dir.join("rust-toolchain")))
    {
        add(req("rust", &ch, "rust-toolchain"));
    }
    if let Some(go) = fs::read_to_string(dir.join("go.mod")).ok().and_then(|raw| {
        raw.lines()
            .find_map(|l| l.trim().strip_prefix("go ").map(str::to_owned))
    }) {
        add(req("go", &go, "go.mod"));
    }
    out
}

/// Versiones instaladas de una herramienta en los gestores habituales.
fn installed_versions(tool: &str) -> Vec<String> {
    let home = dirs::home_dir().unwrap_or_default();
    let mut dirs = vec![
        home.join(".local/share/mise/installs").join(tool),
        home.join(".asdf/installs").join(tool),
    ];
    match tool {
        "node" => dirs.extend([
            home.join(".nvm/versions/node"),
            home.join(".local/share/fnm/node-versions"),
        ]),
        "python" => dirs.extend([
            home.join(".pyenv/versions"),
            home.join(".local/share/uv/python"),
        ]),
        "java" => dirs.extend([
            home.join(".sdkman/candidates/java"),
            home.join(".jdks"),
            PathBuf::from("/usr/lib/jvm"),
        ]),
        "rust" => dirs.push(home.join(".rustup/toolchains")),
        "go" => dirs.push(home.join(".goenv/versions")),
        "ruby" => dirs.push(home.join(".rbenv/versions")),
        _ => {}
    }
    dirs.iter()
        .flat_map(|d| fs::read_dir(d).into_iter().flatten().flatten())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect()
}

/// ¿Alguna versión instalada satisface la pedida? `None` si no se puede saber.
fn satisfies(requested: &str, installed: &[String]) -> Option<bool> {
    let r = requested.trim_start_matches('v');
    if r.is_empty()
        || ["lts", "latest", "stable", "system", "node", "lts/*"].contains(&r)
        || r.starts_with("lts/")
        || r.contains(|c: char| "<>=^~|* ".contains(c))
    {
        return None;
    }
    Some(installed.iter().any(|i| {
        let i = i.trim_start_matches('v');
        // temurin-17.0.2 / cpython-3.12.1-linux… / 1.85.0-x86_64-unknown-linux-gnu
        let candidates = [
            i,
            i.rsplit_once('-').map_or(i, |(_, n)| n),
            i.split_once('-').map_or(i, |(_, n)| n),
        ];
        let r_vendorless = r.rsplit_once('-').map_or(r, |(_, n)| n);
        candidates.iter().any(|c| {
            [r, r_vendorless].iter().any(|want| {
                c == want
                    || c.starts_with(&format!("{want}."))
                    || c.starts_with(&format!("{want}+"))
                    || c.starts_with(&format!("{want}-"))
            })
        })
    }))
}

// ── Artefactos ───────────────────────────────────────────────────────────────

fn artifact_dirs(dir: &Path) -> Vec<(String, PathBuf)> {
    ARTIFACTS
        .iter()
        .filter(|(name, markers)| {
            let p = dir.join(name);
            p.is_dir()
                && !fs::symlink_metadata(&p).is_ok_and(|m| m.file_type().is_symlink())
                && markers.iter().any(|m| dir.join(m).exists())
        })
        .map(|(name, _)| ((*name).to_owned(), dir.join(name)))
        .collect()
}

fn mtime(p: &Path) -> Option<u64> {
    fs::metadata(p)
        .ok()?
        .modified()
        .ok()?
        .duration_since(SystemTime::UNIX_EPOCH)
        .ok()
        .map(|d| d.as_secs())
}

pub fn inspect(dir: &Path) -> ProjectInfo {
    let git = git_info(dir);
    let mut requirements = parse_requirements(dir);
    for r in &mut requirements {
        r.installed = satisfies(&r.requested, &installed_versions(&r.tool));
    }
    let artifacts = artifact_dirs(dir)
        .into_iter()
        .map(|(name, p)| Artifact {
            name,
            size_bytes: toolchains::dir_size_of(&p),
        })
        .collect();
    ProjectInfo {
        name: dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
        path: dir.display().to_string(),
        last_activity: git
            .as_ref()
            .and_then(|g| g.last_commit)
            .or_else(|| mtime(dir)),
        git,
        requirements,
        artifacts,
    }
}

pub fn list(settings: &Settings) -> Vec<ProjectInfo> {
    let mut v: Vec<ProjectInfo> = project_paths(settings).iter().map(|p| inspect(p)).collect();
    v.sort_by_key(|p| std::cmp::Reverse(p.last_activity));
    v
}

// ── Acciones ─────────────────────────────────────────────────────────────────

/// El proyecto debe ser uno de los detectados en las carpetas configuradas.
fn checked_project(settings: &Settings, path: &str) -> AppResult<PathBuf> {
    let p = PathBuf::from(path);
    project_paths(settings)
        .into_iter()
        .find(|d| d == &p)
        .ok_or_else(|| AppError::NotFound(format!("proyecto no detectado: {path}")))
}

/// Borra artefactos regenerables del proyecto (solo los detectados para él).
pub fn clean(settings: &Settings, path: &str, names: &[String]) -> AppResult<Vec<TaskReport>> {
    let dir = checked_project(settings, path)?;
    let allowed = artifact_dirs(&dir);
    let mut reports = Vec::new();
    for name in names {
        let Some((_, target)) = allowed.iter().find(|(n, _)| n == name) else {
            return Err(AppError::InvalidInput(format!(
                "{name} no es un artefacto de este proyecto"
            )));
        };
        let r = toolchains::remove_dir_within(target, &dir);
        reports.push(match r {
            Ok(freed) => TaskReport {
                task: format!("clean:{name}"),
                ok: true,
                message: format!("{name} eliminado"),
                freed_bytes: freed,
                kept_back: 0,
                output: String::new(),
            },
            Err(e) => TaskReport {
                task: format!("clean:{name}"),
                ok: false,
                message: e.to_string(),
                freed_bytes: 0,
                kept_back: 0,
                output: String::new(),
            },
        });
    }
    Ok(reports)
}

/// Carpetas de los procesos del usuario (terminales, editores, servidores de
/// desarrollo): un proyecto abierto no se limpia, para no romper un `pnpm dev`.
fn dirs_in_use() -> Vec<PathBuf> {
    fs::read_dir("/proc")
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| {
            e.file_name()
                .to_string_lossy()
                .bytes()
                .all(|b| b.is_ascii_digit())
        })
        .filter_map(|e| fs::read_link(e.path().join("cwd")).ok())
        .collect()
}

/// Artefactos regenerables de todos los proyectos detectados (los mismos que
/// limpia la pestaña Proyectos), salvo los de proyectos en uso.
/// Devuelve (proyecto, carpeta del artefacto).
pub fn dependency_dirs(settings: &Settings) -> Vec<(PathBuf, PathBuf)> {
    let in_use = dirs_in_use();
    project_paths(settings)
        .into_iter()
        .filter(|p| !in_use.iter().any(|cwd| cwd.starts_with(p)))
        .flat_map(|p| {
            artifact_dirs(&p)
                .into_iter()
                .map(move |(_, target)| (p.clone(), target))
        })
        .collect()
}

/// Borra un artefacto de un proyecto (comprueba que esté dentro de él).
pub fn remove_artifact(project: &Path, target: &Path) -> AppResult<u64> {
    toolchains::remove_dir_within(target, project)
}

fn mise_binary() -> Option<PathBuf> {
    let home = dirs::home_dir().unwrap_or_default();
    [PathBuf::from("/usr/bin/mise"), home.join(".local/bin/mise")]
        .into_iter()
        .find(|p| p.is_file())
}

/// Instala las versiones que pide el proyecto: con mise si está instalado
/// (lee mise.toml, .tool-versions, .nvmrc…); si no, Node con nvm.
pub async fn install_versions(settings: &Settings, path: &str) -> AppResult<TaskReport> {
    let dir = checked_project(settings, path)?;
    if let Some(mise) = mise_binary() {
        let dir_s = dir.display().to_string();
        let out = run_program(
            &mise,
            &["install", "--yes", "-C", &dir_s],
            Duration::from_secs(30 * 60),
        )
        .await?;
        return Ok(TaskReport {
            task: "install".into(),
            ok: out.success,
            message: if out.success {
                "Versiones del proyecto instaladas".into()
            } else {
                "mise devolvió un error".into()
            },
            freed_bytes: 0,
            kept_back: 0,
            output: out.output,
        });
    }
    let node = parse_requirements(&dir)
        .into_iter()
        .find(|r| r.tool == "node")
        .ok_or_else(|| {
            AppError::NotFound("sin mise, solo se puede instalar Node (con nvm)".into())
        })?;
    toolchains::perform("node", ToolAction::Install, &node.requested).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("at-proj-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn reads_version_files() {
        let d = tmp("req");
        fs::write(d.join(".nvmrc"), "v20.11.1\n").unwrap();
        fs::write(d.join(".python-version"), "3.12\n").unwrap();
        fs::write(
            d.join("mise.toml"),
            "[tools]\njava = \"temurin-21\"\nnode = \"22\"\n",
        )
        .unwrap();
        fs::write(d.join("package.json"), r#"{"engines":{"node":">=18"}}"#).unwrap();
        fs::write(d.join("go.mod"), "module x\n\ngo 1.22\n").unwrap();
        let r = parse_requirements(&d);
        let get = |t: &str| {
            r.iter()
                .find(|x| x.tool == t)
                .map(|x| (x.requested.as_str(), x.source.as_str()))
        };
        // mise.toml manda sobre .nvmrc para node
        assert_eq!(get("node"), Some(("22", "mise.toml")));
        assert_eq!(get("java"), Some(("temurin-21", "mise.toml")));
        assert_eq!(get("python"), Some(("3.12", ".python-version")));
        assert_eq!(get("go"), Some(("1.22", "go.mod")));
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn version_matching() {
        let inst = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(satisfies("22", &inst(&["22.23.5", "24.1.0"])), Some(true));
        assert_eq!(satisfies("20", &inst(&["22.23.5"])), Some(false));
        assert_eq!(satisfies("v20.11.1", &inst(&["v20.11.1"])), Some(true));
        assert_eq!(
            satisfies("temurin-21", &inst(&["temurin-21.0.13.1+2.0.LTS"])),
            Some(true)
        );
        assert_eq!(
            satisfies("21", &inst(&["temurin-21.0.13.1+2.0.LTS"])),
            Some(true)
        );
        assert_eq!(
            satisfies("17", &inst(&["temurin-21.0.13.1+2.0.LTS"])),
            Some(false)
        );
        assert_eq!(satisfies("3.12", &inst(&["3.12.4"])), Some(true));
        assert_eq!(satisfies("3.1", &inst(&["3.12.4"])), Some(false));
        assert_eq!(satisfies(">=18", &inst(&["22.0.0"])), None);
        assert_eq!(satisfies("lts/*", &inst(&["22.0.0"])), None);
    }

    #[test]
    fn artifacts_need_their_manifest() {
        let d = tmp("art");
        fs::create_dir_all(d.join("node_modules/x")).unwrap();
        fs::create_dir_all(d.join("target")).unwrap(); // sin Cargo.toml ni pom.xml: NO es artefacto
        fs::create_dir_all(d.join("build")).unwrap(); // sin gradle/cmake: NO es artefacto
        fs::write(d.join("package.json"), "{}").unwrap();
        let names: Vec<String> = artifact_dirs(&d).into_iter().map(|(n, _)| n).collect();
        assert_eq!(names, ["node_modules"]);
        fs::write(d.join("Cargo.toml"), "").unwrap();
        let names: Vec<String> = artifact_dirs(&d).into_iter().map(|(n, _)| n).collect();
        assert_eq!(names, ["node_modules", "target"]);
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn damaged_repo_is_reported() {
        let dir = std::env::temp_dir().join(format!("at-broken-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let g = |args: &[&str]| {
            Command::new("/usr/bin/git")
                .arg("-C")
                .arg(&dir)
                .args([
                    "-c",
                    "user.name=t",
                    "-c",
                    "user.email=t@t",
                    "-c",
                    "commit.gpgsign=false",
                ])
                .args(args)
                .output()
                .unwrap()
        };
        g(&["init", "-q"]);
        fs::write(dir.join("a.txt"), "hola").unwrap();
        g(&["add", "."]);
        Command::new("/usr/bin/git")
            .arg("-C")
            .arg(&dir)
            .args([
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "-qm",
                "x",
            ])
            .output()
            .unwrap();
        assert!(git_info(&dir).unwrap().broken.is_none());
        // Vaciar el objeto del commit, como tras un apagón
        let head = String::from_utf8(g(&["rev-parse", "HEAD"]).stdout).unwrap();
        let obj = dir
            .join(".git/objects")
            .join(&head[..2])
            .join(head[2..].trim());
        let mut perms = fs::metadata(&obj).unwrap().permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        perms.set_readonly(false);
        fs::set_permissions(&obj, perms).unwrap();
        fs::write(&obj, "").unwrap();
        let info = git_info(&dir).unwrap();
        assert!(info.broken.is_some(), "debe avisar del repo dañado");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn git_status_parsing() {
        let raw = "# branch.oid abc\n# branch.head main\n# branch.upstream origin/main\n# branch.ab +2 -1\n1 .M N... 100644 100644 100644 a b src/x.rs\n? nuevo.txt\n";
        assert_eq!(parse_git_status(raw), ("main".into(), 2, 2, 1));
    }

    #[test]
    fn finds_projects_without_entering_them() {
        let root = tmp("find");
        fs::create_dir_all(root.join("a/.git")).unwrap();
        fs::create_dir_all(root.join("a/sub/.git")).unwrap(); // dentro de otro proyecto: no se lista
        fs::create_dir_all(root.join("grupo/b")).unwrap();
        fs::write(root.join("grupo/b/package.json"), "{}").unwrap();
        fs::create_dir_all(root.join("node_modules/c/.git")).unwrap(); // carpeta excluida
        let skip: BTreeSet<String> = ["node_modules".to_string()].into();
        let mut out = Vec::new();
        find_projects(&root, 4, &skip, &mut out);
        out.sort();
        assert_eq!(out, [root.join("a"), root.join("grupo/b")]);
        fs::remove_dir_all(&root).unwrap();
    }
}

#[cfg(test)]
mod machine {
    #[test]
    #[ignore = "lee proyectos reales: cargo test -- --ignored --nocapture"]
    fn lists_real_projects() {
        let settings = crate::app::settings::Settings {
            project_roots: vec!["/media/user/Datos".into()],
            project_scan_depth: 2,
            ..Default::default()
        };
        for p in super::list(&settings) {
            let mb: u64 = p.artifacts.iter().map(|a| a.size_bytes).sum::<u64>() / 1_048_576;
            println!(
                "{:<28} git={:<28} reqs={:?} artefactos={:?} ({mb} MB)",
                p.name,
                p.git
                    .map(|g| format!(
                        "{} cambios={} +{}/-{}",
                        g.branch, g.changed_files, g.ahead, g.behind
                    ))
                    .unwrap_or_default(),
                p.requirements
                    .iter()
                    .map(|r| format!(
                        "{}={}{}",
                        r.tool,
                        r.requested,
                        match r.installed {
                            Some(true) => "✓",
                            Some(false) => "✗",
                            None => "?",
                        }
                    ))
                    .collect::<Vec<_>>(),
                p.artifacts
                    .iter()
                    .map(|a| a.name.as_str())
                    .collect::<Vec<_>>(),
            );
        }
    }
}

#[cfg(test)]
mod dependency_tests {
    use super::*;

    #[test]
    fn only_artifacts_that_match_the_project_type() {
        let root = std::env::temp_dir().join(format!("at-deps-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        // Proyecto Node: node_modules (sí) y build sin build.gradle/pubspec… (no)
        let web = root.join("web");
        fs::create_dir_all(web.join("node_modules/lib")).unwrap();
        fs::write(web.join("node_modules/lib/index.js"), "x".repeat(1000)).unwrap();
        fs::create_dir_all(web.join("build")).unwrap();
        fs::write(web.join("package.json"), "{}").unwrap();
        // Carpeta suelta con node_modules pero sin package.json: no es proyecto Node
        fs::create_dir_all(root.join("suelto/node_modules")).unwrap();
        fs::write(root.join("suelto/README.md"), "hola").unwrap();

        let settings = Settings {
            project_roots: vec![root.display().to_string()],
            ..Settings::default()
        };
        let deps = dependency_dirs(&settings);
        let names: Vec<String> = deps
            .iter()
            .map(|(_, t)| t.strip_prefix(&root).unwrap().display().to_string())
            .collect();
        assert_eq!(names, ["web/node_modules"]);

        let (project, target) = &deps[0];
        assert!(remove_artifact(project, target).unwrap() >= 1000);
        assert!(!target.exists());
        assert!(web.join("build").exists() && web.join("package.json").exists());
        let _ = fs::remove_dir_all(&root);
    }
}

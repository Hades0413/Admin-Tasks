//! Limpieza: catálogo de elementos, estimación de espacio y ejecución.
//!
//! Cada elemento declara *quién* lo ejecuta:
//! - [`Executor::User`]: en proceso, como el usuario (cachés, papelera…).
//! - [`Executor::Docker`]: API de Docker (`prune`).
//! - [`Executor::Root`]: helper privilegiado vía pkexec (apt, journal, /tmp…).

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Serialize;

use crate::error::AppResult;
use crate::helper::TaskReport;
use crate::helper::fs_clean::{self, DAY};
use crate::infra::docker::{DockerClient, DockerUsage, PruneKind};
use crate::infra::privileged;

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Risk {
    /// Se regenera solo, sin efectos visibles.
    Safe,
    /// Se regenera, pero la próxima vez tardará más (descargas, compilación).
    Moderate,
    /// Irreversible o puede borrar datos (papelera, volúmenes).
    Careful,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UserTask {
    RegenerableCaches,
    OldCache,
    Trash,
    Npm,
    Pip,
    Yarn,
    Gradle,
    GoBuild,
    OldEditorExtensions,
    OldIdeVersions,
    OptLeftovers,
    PubCache,
    ProjectDeps,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Executor {
    User(UserTask),
    Docker(PruneKind),
    Root(&'static str),
}

struct Def {
    id: &'static str,
    title: &'static str,
    description: &'static str,
    group: &'static str,
    risk: Risk,
    default_selected: bool,
    executor: Executor,
}

const G_USER: &str = "Tu usuario";
const G_DEV: &str = "Herramientas de desarrollo";
const G_DOCKER: &str = "Docker";
const G_SYSTEM: &str = "Sistema (pide contraseña)";

const DEFS: &[Def] = &[
    Def {
        id: "user-regenerable-caches",
        title: "Cachés regenerables",
        description: "Miniaturas, shaders de GPU, GStreamer, fuentes y tracker. Se regeneran solos.",
        group: G_USER,
        risk: Risk::Safe,
        default_selected: true,
        executor: Executor::User(UserTask::RegenerableCaches),
    },
    Def {
        id: "user-old-cache",
        title: "Archivos de ~/.cache con más de 30 días",
        description: "Barrido general respetando directorios protegidos (navegadores, editores, modelos de IA, gestores de paquetes).",
        group: G_USER,
        risk: Risk::Moderate,
        default_selected: false,
        executor: Executor::User(UserTask::OldCache),
    },
    Def {
        id: "user-trash",
        title: "Vaciar la papelera",
        description: "Elimina definitivamente lo que hay en la papelera.",
        group: G_USER,
        risk: Risk::Careful,
        default_selected: false,
        executor: Executor::User(UserTask::Trash),
    },
    Def {
        id: "dev-npm",
        title: "Caché de npm",
        description: "~/.npm/_cacache. npm volverá a descargar los paquetes que necesite.",
        group: G_DEV,
        risk: Risk::Moderate,
        default_selected: true,
        executor: Executor::User(UserTask::Npm),
    },
    Def {
        id: "dev-pip",
        title: "Caché de pip",
        description: "~/.cache/pip. Los entornos virtuales no se tocan.",
        group: G_DEV,
        risk: Risk::Safe,
        default_selected: true,
        executor: Executor::User(UserTask::Pip),
    },
    Def {
        id: "dev-yarn",
        title: "Caché de Yarn",
        description: "~/.cache/yarn.",
        group: G_DEV,
        risk: Risk::Moderate,
        default_selected: false,
        executor: Executor::User(UserTask::Yarn),
    },
    Def {
        id: "dev-gradle",
        title: "Caché de Gradle",
        description: "~/.gradle/caches. El próximo build de Android/Java volverá a descargar dependencias.",
        group: G_DEV,
        risk: Risk::Moderate,
        default_selected: false,
        executor: Executor::User(UserTask::Gradle),
    },
    Def {
        id: "dev-go",
        title: "Caché de compilación de Go",
        description: "~/.cache/go-build.",
        group: G_DEV,
        risk: Risk::Safe,
        default_selected: true,
        executor: Executor::User(UserTask::GoBuild),
    },
    Def {
        id: "dev-old-extensions",
        title: "Versiones antiguas de extensiones del editor",
        description: "Copias viejas de extensiones en ~/.vscode, ~/.cursor, ~/.devin… (se conserva la versión más reciente).",
        group: G_DEV,
        risk: Risk::Safe,
        default_selected: true,
        executor: Executor::User(UserTask::OldEditorExtensions),
    },
    Def {
        id: "dev-old-ide",
        title: "Datos de versiones antiguas de IDEs",
        description: "Configuración y caché de versiones anteriores de Android Studio y JetBrains (PyCharm, IntelliJ…) que siguen ahí tras actualizar. Se conserva la más reciente de cada IDE.",
        group: G_DEV,
        risk: Risk::Moderate,
        default_selected: true,
        executor: Executor::User(UserTask::OldIdeVersions),
    },
    Def {
        id: "dev-opt-leftovers",
        title: "Restos de actualizaciones en /opt",
        description: "Copias «-old» y archivos .tar.gz/.zip que dejan las autoactualizaciones (p. ej. Postman) en tus programas de /opt.",
        group: G_DEV,
        risk: Risk::Safe,
        default_selected: true,
        executor: Executor::User(UserTask::OptLeftovers),
    },
    Def {
        id: "dev-pub-cache",
        title: "Caché de paquetes de Flutter/Dart",
        description: "~/.pub-cache/hosted y git. Se conservan los ejecutables globales (bin) y las credenciales. Los proyectos lo recuperan con «flutter pub get».",
        group: G_DEV,
        risk: Risk::Moderate,
        default_selected: false,
        executor: Executor::User(UserTask::PubCache),
    },
    Def {
        id: "dev-project-deps",
        title: "Dependencias de tus proyectos",
        description: "node_modules, target, .venv, build, .gradle… de los proyectos de tus carpetas (Ajustes), solo si corresponden a su tipo (p. ej. node_modules con package.json). Se regeneran con npm/pnpm install, cargo build, pip install… Se saltan los proyectos abiertos en una terminal, editor o servidor de desarrollo.",
        group: G_DEV,
        risk: Risk::Moderate,
        default_selected: false,
        executor: Executor::User(UserTask::ProjectDeps),
    },
    Def {
        id: "docker-build-cache",
        title: "Caché de compilación de Docker",
        description: "Capas de builds anteriores (docker builder prune -a). Los próximos builds tardarán más.",
        group: G_DOCKER,
        risk: Risk::Moderate,
        default_selected: true,
        executor: Executor::Docker(PruneKind::BuildCache),
    },
    Def {
        id: "docker-dangling-images",
        title: "Imágenes huérfanas",
        description: "Imágenes sin etiqueta que ningún contenedor usa.",
        group: G_DOCKER,
        risk: Risk::Safe,
        default_selected: true,
        executor: Executor::Docker(PruneKind::DanglingImages),
    },
    Def {
        id: "docker-stopped-containers",
        title: "Contenedores detenidos",
        description: "Elimina contenedores parados (docker compose up los vuelve a crear).",
        group: G_DOCKER,
        risk: Risk::Careful,
        default_selected: false,
        executor: Executor::Docker(PruneKind::StoppedContainers),
    },
    Def {
        id: "docker-unused-volumes",
        title: "Volúmenes sin usar",
        description: "¡Pueden contener datos de bases de datos! Revisa antes de borrar.",
        group: G_DOCKER,
        risk: Risk::Careful,
        default_selected: false,
        executor: Executor::Docker(PruneKind::UnusedVolumes),
    },
    Def {
        id: "apt-clean",
        title: "Caché de paquetes .deb",
        description: "apt-get clean + autoclean.",
        group: G_SYSTEM,
        risk: Risk::Safe,
        default_selected: true,
        executor: Executor::Root("apt-clean"),
    },
    Def {
        id: "apt-autoremove",
        title: "Paquetes huérfanos y kernels antiguos",
        description: "apt-get autoremove --purge.",
        group: G_SYSTEM,
        risk: Risk::Moderate,
        default_selected: true,
        executor: Executor::Root("apt-autoremove"),
    },
    Def {
        id: "dpkg-residual",
        title: "Configuraciones residuales",
        description: "Paquetes desinstalados que dejaron su configuración (estado «rc»).",
        group: G_SYSTEM,
        risk: Risk::Safe,
        default_selected: true,
        executor: Executor::Root("dpkg-residual"),
    },
    Def {
        id: "journal-vacuum",
        title: "Journal de systemd",
        description: "Conserva solo 2 semanas y como máximo 500 MB.",
        group: G_SYSTEM,
        risk: Risk::Safe,
        default_selected: true,
        executor: Executor::Root("journal-vacuum"),
    },
    Def {
        id: "tmp-old",
        title: "Temporales antiguos",
        description: "/tmp con más de 10 días y /var/tmp con más de 30 (sin sockets ni directorios privados).",
        group: G_SYSTEM,
        risk: Risk::Safe,
        default_selected: true,
        executor: Executor::Root("tmp-old"),
    },
    Def {
        id: "crash-dumps",
        title: "Volcados de errores",
        description: "/var/crash y core dumps de systemd.",
        group: G_SYSTEM,
        risk: Risk::Safe,
        default_selected: true,
        executor: Executor::Root("crash-dumps"),
    },
    Def {
        id: "rotated-logs",
        title: "Logs rotados antiguos",
        description: "Archivos .gz/.1 de /var/log con más de 7 días.",
        group: G_SYSTEM,
        risk: Risk::Safe,
        default_selected: true,
        executor: Executor::Root("rotated-logs"),
    },
    Def {
        id: "snap-old-revisions",
        title: "Revisiones antiguas de Snap",
        description: "Snap guarda versiones anteriores de cada paquete.",
        group: G_SYSTEM,
        risk: Risk::Safe,
        default_selected: true,
        executor: Executor::Root("snap-old-revisions"),
    },
    Def {
        id: "flatpak-unused",
        title: "Runtimes Flatpak sin uso",
        description: "flatpak uninstall --unused.",
        group: G_SYSTEM,
        risk: Risk::Safe,
        default_selected: true,
        executor: Executor::Root("flatpak-unused"),
    },
];

/// Cachés 100 % regenerables (de tu script: SAFE_CACHE_DIRS).
const REGENERABLE: &[&str] = &[
    "thumbnails",
    "mesa_shader_cache",
    "mesa_shader_cache_db",
    "gstreamer-1.0",
    "tracker3",
    "fontconfig",
    "nvidia/GLCache",
];

/// Directorios de ~/.cache que nunca se barren (de tu script: PROTECTED_CACHE_DIRS).
const PROTECTED: &[&str] = &[
    "oh-my-posh",
    "starship",
    "zsh",
    "pip",
    "pipx",
    "pypoetry",
    "uv",
    "pre-commit",
    "huggingface",
    "torch",
    "keras",
    "ms-playwright",
    "puppeteer",
    "nvim",
    "vim",
    "JetBrains",
    "Code",
    "mozilla",
    "google-chrome",
    "chromium",
    "BraveSoftware",
    "microsoft-edge",
    "yarn",
    "pnpm",
    "npm",
    "node-gyp",
    "composer",
    "gradle",
    "claude",
    "ollama",
];

const EDITOR_EXTENSION_DIRS: &[&str] = &[
    ".vscode/extensions",
    ".vscode-oss/extensions",
    ".cursor/extensions",
    ".windsurf/extensions",
    ".devin/extensions",
    ".vscode-server/extensions",
];

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanupItem {
    pub id: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub group: &'static str,
    pub risk: Risk,
    pub requires_root: bool,
    pub default_selected: bool,
    /// Espacio estimado; `None` si no se puede calcular sin ejecutar.
    pub size_bytes: Option<u64>,
    pub note: Option<String>,
}

pub struct Cleanup {
    home: PathBuf,
    docker: DockerClient,
}

impl Cleanup {
    pub fn new(home: PathBuf, docker: DockerClient) -> Self {
        Self { home, docker }
    }

    /// Lista los elementos con su tamaño estimado (cálculo en paralelo).
    pub async fn scan(&self) -> AppResult<Vec<CleanupItem>> {
        let docker_usage = self.docker.usage().await.ok();
        let home = self.home.clone();
        let estimates = tokio::task::spawn_blocking(move || estimate_local(&home)).await?;

        Ok(DEFS
            .iter()
            .map(|d| {
                let (size, note) = match d.executor {
                    Executor::Docker(kind) => match &docker_usage {
                        Some(u) => (docker_estimate(u, kind), None),
                        None => (
                            None,
                            Some("Docker está apagado: arráncalo en Servicios de desarrollo para limpiarlo".to_owned()),
                        ),
                    },
                    _ => estimates.get(d.id).cloned().unwrap_or((None, None)),
                };
                CleanupItem {
                    id: d.id,
                    title: d.title,
                    description: d.description,
                    group: d.group,
                    risk: d.risk,
                    requires_root: matches!(d.executor, Executor::Root(_)),
                    // Con Docker apagado sus elementos no se pueden limpiar: desmarcados
                    default_selected: d.default_selected
                        && !(matches!(d.executor, Executor::Docker(_)) && docker_usage.is_none()),
                    size_bytes: size,
                    note,
                }
            })
            .collect())
    }

    /// Ejecuta los elementos indicados. Las tareas de root se agrupan en una
    /// sola llamada a pkexec (una sola contraseña).
    pub async fn run<F>(&self, ids: &[String], mut on_report: F) -> AppResult<Vec<TaskReport>>
    where
        F: FnMut(&TaskReport) + Send,
    {
        let index: HashMap<&str, &Def> = DEFS.iter().map(|d| (d.id, d)).collect();
        let defs: Vec<&Def> = ids
            .iter()
            .map(|id| {
                index.get(id.as_str()).copied().ok_or_else(|| {
                    crate::error::AppError::InvalidInput(format!(
                        "elemento de limpieza desconocido: {id}"
                    ))
                })
            })
            .collect::<AppResult<_>>()?;

        let mut reports = Vec::new();
        for def in defs
            .iter()
            .filter(|d| matches!(d.executor, Executor::User(_)))
        {
            let Executor::User(task) = def.executor else {
                continue;
            };
            let home = self.home.clone();
            let freed = tokio::task::spawn_blocking(move || run_user_task(&home, task)).await?;
            let report = TaskReport {
                task: def.id.to_owned(),
                ok: true,
                message: format!("{}: hecho", def.title),
                freed_bytes: freed,
                kept_back: 0,
                output: String::new(),
            };
            on_report(&report);
            reports.push(report);
        }
        for def in defs
            .iter()
            .filter(|d| matches!(d.executor, Executor::Docker(_)))
        {
            let Executor::Docker(kind) = def.executor else {
                continue;
            };
            // Docker apagado (lo normal: arranca bajo demanda): se omite sin error
            if self.docker.usage().await.is_err() {
                let report = TaskReport {
                    task: def.id.to_owned(),
                    ok: true,
                    message: format!("{}: omitido, Docker está apagado", def.title),
                    freed_bytes: 0,
                    kept_back: 0,
                    output: String::new(),
                };
                on_report(&report);
                reports.push(report);
                continue;
            }
            let report = match self.docker.prune(kind).await {
                Ok(freed) => TaskReport {
                    task: def.id.to_owned(),
                    ok: true,
                    message: format!("{}: hecho", def.title),
                    freed_bytes: freed,
                    kept_back: 0,
                    output: String::new(),
                },
                Err(err) => TaskReport {
                    task: def.id.to_owned(),
                    ok: false,
                    message: err.to_string(),
                    freed_bytes: 0,
                    kept_back: 0,
                    output: String::new(),
                },
            };
            on_report(&report);
            reports.push(report);
        }

        let root: Vec<String> = defs
            .iter()
            .filter_map(|d| match d.executor {
                Executor::Root(task) => Some(task.to_owned()),
                _ => None,
            })
            .collect();
        if !root.is_empty() {
            // El id del elemento coincide con el de la tarea del helper.
            match privileged::run_root_tasks(&root, &mut on_report).await {
                Ok(r) => reports.extend(r),
                Err(err) if reports.is_empty() => return Err(err),
                Err(err) => reports.push(TaskReport {
                    task: "root".into(),
                    ok: false,
                    message: err.to_string(),
                    freed_bytes: 0,
                    kept_back: 0,
                    output: String::new(),
                }),
            }
        }
        Ok(reports)
    }
}

fn docker_estimate(u: &DockerUsage, kind: PruneKind) -> Option<u64> {
    match kind {
        PruneKind::BuildCache => u.build_cache,
        PruneKind::DanglingImages => u.images,
        PruneKind::StoppedContainers => u.containers,
        PruneKind::UnusedVolumes => u.volumes,
    }
}

// ── Tareas de usuario ───────────────────────────────────────────

fn user_paths(home: &Path, task: UserTask) -> Vec<PathBuf> {
    let cache = home.join(".cache");
    match task {
        UserTask::ProjectDeps => {
            crate::app::projects::dependency_dirs(&crate::app::settings::Settings::load())
                .into_iter()
                .map(|(_, target)| target)
                .collect()
        }
        UserTask::RegenerableCaches => REGENERABLE.iter().map(|d| cache.join(d)).collect(),
        UserTask::OldCache => vec![cache],
        UserTask::Trash => vec![
            home.join(".local/share/Trash/files"),
            home.join(".local/share/Trash/info"),
        ],
        UserTask::Npm => vec![home.join(".npm/_cacache")],
        UserTask::Pip => vec![cache.join("pip")],
        UserTask::Yarn => vec![cache.join("yarn")],
        UserTask::Gradle => vec![home.join(".gradle/caches")],
        UserTask::GoBuild => vec![cache.join("go-build")],
        UserTask::OldEditorExtensions => old_extension_dirs(home),
        UserTask::OldIdeVersions => old_ide_dirs(home),
        UserTask::OptLeftovers => opt_leftovers(),
        UserTask::PubCache => vec![home.join(".pub-cache")],
    }
}

/// IDEs que guardan una carpeta por versión: «AndroidStudio2026.1.1», «PyCharm2026.1»…
const IDE_PRODUCTS: &[&str] = &[
    "AndroidStudio",
    "PyCharm",
    "PyCharmCE",
    "IntelliJIdea",
    "IdeaIC",
    "WebStorm",
    "PhpStorm",
    "GoLand",
    "CLion",
    "Rider",
    "DataGrip",
    "RustRover",
    "RubyMine",
    "DataSpell",
    "Aqua",
    "Fleet",
];

/// Carpetas de versiones antiguas de IDEs (se conserva la más reciente de cada producto y ubicación).
fn old_ide_dirs(home: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for base in [".cache", ".config", ".local/share"] {
        for vendor in ["Google", "JetBrains"] {
            let Ok(entries) = fs::read_dir(home.join(base).join(vendor)) else {
                continue;
            };
            let mut by_product: HashMap<String, Vec<(Vec<u64>, PathBuf)>> = HashMap::new();
            for e in entries
                .flatten()
                .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            {
                let name = e.file_name().to_string_lossy().into_owned();
                let Some(product) = IDE_PRODUCTS
                    .iter()
                    .filter(|p| name.starts_with(**p))
                    .max_by_key(|p| p.len())
                else {
                    continue;
                };
                let rest = &name[product.len()..];
                let version: Vec<u64> = rest
                    .split('.')
                    .map(|p| p.parse().ok())
                    .collect::<Option<_>>()
                    .unwrap_or_default();
                if !version.is_empty() {
                    by_product
                        .entry((*product).to_owned())
                        .or_default()
                        .push((version, e.path()));
                }
            }
            for (_, mut list) in by_product {
                list.sort_by(|a, b| b.0.cmp(&a.0));
                out.extend(list.into_iter().skip(1).map(|(_, p)| p));
            }
        }
    }
    out
}

/// Restos de autoactualización en carpetas de /opt que son tuyas.
fn opt_leftovers() -> Vec<PathBuf> {
    use std::os::unix::fs::MetadataExt;
    // SAFETY: getuid no tiene precondiciones.
    let uid = unsafe { libc::getuid() };
    let owned = |p: &Path| {
        fs::symlink_metadata(p).is_ok_and(|m| m.uid() == uid && !m.file_type().is_symlink())
    };
    let mut out = Vec::new();
    for app in fs::read_dir("/opt")
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir() && owned(p))
    {
        for e in fs::read_dir(&app).into_iter().flatten().flatten() {
            let n = e.file_name().to_string_lossy().to_lowercase();
            let leftover = n.ends_with("-old")
                || n.ends_with(".old")
                || n.ends_with(".bak")
                || n.ends_with(".tar.gz")
                || n.ends_with(".tgz")
                || n.ends_with(".zip")
                || n.ends_with(".tar.xz");
            if leftover && owned(&e.path()) {
                out.push(e.path());
            }
        }
    }
    out
}

/// Tamaño de un archivo o árbol (sin seguir enlaces).
fn path_size(p: &Path) -> u64 {
    match fs::symlink_metadata(p) {
        Ok(m) if m.is_dir() => fs_clean::delete_older_than(p, None, &[], true).bytes,
        Ok(m) => m.len(),
        Err(_) => 0,
    }
}

/// Borra archivos o carpetas completas (usado para restos y versiones antiguas).
fn remove_paths(paths: &[PathBuf], dry_run: bool) -> u64 {
    paths
        .iter()
        .map(|p| {
            let size = path_size(p);
            if dry_run {
                return size;
            }
            let removed = match fs::symlink_metadata(p) {
                Ok(m) if m.is_dir() => fs::remove_dir_all(p).is_ok(),
                Ok(_) => fs::remove_file(p).is_ok(),
                Err(_) => false,
            };
            if removed { size } else { 0 }
        })
        .sum()
}

fn clean_user(home: &Path, task: UserTask, dry_run: bool) -> u64 {
    if task == UserTask::ProjectDeps {
        let deps = crate::app::projects::dependency_dirs(&crate::app::settings::Settings::load());
        return deps
            .iter()
            .map(|(project, target)| {
                if dry_run {
                    crate::app::toolchains::dir_size_of(target)
                } else {
                    crate::app::projects::remove_artifact(project, target).unwrap_or(0)
                }
            })
            .sum();
    }
    let paths = user_paths(home, task);
    match task {
        UserTask::OldCache => {
            let mut excluded: Vec<&str> = PROTECTED.to_vec();
            excluded.extend(REGENERABLE);
            paths
                .iter()
                .map(|p| fs_clean::delete_older_than(p, Some(30 * DAY), &excluded, dry_run).bytes)
                .sum()
        }
        UserTask::OldIdeVersions | UserTask::OptLeftovers => remove_paths(&paths, dry_run),
        UserTask::PubCache => paths
            .iter()
            .map(|p| {
                fs_clean::delete_older_than(
                    p,
                    None,
                    &[
                        "bin",
                        "global_packages",
                        "credentials.json",
                        "pub-credentials.json",
                    ],
                    dry_run,
                )
                .bytes
            })
            .sum(),
        UserTask::OldEditorExtensions => paths
            .iter()
            .map(|p| {
                let bytes = fs_clean::delete_older_than(p, None, &[], dry_run).bytes;
                if !dry_run {
                    let _ = fs::remove_dir(p);
                }
                bytes
            })
            .sum(),
        _ => paths
            .iter()
            .map(|p| fs_clean::delete_older_than(p, None, &[], dry_run).bytes)
            .sum(),
    }
}

fn run_user_task(home: &Path, task: UserTask) -> u64 {
    clean_user(home, task, false)
}

/// Carpetas de versiones antiguas de extensiones: `publisher.nombre-1.2.3[-plataforma]`.
fn old_extension_dirs(home: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for rel in EDITOR_EXTENSION_DIRS {
        let Ok(entries) = fs::read_dir(home.join(rel)) else {
            continue;
        };
        let mut by_ext: HashMap<String, Vec<(Vec<u64>, PathBuf)>> = HashMap::new();
        for e in entries
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        {
            let name = e.file_name().to_string_lossy().into_owned();
            if let Some((id, version)) = split_extension_dir(&name) {
                by_ext.entry(id).or_default().push((version, e.path()));
            }
        }
        for (_, mut versions) in by_ext {
            if versions.len() < 2 {
                continue;
            }
            versions.sort_by(|a, b| b.0.cmp(&a.0));
            out.extend(versions.into_iter().skip(1).map(|(_, p)| p));
        }
    }
    out
}

/// "ms-python.python-2024.4.1-linux-x64" → ("ms-python.python-linux-x64", [2024,4,1]).
fn split_extension_dir(name: &str) -> Option<(String, Vec<u64>)> {
    let idx = name
        .char_indices()
        .find(|&(i, c)| c == '-' && name[i + 1..].starts_with(|ch: char| ch.is_ascii_digit()))?
        .0;
    let (id, rest) = (&name[..idx], &name[idx + 1..]);
    let (version, platform) = match rest.split_once('-') {
        Some((v, p)) => (v, Some(p)),
        None => (rest, None),
    };
    let parts: Vec<u64> = version
        .split('.')
        .map(|p| p.parse().ok())
        .collect::<Option<_>>()?;
    if !id.contains('.') {
        return None;
    }
    Some((
        platform.map_or_else(|| id.to_owned(), |p| format!("{id}-{p}")),
        parts,
    ))
}

// ── Estimaciones ────────────────────────────────────────────────

type Estimate = (Option<u64>, Option<String>);

fn estimate_local(home: &Path) -> HashMap<&'static str, Estimate> {
    let mut m: HashMap<&'static str, Estimate> = HashMap::new();
    for d in DEFS {
        let est = match d.executor {
            Executor::User(UserTask::ProjectDeps) => {
                let settings = crate::app::settings::Settings::load();
                if settings.resolved_project_roots(home).is_empty() {
                    (
                        Some(0),
                        Some(
                            "No existe ninguna de tus carpetas de proyectos: añádelas en Ajustes"
                                .to_owned(),
                        ),
                    )
                } else {
                    (Some(clean_user(home, UserTask::ProjectDeps, true)), None)
                }
            }
            Executor::User(task) => (Some(clean_user(home, task, true)), None),
            Executor::Root(task) => estimate_root(task),
            Executor::Docker(_) => continue,
        };
        m.insert(d.id, est);
    }
    m
}

fn estimate_root(task: &str) -> Estimate {
    let dry = |p: &str, age: Option<Duration>, excl: &[&str]| {
        fs_clean::delete_older_than(Path::new(p), age, excl, true).bytes
    };
    match task {
        "apt-clean" => (
            Some(dry("/var/cache/apt/archives", None, &["lock", "partial"])),
            None,
        ),
        "journal-vacuum" => {
            let size = dry("/var/log/journal", None, &[]);
            (Some(size.saturating_sub(500 * 1024 * 1024)), None)
        }
        "tmp-old" => (
            Some(
                dry(
                    "/tmp",
                    Some(10 * DAY),
                    &[".X11-unix", "systemd-private-", "snap-private-tmp"],
                ) + dry("/var/tmp", Some(30 * DAY), &["systemd-private-"]),
            ),
            Some("Solo cuenta lo que tu usuario puede ver".into()),
        ),
        "crash-dumps" => (Some(dry("/var/crash", None, &[])), None),
        "rotated-logs" => (Some(rotated_logs_size()), None),
        "snap-old-revisions" => (Some(snap_disabled_size()), None),
        "dpkg-residual" => {
            let n = fs::read_to_string("/var/lib/dpkg/status")
                .map(|s| s.matches("Status: deinstall ok config-files").count())
                .unwrap_or(0);
            (
                Some(0),
                Some(format!("{n} paquetes con configuración residual")),
            )
        }
        _ => (None, Some("Se calcula al ejecutar".into())),
    }
}

fn rotated_logs_size() -> u64 {
    walkdir::WalkDir::new("/var/log")
        .max_depth(3)
        .into_iter()
        .flatten()
        .filter(|e| e.file_type().is_file() && !e.path().starts_with("/var/log/journal"))
        .filter(|e| fs_clean::is_rotated_log(&e.file_name().to_string_lossy()))
        .filter_map(|e| e.metadata().ok())
        .filter(|m| {
            m.modified()
                .ok()
                .and_then(|t| t.elapsed().ok())
                .is_some_and(|d| d >= 7 * DAY)
        })
        .map(|m| m.len())
        .sum()
}

/// Tamaño de los .snap que no son la revisión actual de su paquete.
fn snap_disabled_size() -> u64 {
    let Ok(entries) = fs::read_dir("/var/lib/snapd/snaps") else {
        return 0;
    };
    entries
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let stem = name.strip_suffix(".snap")?;
            let (pkg, rev) = stem.rsplit_once('_')?;
            let current = fs::read_link(Path::new("/snap").join(pkg).join("current")).ok()?;
            (current.to_string_lossy() != rev)
                .then(|| e.metadata().ok().map(|m| m.len()))
                .flatten()
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extension_dir_parsing() {
        assert_eq!(
            split_extension_dir("ms-python.python-2024.4.1"),
            Some(("ms-python.python".into(), vec![2024, 4, 1]))
        );
        assert_eq!(
            split_extension_dir("rust-lang.rust-analyzer-0.3.2-linux-x64"),
            Some(("rust-lang.rust-analyzer-linux-x64".into(), vec![0, 3, 2]))
        );
        assert_eq!(split_extension_dir("extensions.json"), None);
        assert_eq!(split_extension_dir(".obsolete"), None);
    }

    #[test]
    fn keeps_latest_ide_version() {
        let home = std::env::temp_dir().join(format!("at-ide-{}", std::process::id()));
        for d in [
            "AndroidStudio2026.1.1",
            "AndroidStudio2026.2.2",
            "PyCharm2026.1",
            "consentOptions",
        ] {
            fs::create_dir_all(home.join(".config/Google").join(d)).unwrap();
        }
        let old = old_ide_dirs(&home);
        assert_eq!(old, [home.join(".config/Google/AndroidStudio2026.1.1")]);
        fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn every_root_item_maps_to_helper_task() {
        for d in DEFS {
            if let Executor::Root(task) = d.executor {
                assert!(crate::helper::RootTask::parse(task).is_ok(), "{task}");
                assert_eq!(d.id, task, "el id debe coincidir con la tarea del helper");
            }
        }
    }
}

//! Detección de gestores de versiones (mise, asdf, nvm, fnm, Volta, SDKMAN,
//! jEnv, pyenv, uv, conda, rustup, goenv, rbenv) y de conflictos entre ellos.
//!
//! Hay conflicto cuando dos gestores que se activan en la shell controlan el
//! mismo lenguaje: el último que se carga en `~/.bashrc` gana y el otro deja
//! versiones «fantasma» en el PATH (causa típica de errores difíciles de ver).

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;

use super::common::{home, subdirs};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ManagerInfo {
    pub id: &'static str,
    pub name: &'static str,
    /// Lenguajes con al menos una versión instalada por este gestor.
    pub languages: Vec<String>,
    pub versions: usize,
    /// ¿Se activa al abrir una terminal? (aparece en los archivos de la shell)
    pub active_in_shell: bool,
    pub path: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ManagerConflict {
    pub language: String,
    pub managers: Vec<&'static str>,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ManagersReport {
    pub managers: Vec<ManagerInfo>,
    pub conflicts: Vec<ManagerConflict>,
}

/// Cómo se reconoce cada gestor.
struct Spec {
    id: &'static str,
    name: &'static str,
    /// Carpetas o binarios cuya existencia indica que está instalado.
    markers: &'static [&'static str],
    /// Dónde están sus versiones: `Lang(dir)` (un lenguaje fijo) o `PerTool(dir)`
    /// (subcarpeta por herramienta, como mise o SDKMAN).
    installs: Installs,
    /// Texto que aparece en los archivos de la shell cuando se activa.
    shell_hooks: &'static [&'static str],
}

enum Installs {
    Lang(&'static str, &'static str),
    PerTool(&'static str),
}

const SPECS: &[Spec] = &[
    Spec {
        id: "mise",
        name: "mise",
        markers: &["/usr/bin/mise", "~/.local/bin/mise"],
        installs: Installs::PerTool("~/.local/share/mise/installs"),
        shell_hooks: &["mise activate", "mise/shims"],
    },
    Spec {
        id: "asdf",
        name: "asdf",
        markers: &["~/.asdf", "/usr/bin/asdf"],
        installs: Installs::PerTool("~/.asdf/installs"),
        shell_hooks: &["asdf.sh", ".asdf/shims", "asdf/shims"],
    },
    Spec {
        id: "nvm",
        name: "nvm",
        markers: &["~/.nvm/nvm.sh"],
        installs: Installs::Lang("node", "~/.nvm/versions/node"),
        shell_hooks: &["nvm.sh"],
    },
    Spec {
        id: "fnm",
        name: "fnm",
        markers: &["~/.local/share/fnm", "~/.fnm"],
        installs: Installs::Lang("node", "~/.local/share/fnm/node-versions"),
        shell_hooks: &["fnm env"],
    },
    Spec {
        id: "volta",
        name: "Volta",
        markers: &["~/.volta"],
        installs: Installs::Lang("node", "~/.volta/tools/image/node"),
        shell_hooks: &["VOLTA_HOME", ".volta/bin"],
    },
    Spec {
        id: "sdkman",
        name: "SDKMAN!",
        markers: &["~/.sdkman"],
        installs: Installs::PerTool("~/.sdkman/candidates"),
        shell_hooks: &["sdkman-init.sh"],
    },
    Spec {
        id: "jenv",
        name: "jEnv",
        markers: &["~/.jenv"],
        installs: Installs::Lang("java", "~/.jenv/versions"),
        shell_hooks: &["jenv init"],
    },
    Spec {
        id: "pyenv",
        name: "pyenv",
        markers: &["~/.pyenv"],
        installs: Installs::Lang("python", "~/.pyenv/versions"),
        shell_hooks: &["pyenv init"],
    },
    Spec {
        id: "uv",
        name: "uv",
        markers: &["~/.local/share/uv/python"],
        installs: Installs::Lang("python", "~/.local/share/uv/python"),
        shell_hooks: &[],
    },
    Spec {
        id: "conda",
        name: "conda",
        markers: &["~/miniconda3", "~/anaconda3", "~/miniforge3"],
        installs: Installs::Lang("python", "~/miniconda3/envs"),
        shell_hooks: &["conda initialize", "conda.sh"],
    },
    Spec {
        id: "rustup",
        name: "rustup",
        markers: &["~/.rustup"],
        installs: Installs::Lang("rust", "~/.rustup/toolchains"),
        shell_hooks: &[".cargo/env"],
    },
    Spec {
        id: "goenv",
        name: "goenv",
        markers: &["~/.goenv"],
        installs: Installs::Lang("go", "~/.goenv/versions"),
        shell_hooks: &["goenv init"],
    },
    Spec {
        id: "rbenv",
        name: "rbenv",
        markers: &["~/.rbenv"],
        installs: Installs::Lang("ruby", "~/.rbenv/versions"),
        shell_hooks: &["rbenv init"],
    },
];

fn expand(p: &str, home: &Path) -> PathBuf {
    match p.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None => PathBuf::from(p),
    }
}

/// Nombre de lenguaje común para los nombres de herramienta de cada gestor.
fn language_of(tool: &str) -> String {
    match tool {
        "nodejs" => "node",
        "golang" => "go",
        "python3" => "python",
        t => t,
    }
    .to_owned()
}

/// Contenido de los archivos de inicio de la shell (sigue enlaces de dotfiles).
fn shell_init_text(home: &Path) -> String {
    let mut files: Vec<PathBuf> = [
        ".bashrc",
        ".bash_profile",
        ".profile",
        ".zshrc",
        ".zprofile",
        ".zshenv",
        ".config/fish/config.fish",
    ]
    .iter()
    .map(|f| home.join(f))
    .collect();
    for dir in [
        ".config/bash",
        ".bashrc.d",
        ".config/fish/conf.d",
        ".zshrc.d",
    ] {
        files.extend(
            fs::read_dir(home.join(dir))
                .into_iter()
                .flatten()
                .flatten()
                .map(|e| e.path()),
        );
    }
    files
        .iter()
        .filter_map(|f| fs::read_to_string(f).ok())
        .flat_map(|c| {
            // Ignorar líneas comentadas
            c.lines()
                .filter(|l| !l.trim_start().starts_with('#'))
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn version_dirs(dir: &Path) -> Vec<PathBuf> {
    subdirs(dir)
        .into_iter()
        .filter(|d| {
            !d.file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with('.'))
                && !fs::symlink_metadata(d).is_ok_and(|m| m.file_type().is_symlink())
        })
        .collect()
}

pub fn detect() -> ManagersReport {
    detect_in(&home())
}

fn detect_in(home: &Path) -> ManagersReport {
    let shell = shell_init_text(home);
    let mut managers = Vec::new();
    for spec in SPECS {
        let Some(found) = spec
            .markers
            .iter()
            .map(|m| expand(m, home))
            .find(|p| p.exists())
        else {
            continue;
        };
        let mut langs: BTreeMap<String, usize> = BTreeMap::new();
        match &spec.installs {
            Installs::Lang(lang, dir) => {
                let n = version_dirs(&expand(dir, home)).len();
                if n > 0 {
                    langs.insert((*lang).to_owned(), n);
                }
            }
            Installs::PerTool(dir) => {
                for tool in version_dirs(&expand(dir, home)) {
                    let n = version_dirs(&tool).len();
                    if n > 0 {
                        let name = tool
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default();
                        *langs.entry(language_of(&name)).or_default() += n;
                    }
                }
            }
        }
        managers.push(ManagerInfo {
            id: spec.id,
            name: spec.name,
            versions: langs.values().sum(),
            languages: langs.into_keys().collect(),
            active_in_shell: spec.shell_hooks.iter().any(|h| shell.contains(h)),
            path: found.display().to_string(),
        });
    }

    // Conflictos: el mismo lenguaje en dos o más gestores activos en la shell.
    let mut by_lang: BTreeMap<String, Vec<&ManagerInfo>> = BTreeMap::new();
    for m in managers.iter().filter(|m| m.active_in_shell) {
        for l in &m.languages {
            by_lang.entry(l.clone()).or_default().push(m);
        }
    }
    let conflicts = by_lang
        .into_iter()
        .filter(|(_, ms)| ms.len() > 1)
        .map(|(language, ms)| {
            let names: Vec<&str> = ms.iter().map(|m| m.name).collect();
            ManagerConflict {
                message: format!(
                    "{language} lo gestionan {} a la vez: gana el último que se carga en tu shell y el otro deja versiones en el PATH. Desactiva uno de ellos en tu ~/.bashrc.",
                    names.join(" y ")
                ),
                managers: ms.iter().map(|m| m.id).collect(),
                language,
            }
        })
        .collect();
    ManagersReport {
        managers,
        conflicts,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mkdirs(base: &Path, dirs: &[&str]) {
        for d in dirs {
            fs::create_dir_all(base.join(d)).unwrap();
        }
    }

    #[test]
    fn detects_managers_and_conflicts() {
        let home = std::env::temp_dir().join(format!("at-mgr-{}", std::process::id()));
        mkdirs(
            &home,
            &[
                ".nvm/versions/node/v20.1.0",
                ".nvm/versions/node/v22.0.0",
                ".local/share/mise/installs/node/24.1.0",
                ".local/share/mise/installs/java/temurin-17",
                ".pyenv/versions/3.12.1",
            ],
        );
        fs::write(home.join(".nvm/nvm.sh"), "").unwrap();
        fs::create_dir_all(home.join(".local/bin")).unwrap();
        fs::write(home.join(".local/bin/mise"), "").unwrap();
        fs::write(
            home.join(".bashrc"),
            "eval \"$(mise activate bash)\"\n. \"$NVM_DIR/nvm.sh\"\n# eval \"$(pyenv init -)\"\n",
        )
        .unwrap();

        let r = detect_in(&home);
        let nvm = r.managers.iter().find(|m| m.id == "nvm").unwrap();
        assert_eq!((nvm.versions, nvm.active_in_shell), (2, true));
        let mise = r.managers.iter().find(|m| m.id == "mise").unwrap();
        assert_eq!(mise.languages, ["java", "node"]);
        // pyenv está instalado pero su activación está comentada: no hay conflicto con él
        assert!(
            !r.managers
                .iter()
                .find(|m| m.id == "pyenv")
                .unwrap()
                .active_in_shell
        );
        assert_eq!(r.conflicts.len(), 1);
        assert_eq!(r.conflicts[0].language, "node");
        assert_eq!(r.conflicts[0].managers, ["mise", "nvm"]);
        fs::remove_dir_all(&home).unwrap();
    }
}

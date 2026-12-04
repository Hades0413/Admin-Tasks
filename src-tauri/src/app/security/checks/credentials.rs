use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use regex::RegexSet;
use walkdir::WalkDir;

use super::{CAT_CREDENTIALS, display_path, meta, mode, read_limited, readable_by_others};
use crate::app::security::{ScanContext, SecurityCheck};
use crate::domain::security::{Finding, Severity};

const MAX_KEY_BYTES: u64 = 64 * 1024;
const MAX_HISTORY_BYTES: u64 = 32 * 1024 * 1024;
const MAX_ENV_RESULTS: usize = 200;
const MAX_WALK_ENTRIES: usize = 400_000;

// ── Claves SSH ──────────────────────────────────────────────────

pub struct SshKeys;

#[derive(Debug, PartialEq, Eq)]
enum KeyProtection {
    Encrypted,
    Plain,
    Unknown,
}

/// Determina si una clave privada tiene passphrase sin necesidad de descifrarla.
fn key_protection(pem: &str) -> KeyProtection {
    if pem.contains("BEGIN OPENSSH PRIVATE KEY") {
        let body: String = pem.lines().filter(|l| !l.starts_with("-----")).collect();
        let Ok(raw) = STANDARD.decode(body.trim()) else {
            return KeyProtection::Unknown;
        };
        const MAGIC: &[u8] = b"openssh-key-v1\0";
        let Some(rest) = raw.strip_prefix(MAGIC) else {
            return KeyProtection::Unknown;
        };
        let Some(len) = rest
            .get(..4)
            .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize)
        else {
            return KeyProtection::Unknown;
        };
        return match rest.get(4..4 + len) {
            Some(b"none") => KeyProtection::Plain,
            Some(_) => KeyProtection::Encrypted,
            None => KeyProtection::Unknown,
        };
    }
    if pem.contains("BEGIN ENCRYPTED PRIVATE KEY") || pem.contains("Proc-Type: 4,ENCRYPTED") {
        return KeyProtection::Encrypted;
    }
    if pem.contains("PRIVATE KEY-----") {
        return KeyProtection::Plain;
    }
    KeyProtection::Unknown
}

impl SecurityCheck for SshKeys {
    meta!("ssh-keys", CAT_CREDENTIALS, "Claves SSH privadas");

    fn run(&self, ctx: &ScanContext) -> Vec<Finding> {
        let dir = ctx.home.join(".ssh");
        let Ok(entries) = fs::read_dir(&dir) else {
            return vec![self.finding().pass("No hay carpeta ~/.ssh")];
        };

        let mut plain = Vec::new();
        let mut loose = Vec::new();
        if mode(&dir).is_some_and(|m| m & 0o077 != 0) {
            loose.push("~/.ssh (debería ser 700)".to_owned());
        }
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(content) = read_limited(&path, MAX_KEY_BYTES) else {
                continue;
            };
            if !content.contains("PRIVATE KEY-----") {
                continue;
            }
            let shown = display_path(&path, &ctx.home);
            if key_protection(&content) == KeyProtection::Plain {
                plain.push(shown.clone());
            }
            if mode(&path).is_some_and(|m| m & 0o077 != 0) {
                loose.push(format!("{shown} (debería ser 600)"));
            }
        }

        let mut out = Vec::new();
        if !plain.is_empty() {
            let cmds: Vec<String> = plain
                .iter()
                .map(|p| format!("ssh-keygen -p -f {p}"))
                .collect();
            out.push(
                self.finding()
                    .fail(Severity::High, format!("{} claves privadas sin passphrase", plain.len()))
                    .details(plain)
                    .remediation("Si alguien copia la clave puede usarla directamente. Añade una passphrase: no tendrás que escribirla cada vez, tu agente SSH (el de GNOME, KeePassXC u ssh-agent) la recuerda durante la sesión.")
                    .commands(cmds),
            );
        }
        if !loose.is_empty() {
            out.push(
                Finding::new("ssh-permissions", CAT_CREDENTIALS, "Permisos de ~/.ssh")
                    .fail(
                        Severity::High,
                        "Claves o carpeta SSH legibles por otros usuarios",
                    )
                    .details(loose)
                    .commands([
                        "chmod 700 ~/.ssh",
                        "chmod 600 ~/.ssh/id_*",
                        "chmod 644 ~/.ssh/*.pub",
                    ])
                    .fix("ssh-permissions", "Corregir permisos"),
            );
        }
        if out.is_empty() {
            out.push(
                self.finding()
                    .pass("Todas las claves privadas están protegidas y con permisos correctos"),
            );
        }
        out
    }
}

// ── Credenciales de Git ─────────────────────────────────────────

pub struct GitCredentials;

impl SecurityCheck for GitCredentials {
    meta!(
        "git-credentials",
        CAT_CREDENTIALS,
        "Credenciales de Git en texto plano"
    );

    fn run(&self, ctx: &ScanContext) -> Vec<Finding> {
        let store_file = ctx.home.join(".git-credentials");
        let configs = [
            ctx.home.join(".gitconfig"),
            ctx.home.join(".config/git/config"),
        ];
        let uses_store = configs
            .iter()
            .filter_map(|p| read_limited(p, 1024 * 1024))
            .any(|c| {
                c.lines().any(|l| {
                    let l = l.trim().replace(' ', "");
                    l.starts_with("helper=store")
                })
            });

        let mut details = Vec::new();
        if uses_store {
            details.push("credential.helper = store".to_owned());
        }
        if let Some(content) = read_limited(&store_file, 1024 * 1024) {
            let count = content.lines().filter(|l| l.contains('@')).count();
            details.push(format!(
                "~/.git-credentials contiene {count} credenciales en claro"
            ));
        }
        if details.is_empty() {
            return vec![
                self.finding()
                    .pass("Git no guarda contraseñas ni tokens en texto plano"),
            ];
        }
        vec![self
            .finding()
            .fail(Severity::High, "Los tokens de Git se guardan sin cifrar en tu carpeta personal")
            .details(details)
            .remediation("Usa el llavero del sistema (libsecret) o `gh auth setup-git`, y después borra el archivo y revoca los tokens antiguos.")
            .commands([
                "git config --global credential.helper /usr/share/doc/git/contrib/credential/libsecret/git-credential-libsecret",
                "shred -u ~/.git-credentials",
            ])]
    }
}

// ── Archivos .env ───────────────────────────────────────────────

pub struct EnvFiles;

impl EnvFiles {
    fn is_env_file(name: &str) -> bool {
        let lower = name.to_ascii_lowercase();
        (lower == ".env" || lower.starts_with(".env."))
            && !["example", "sample", "template", "dist", "defaults"]
                .iter()
                .any(|s| lower.ends_with(s))
    }

    pub(crate) fn scan(
        roots: &[PathBuf],
        depth: usize,
        skip: &[String],
    ) -> (Vec<(PathBuf, u32)>, bool) {
        let mut found = Vec::new();
        let mut visited = 0usize;
        for root in roots {
            let walker = WalkDir::new(root)
                .max_depth(depth)
                .follow_links(false)
                .into_iter()
                .filter_entry(|e| {
                    !(e.file_type().is_dir()
                        && e.depth() > 0
                        && e.file_name()
                            .to_str()
                            .is_some_and(|n| skip.iter().any(|s| s == n)))
                });
            for entry in walker.flatten() {
                visited += 1;
                if visited > MAX_WALK_ENTRIES || found.len() >= MAX_ENV_RESULTS {
                    return (found, true);
                }
                if !entry.file_type().is_file() {
                    continue;
                }
                let Some(name) = entry.file_name().to_str() else {
                    continue;
                };
                if Self::is_env_file(name)
                    && let Some(m) = mode(entry.path()).filter(|m| readable_by_others(*m))
                {
                    found.push((entry.into_path(), m));
                }
            }
        }
        (found, false)
    }
}

impl SecurityCheck for EnvFiles {
    meta!(
        "env-files",
        CAT_CREDENTIALS,
        "Archivos .env legibles por otros usuarios"
    );

    fn run(&self, ctx: &ScanContext) -> Vec<Finding> {
        let roots = ctx.settings.resolved_scan_roots(&ctx.home);
        let (found, truncated) =
            Self::scan(&roots, ctx.settings.max_scan_depth, &ctx.settings.skip_dirs);
        let scanned = roots
            .iter()
            .map(|r| display_path(r, &ctx.home))
            .collect::<Vec<_>>()
            .join(", ");

        if found.is_empty() {
            return vec![
                self.finding()
                    .pass(format!("Ningún .env con permisos laxos en: {scanned}")),
            ];
        }
        let production = found
            .iter()
            .any(|(p, _)| p.to_string_lossy().to_lowercase().contains("prod"));
        let mut details: Vec<String> = found
            .iter()
            .map(|(p, m)| format!("{} ({:o})", display_path(p, &ctx.home), m))
            .collect();
        if truncated {
            details.push("… búsqueda truncada; ajusta scan_roots en settings.toml".into());
        }
        let roots_arg = roots
            .iter()
            .map(|r| format!("'{}'", r.display()))
            .collect::<Vec<_>>()
            .join(" ");
        vec![self
            .finding()
            .fail(
                if production { Severity::High } else { Severity::Medium },
                format!("{} archivos .env pueden ser leídos por cualquier usuario del sistema", found.len()),
            )
            .details(details)
            .remediation("Restringe los .env a tu usuario (600). Revisado en: ".to_owned() + &scanned)
            .fix("env-permissions", "Restringir a 600")
            .commands([format!(
                "find {roots_arg} -name '.env*' ! -name '*.example' ! -path '*/node_modules/*' -type f -exec chmod 600 {{}} +"
            )])]
    }
}

// ── Secretos en historiales de shell ────────────────────────────

pub struct HistorySecrets;

const SECRET_PATTERNS: [(&str, &str, Severity); 10] = [
    (
        "Clave de Anthropic",
        r"sk-ant-[A-Za-z0-9_\-]{20,}",
        Severity::Critical,
    ),
    (
        "Clave de OpenAI",
        r"\bsk-(proj-|svcacct-)?[A-Za-z0-9]{32,}",
        Severity::Critical,
    ),
    (
        "Token de GitHub",
        r"\b(gh[pousr]_[A-Za-z0-9]{30,}|github_pat_[A-Za-z0-9_]{40,})",
        Severity::Critical,
    ),
    (
        "Clave de AWS",
        r"\b(AKIA|ASIA)[0-9A-Z]{16}\b",
        Severity::Critical,
    ),
    (
        "Token de Slack",
        r"\bxox[abprs]-[A-Za-z0-9-]{10,}",
        Severity::Critical,
    ),
    (
        "Clave de Google",
        r"\bAIza[0-9A-Za-z_\-]{35}\b",
        Severity::Critical,
    ),
    (
        "Clave privada",
        r"-----BEGIN [A-Z ]*PRIVATE KEY-----",
        Severity::Critical,
    ),
    (
        "Variable con secreto",
        r#"(?i)\b[A-Z0-9_]*(API_?KEY|TOKEN|SECRET|PASSWORD|PASSWD|PWD)[A-Z0-9_]*\s*=\s*['"]?[^\s'"$]{8,}"#,
        Severity::High,
    ),
    (
        "Contraseña en línea de comandos",
        r"(?i)(\b(mysql|mariadb|mysqldump)\b.*\s-p[^\s-]\S{2,}|\bsshpass\s+-p\s*\S+|--password[= ]\S{3,})",
        Severity::High,
    ),
    (
        "URL con credenciales",
        r"\b[a-z][a-z0-9+.-]*://[^\s:/@]+:[^\s/@]{3,}@",
        Severity::High,
    ),
];

pub(crate) fn secret_set() -> &'static RegexSet {
    static SET: OnceLock<RegexSet> = OnceLock::new();
    SET.get_or_init(|| {
        RegexSet::new(SECRET_PATTERNS.iter().map(|(_, re, _)| *re)).expect("patrones válidos")
    })
}

/// Devuelve (línea, índice de patrón) sin conservar el valor secreto.
fn scan_secrets(content: &str) -> Vec<(usize, usize)> {
    let set = secret_set();
    content
        .lines()
        .enumerate()
        .filter_map(|(i, line)| set.matches(line).iter().next().map(|p| (i + 1, p)))
        .collect()
}

impl SecurityCheck for HistorySecrets {
    meta!(
        "history-secrets",
        CAT_CREDENTIALS,
        "Secretos en el historial de comandos"
    );

    fn run(&self, ctx: &ScanContext) -> Vec<Finding> {
        let files = [
            ".bash_history",
            ".zsh_history",
            ".local/share/fish/fish_history",
            ".python_history",
            ".mysql_history",
            ".psql_history",
            ".node_repl_history",
            ".sqlite_history",
        ];
        let mut details = Vec::new();
        let mut worst: Option<Severity> = None;
        let mut deletes = Vec::new();

        for rel in files {
            let path: PathBuf = ctx.home.join(rel);
            let Some(content) = read_limited(&path, MAX_HISTORY_BYTES) else {
                continue;
            };
            let hits = scan_secrets(&content);
            for &(line, pattern) in hits.iter().take(25) {
                let (label, _, sev) = SECRET_PATTERNS[pattern];
                worst = Some(worst.map_or(sev, |w| w.min(sev)));
                details.push(format!("~/{rel}: línea {line} · {label}"));
            }
            if hits.len() > 25 {
                details.push(format!(
                    "~/{rel}: … y {} coincidencias más",
                    hits.len() - 25
                ));
            }
            if !hits.is_empty() {
                let lines: Vec<String> = hits.iter().map(|(l, _)| format!("{l}d")).collect();
                deletes.push(format!("sed -i '{}' ~/{rel}", lines.join(";")));
            }
        }

        let Some(severity) = worst else {
            return vec![
                self.finding()
                    .pass("No se encontraron tokens ni contraseñas en los historiales"),
            ];
        };
        let mut commands = deletes;
        commands.push("echo 'HISTCONTROL=ignoreboth' >> ~/.bashrc".into());
        vec![self
            .finding()
            .fail(severity, format!("{} posibles secretos en historiales (no se muestran sus valores)", details.len()))
            .details(details)
            .remediation("Rota primero las claves afectadas en su proveedor; después borra esas líneas. Con HISTCONTROL=ignoreboth, un comando que empieza por espacio no se guarda.")
            .commands(commands)
            .fix("history-clean", "Borrar esas líneas")]
    }
}

// ── Archivos de credenciales de herramientas ────────────────────

pub struct SensitiveFiles;

impl SecurityCheck for SensitiveFiles {
    meta!(
        "sensitive-files",
        CAT_CREDENTIALS,
        "Permisos de archivos de credenciales"
    );

    fn run(&self, ctx: &ScanContext) -> Vec<Finding> {
        let candidates = [
            ".netrc",
            ".pgpass",
            ".my.cnf",
            ".aws/credentials",
            ".docker/config.json",
            ".npmrc",
            ".pypirc",
            ".kube/config",
            ".config/gh/hosts.yml",
            ".git-credentials",
            ".vault-token",
            ".terraformrc",
            ".config/rclone/rclone.conf",
            ".s3cfg",
            ".gnupg",
        ];
        let mut loose = Vec::new();
        for rel in candidates {
            let path: &Path = &ctx.home.join(rel);
            if let Some(m) = mode(path).filter(|m| m & 0o077 != 0) {
                loose.push(format!("~/{rel} ({m:o})"));
            }
        }

        let mut out = Vec::new();
        if !loose.is_empty() {
            out.push(
                self.finding()
                    .fail(
                        Severity::Medium,
                        format!(
                            "{} archivos con credenciales accesibles por otros usuarios",
                            loose.len()
                        ),
                    )
                    .details(loose)
                    .remediation("Ajusta los permisos a 600 (archivos) o 700 (carpetas).")
                    .commands(["chmod 600 <archivo>", "chmod 700 ~/.gnupg"])
                    .fix("sensitive-permissions", "Corregir permisos"),
            );
        }

        let docker_cfg = ctx.home.join(".docker/config.json");
        if let Some(cfg) = read_limited(&docker_cfg, 1024 * 1024) {
            let plaintext = cfg.contains("\"auth\"") && !cfg.contains("credsStore");
            if plaintext {
                out.push(
                    Finding::new("docker-plain-auth", CAT_CREDENTIALS, "Credenciales de registros Docker")
                        .fail(Severity::Medium, "~/.docker/config.json guarda usuario y contraseña solo en base64")
                        .remediation("Instala el ayudante de credenciales (paquete golang-docker-credential-helpers), añade «\"credsStore\": \"secretservice\"» a ~/.docker/config.json y vuelve a iniciar sesión con `docker logout` y `docker login`: la contraseña pasa al llavero cifrado."),
                );
            }
        }
        if out.is_empty() {
            out.push(
                self.finding()
                    .pass("Los archivos de credenciales tienen permisos restrictivos"),
            );
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_plain_and_encrypted_openssh_keys() {
        // Cabecera openssh-key-v1 + ciphername "none" / "aes256-ctr".
        let build = |cipher: &[u8]| {
            let mut raw = b"openssh-key-v1\0".to_vec();
            raw.extend((cipher.len() as u32).to_be_bytes());
            raw.extend(cipher);
            format!(
                "-----BEGIN OPENSSH PRIVATE KEY-----\n{}\n-----END OPENSSH PRIVATE KEY-----",
                STANDARD.encode(raw)
            )
        };
        assert_eq!(key_protection(&build(b"none")), KeyProtection::Plain);
        assert_eq!(
            key_protection(&build(b"aes256-ctr")),
            KeyProtection::Encrypted
        );
        assert_eq!(
            key_protection("-----BEGIN RSA PRIVATE KEY-----\nProc-Type: 4,ENCRYPTED\n"),
            KeyProtection::Encrypted
        );
        assert_eq!(
            key_protection("-----BEGIN RSA PRIVATE KEY-----\nMIIE"),
            KeyProtection::Plain
        );
    }

    #[test]
    fn env_file_names() {
        assert!(EnvFiles::is_env_file(".env"));
        assert!(EnvFiles::is_env_file(".env.prod"));
        assert!(!EnvFiles::is_env_file(".env.example"));
        assert!(!EnvFiles::is_env_file("env"));
    }

    #[test]
    fn finds_secrets_without_values() {
        let history = "ls -la\nexport ANTHROPIC_API_KEY=sk-ant-api03-abcdefghijklmnopqrstuvwxyz\ngit status\nmysql -u root -pSuperSecreta1\ncurl https://user:hunter22@example.com\nexport PATH=$PATH:/x";
        let hits = scan_secrets(history);
        let lines: Vec<usize> = hits.iter().map(|h| h.0).collect();
        assert_eq!(lines, [2, 4, 5]);
        assert_eq!(SECRET_PATTERNS[hits[0].1].0, "Clave de Anthropic");
    }

    #[test]
    fn ignores_harmless_commands() {
        assert!(
            scan_secrets("echo $TOKEN\nexport PASSWORD=$(pass show x)\nmysql -u root -p")
                .is_empty()
        );
    }
}

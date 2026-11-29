//! Asistente de instalación con IA (Claude, ChatGPT, Gemini u Ollama local).
//!
//! La IA recibe el contexto del equipo (sin secretos) y devuelve un **plan
//! estructurado** con acciones de una lista cerrada. Admin Tasks valida cada
//! paso (¿existe el paquete?, ¿el Flatpak está en Flathub?) y solo ejecuta lo
//! validado y aprobado por el usuario, con los mecanismos seguros de siempre.
//! Cualquier otra cosa («manual») se muestra como texto: nunca se ejecuta.
//!
//! Las API keys se guardan en el llavero cifrado del escritorio (Secret Service)
//! con `secret-tool`, pasándolas por stdin (nunca en la línea de comandos).

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::app::toolchains::{managers, run_program};
use crate::error::{AppError, AppResult};
use crate::helper::TaskReport;
use crate::infra::keyring;

mod context;
mod execute;
mod providers;
mod validation;

pub use context::*;
pub use execute::*;
pub use providers::*;
pub use validation::*;

pub const PROVIDERS: &[&str] = &["anthropic", "openai", "gemini", "ollama"];
const ANTHROPIC_VERSION: &str = "2026-10-21";
const HTTP_TIMEOUT: Duration = Duration::from_secs(300);

// ── Ajustes ──────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "snake_case")]
pub struct AiSettings {
    pub provider: String,
    pub anthropic_model: String,
    pub openai_model: String,
    pub gemini_model: String,
    pub ollama_model: String,
    pub ollama_url: String,
    /// Anotar lo instalado en estas listas de dotfiles si existen.
    pub dotfiles_dir: String,
}

impl Default for AiSettings {
    fn default() -> Self {
        Self {
            provider: "anthropic".into(),
            anthropic_model: "claude-opus-5-5".into(),
            openai_model: String::new(),
            gemini_model: String::new(),
            ollama_model: String::new(),
            ollama_url: "http://localhost:11434".into(),
            dotfiles_dir: "~/dotfiles".into(),
        }
    }
}

impl AiSettings {
    pub fn sanitized(mut self) -> Self {
        if !PROVIDERS.contains(&self.provider.as_str()) {
            self.provider = "anthropic".into();
        }
        for m in [
            &mut self.anthropic_model,
            &mut self.openai_model,
            &mut self.gemini_model,
            &mut self.ollama_model,
        ] {
            if !valid_model(m) {
                m.clear();
            }
        }
        if !(self.ollama_url.starts_with("http://") || self.ollama_url.starts_with("https://")) {
            self.ollama_url = "http://localhost:11434".into();
        }
        self
    }

    fn model_for(&self, provider: &str) -> &str {
        match provider {
            "anthropic" => &self.anthropic_model,
            "openai" => &self.openai_model,
            "gemini" => &self.gemini_model,
            _ => &self.ollama_model,
        }
    }
}

fn valid_model(m: &str) -> bool {
    m.len() <= 128
        && m.chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-:/".contains(c))
}

// ── Llavero ──────────────────────────────────────────────────────────────────

fn check_provider(p: &str) -> AppResult<()> {
    if PROVIDERS.contains(&p) && p != "ollama" {
        Ok(())
    } else {
        Err(AppError::InvalidInput(format!("proveedor no válido: {p}")))
    }
}

pub fn set_key(provider: &str, key: &str) -> AppResult<()> {
    check_provider(provider)?;
    let key = key.trim();
    if key.is_empty() || key.len() > 512 || key.chars().any(char::is_whitespace) {
        return Err(AppError::InvalidInput(
            "la clave no tiene un formato válido".into(),
        ));
    }
    keyring::store(
        &format!("Admin Tasks: API key de {provider}"),
        &[("service", "admin-tasks"), ("provider", provider)],
        key,
    )
}

fn get_key(provider: &str) -> Option<String> {
    keyring::lookup(&[("service", "admin-tasks"), ("provider", provider)])
}

pub fn delete_key(provider: &str) -> AppResult<()> {
    check_provider(provider)?;
    keyring::clear(&[("service", "admin-tasks"), ("provider", provider)])
}

/// Proveedores con clave guardada (Ollama no necesita clave).
pub fn configured() -> Vec<String> {
    PROVIDERS
        .iter()
        .filter(|p| **p == "ollama" || get_key(p).is_some())
        .map(|p| (*p).to_owned())
        .collect()
}

// ── Plan ─────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PlanStep {
    /// apt_install | flatpak_install | mise_use | manual
    pub action: String,
    pub title: String,
    pub reason: String,
    #[serde(default)]
    pub packages: Vec<String>,
    #[serde(default)]
    pub app_id: String,
    #[serde(default)]
    pub tool: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub commands: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Plan {
    pub summary: String,
    pub steps: Vec<PlanStep>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ValidatedStep {
    pub step: PlanStep,
    /// ok | installed | invalid | manual
    pub status: String,
    pub detail: String,
    pub executable: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AiAnswer {
    pub provider: String,
    pub model: String,
    pub summary: String,
    pub warnings: Vec<String>,
    pub steps: Vec<ValidatedStep>,
    pub input_tokens: u64,
    pub output_tokens: u64,
}

/// Pregunta a la IA y valida el plan que devuelve.
pub async fn ask(settings: &AiSettings, prompt: &str) -> AppResult<AiAnswer> {
    let prompt = prompt.trim();
    if prompt.is_empty() || prompt.len() > 4000 {
        return Err(AppError::InvalidInput(
            "escribe qué quieres instalar (máx. 4000 caracteres)".into(),
        ));
    }
    let provider = settings.provider.as_str();
    let model = settings.model_for(provider);
    if model.is_empty() {
        return Err(AppError::InvalidInput(format!(
            "elige un modelo para {provider} en los ajustes del asistente"
        )));
    }
    let system = format!(
        "{RULES}\n\nContexto del equipo:\n{}",
        tokio::task::spawn_blocking(context)
            .await
            .unwrap_or_default()
    );
    let (raw, input_tokens, output_tokens) =
        call(provider, model, settings, &system, prompt).await?;
    let plan: Plan = serde_json::from_str(raw.trim()).map_err(|e| {
        AppError::Internal(format!(
            "la IA devolvió un plan con formato incorrecto: {e}"
        ))
    })?;
    let mut steps = Vec::new();
    for s in plan.steps.into_iter().take(20) {
        steps.push(validate(s).await);
    }
    Ok(AiAnswer {
        provider: provider.to_owned(),
        model: model.to_owned(),
        summary: plan.summary,
        warnings: plan.warnings,
        steps,
        input_tokens,
        output_tokens,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_only_chat_models() {
        assert!(chat_model("openai", "gpt-4.1-mini"));
        assert!(chat_model("openai", "o3"));
        assert!(!chat_model("openai", "text-embedding-3-small"));
        assert!(!chat_model("openai", "gpt-4o-mini-tts"));
        assert!(!chat_model("openai", "dall-e-3"));
        assert!(!chat_model("openai", "whisper-1"));
        assert!(chat_model("gemini", "gemini-2.5-pro"));
        assert!(!chat_model("gemini", "gemini-embedding-001"));
        assert!(chat_model("anthropic", "claude-opus-5-5"));
        assert!(chat_model("ollama", "qwen2.5:7b"));
    }

    #[test]
    fn validators() {
        assert!(crate::util::validate::package_name("postgresql-client-16"));
        assert!(!crate::util::validate::package_name("rm -rf"));
        assert!(!crate::util::validate::package_name("-o"));
        assert!(crate::util::validate::flatpak_id("com.getpostman.Postman"));
        assert!(!crate::util::validate::flatpak_id("postman"));
        assert!(!crate::util::validate::flatpak_id("com.x.y;rm"));
        assert!(valid_mise_tool("node") && valid_mise_tool("aqua:hashicorp/terraform"));
        assert!(!valid_mise_tool("--yes") && !valid_mise_tool("../x"));
        assert!(valid_version("temurin-21") && valid_version("22"));
        assert!(!valid_version("1;id") && !valid_version("--x"));
    }

    #[test]
    fn apt_policy_states() {
        assert_eq!(
            parse_apt_policy("vim:\n  Installed: 2:9.1\n  Candidate: 2:9.1\n"),
            "installed"
        );
        assert_eq!(
            parse_apt_policy("htop:\n  Installed: (none)\n  Candidate: 3.3.0\n"),
            "available"
        );
        assert_eq!(parse_apt_policy(""), "missing");
    }

    #[test]
    fn schema_is_strict_compatible() {
        let s = plan_schema();
        let item = &s["properties"]["steps"]["items"];
        // Modo estricto (OpenAI): todos los campos obligatorios y sin propiedades extra
        assert_eq!(
            item["required"].as_array().unwrap().len(),
            item["properties"].as_object().unwrap().len()
        );
        assert_eq!(item["additionalProperties"], false);
        let g = gemini_schema(&s);
        assert_eq!(g["type"], "OBJECT");
        assert!(g.get("additionalProperties").is_none());
        assert_eq!(
            g["properties"]["steps"]["items"]["properties"]["packages"]["items"]["type"],
            "STRING"
        );
    }

    #[test]
    fn plan_parses_and_manual_never_runs() {
        let raw = r#"{"summary":"x","warnings":[],"steps":[{"action":"manual","title":"t","reason":"r","packages":[],"app_id":"","tool":"","version":"","commands":["docker compose up -d"]}]}"#;
        let plan: Plan = serde_json::from_str(raw).unwrap();
        let v = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(validate(plan.steps[0].clone()));
        assert_eq!((v.status.as_str(), v.executable), ("manual", false));
    }
}

#[cfg(test)]
mod machine {
    use super::*;

    fn step(action: &str, packages: &[&str], app_id: &str, tool: &str, version: &str) -> PlanStep {
        PlanStep {
            action: action.into(),
            title: "t".into(),
            reason: "r".into(),
            packages: packages.iter().map(|s| s.to_string()).collect(),
            app_id: app_id.into(),
            tool: tool.into(),
            version: version.into(),
            commands: vec![],
        }
    }

    #[tokio::test]
    #[ignore = "consulta apt, flatpak y Flathub reales: cargo test -- --ignored --nocapture"]
    async fn validates_against_this_machine() {
        for s in [
            step("apt_install", &["htop"], "", "", ""),
            step("apt_install", &["postgresql-client"], "", "", ""),
            step("apt_install", &["paquete-que-no-existe-xyz"], "", "", ""),
            step("flatpak_install", &[], "com.getpostman.Postman", "", ""),
            step("flatpak_install", &[], "org.gimp.GIMP", "", ""),
            step("flatpak_install", &[], "com.no.existe.Nunca", "", ""),
            step("mise_use", &[], "", "go", "1.24"),
        ] {
            let v = validate(s).await;
            println!(
                "{:<16} {:<28} → {:<9} {}",
                v.step.action,
                format!(
                    "{}{}{}",
                    v.step.packages.join(","),
                    v.step.app_id,
                    v.step.tool
                ),
                v.status,
                v.detail
            );
        }
    }
}

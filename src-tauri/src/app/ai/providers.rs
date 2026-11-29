//! Proveedores de IA (Claude, OpenAI, Gemini, Ollama): llamada con salida
//! estructurada y lista de modelos de chat disponibles.

use super::*;

/// Esquema del plan: sin campos opcionales ni nulos para que lo acepten los
/// cuatro proveedores en modo estricto (los no aplicables van vacíos).
pub(super) fn plan_schema() -> Value {
    let string = json!({"type": "string"});
    let strings = json!({"type": "array", "items": {"type": "string"}});
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["summary", "steps", "warnings"],
        "properties": {
            "summary": string,
            "warnings": strings,
            "steps": {
                "type": "array",
                "items": {
                    "type": "object",
                    "additionalProperties": false,
                    "required": ["action", "title", "reason", "packages", "app_id", "tool", "version", "commands"],
                    "properties": {
                        "action": {"type": "string", "enum": ["apt_install", "flatpak_install", "mise_use", "manual"]},
                        "title": string, "reason": string, "packages": strings,
                        "app_id": string, "tool": string, "version": string, "commands": strings
                    }
                }
            }
        }
    })
}

/// Gemini usa un subconjunto de OpenAPI: tipos en mayúsculas y sin additionalProperties.
pub(super) fn gemini_schema(v: &Value) -> Value {
    match v {
        Value::Object(map) => Value::Object(
            map.iter()
                .filter(|(k, _)| k.as_str() != "additionalProperties")
                .map(|(k, val)| {
                    let val = if k == "type" {
                        Value::String(val.as_str().unwrap_or("").to_uppercase())
                    } else {
                        gemini_schema(val)
                    };
                    (k.clone(), val)
                })
                .collect(),
        ),
        Value::Array(a) => Value::Array(a.iter().map(gemini_schema).collect()),
        other => other.clone(),
    }
}

pub(super) fn client() -> AppResult<reqwest::Client> {
    reqwest::Client::builder()
        .timeout(HTTP_TIMEOUT)
        .user_agent("admin-tasks")
        .build()
        .map_err(|e| AppError::Internal(e.to_string()))
}

pub(super) async fn send(req: reqwest::RequestBuilder) -> AppResult<Value> {
    let resp = req
        .send()
        .await
        .map_err(|e| AppError::Internal(format!("sin conexión con el proveedor: {e}")))?;
    let status = resp.status();
    let body: Value = resp.json().await.unwrap_or(Value::Null);
    if !status.is_success() {
        let msg = body
            .pointer("/error/message")
            .and_then(Value::as_str)
            .unwrap_or("error desconocido");
        return Err(AppError::Internal(format!(
            "el proveedor respondió {status}: {msg}"
        )));
    }
    Ok(body)
}

/// Modelos de Claude con respaldo automático del servidor ante rechazos.
pub(super) fn anthropic_supports_fallbacks(model: &str) -> bool {
    [
        "claude-fable-5-2",
        "claude-fable-5-1",
        "claude-opus-5-5",
        "claude-opus-5",
        "claude-sonnet-5-5",
    ]
    .contains(&model)
}

/// Llama al proveedor y devuelve (JSON del plan, tokens de entrada, tokens de salida).
pub(super) async fn call(
    provider: &str,
    model: &str,
    settings: &AiSettings,
    system: &str,
    prompt: &str,
) -> AppResult<(String, u64, u64)> {
    let http = client()?;
    let schema = plan_schema();
    let key = || {
        get_key(provider)
            .ok_or_else(|| AppError::NotFound(format!("API key de {provider}: guárdala primero")))
    };
    match provider {
        "anthropic" => {
            let mut body = json!({
                "model": model,
                "max_tokens": 16000,
                "system": system,
                "messages": [{"role": "user", "content": prompt}],
                "output_config": {"effort": "high", "format": {"type": "json_schema", "schema": schema}},
            });
            let mut req = http
                .post("https://api.anthropic.com/v1/messages")
                .header("x-api-key", key()?)
                .header("anthropic-version", ANTHROPIC_VERSION);
            if anthropic_supports_fallbacks(model) {
                // Si un clasificador rechaza la petición, el servidor la repite en otro modelo.
                body["fallbacks"] = json!("default");
                req = req.header("anthropic-beta", "server-side-fallback-2026-07-01");
            }
            let r = send(req.json(&body)).await?;
            if r["stop_reason"] == "refusal" {
                return Err(AppError::Internal("Claude rechazó la petición".into()));
            }
            let text = r["content"]
                .as_array()
                .and_then(|blocks| blocks.iter().find(|b| b["type"] == "text"))
                .and_then(|b| b["text"].as_str())
                .ok_or_else(|| AppError::Internal("respuesta sin texto".into()))?;
            Ok((
                text.to_owned(),
                r["usage"]["input_tokens"].as_u64().unwrap_or(0),
                r["usage"]["output_tokens"].as_u64().unwrap_or(0),
            ))
        }
        "openai" => {
            let body = json!({
                "model": model,
                "messages": [{"role": "system", "content": system}, {"role": "user", "content": prompt}],
                "response_format": {"type": "json_schema", "json_schema": {"name": "plan", "strict": true, "schema": schema}},
            });
            let r = send(
                http.post("https://api.openai.com/v1/chat/completions")
                    .bearer_auth(key()?)
                    .json(&body),
            )
            .await?;
            let msg = &r["choices"][0]["message"];
            if let Some(refusal) = msg["refusal"].as_str() {
                return Err(AppError::Internal(format!(
                    "el modelo rechazó la petición: {refusal}"
                )));
            }
            let text = msg["content"]
                .as_str()
                .ok_or_else(|| AppError::Internal("respuesta sin texto".into()))?;
            Ok((
                text.to_owned(),
                r["usage"]["prompt_tokens"].as_u64().unwrap_or(0),
                r["usage"]["completion_tokens"].as_u64().unwrap_or(0),
            ))
        }
        "gemini" => {
            let model = model.trim_start_matches("models/");
            let body = json!({
                "systemInstruction": {"parts": [{"text": system}]},
                "contents": [{"role": "user", "parts": [{"text": prompt}]}],
                "generationConfig": {"responseMimeType": "application/json", "responseSchema": gemini_schema(&schema)},
            });
            let url = format!(
                "https://generativelanguage.googleapis.com/v1beta/models/{model}:generateContent"
            );
            let r = send(http.post(url).header("x-goog-api-key", key()?).json(&body)).await?;
            let text = r
                .pointer("/candidates/0/content/parts/0/text")
                .and_then(Value::as_str)
                .ok_or_else(|| {
                    AppError::Internal("respuesta sin texto (¿bloqueada por seguridad?)".into())
                })?;
            Ok((
                text.to_owned(),
                r["usageMetadata"]["promptTokenCount"].as_u64().unwrap_or(0),
                r["usageMetadata"]["candidatesTokenCount"]
                    .as_u64()
                    .unwrap_or(0),
            ))
        }
        _ => {
            let body = json!({
                "model": model,
                "stream": false,
                "format": schema,
                "messages": [{"role": "system", "content": system}, {"role": "user", "content": prompt}],
            });
            let url = format!("{}/api/chat", settings.ollama_url.trim_end_matches('/'));
            let r = send(http.post(url).json(&body)).await?;
            let text = r["message"]["content"]
                .as_str()
                .ok_or_else(|| AppError::Internal("respuesta sin texto".into()))?;
            Ok((
                text.to_owned(),
                r["prompt_eval_count"].as_u64().unwrap_or(0),
                r["eval_count"].as_u64().unwrap_or(0),
            ))
        }
    }
}

/// Modelos disponibles en el proveedor (para elegir en la interfaz).
pub async fn list_models(provider: &str, settings: &AiSettings) -> AppResult<Vec<String>> {
    let http = client()?;
    let key = || {
        get_key(provider)
            .ok_or_else(|| AppError::NotFound(format!("API key de {provider}: guárdala primero")))
    };
    let mut models: Vec<String> = match provider {
        "anthropic" => {
            let r = send(
                http.get("https://api.anthropic.com/v1/models?limit=100")
                    .header("x-api-key", key()?)
                    .header("anthropic-version", ANTHROPIC_VERSION),
            )
            .await?;
            r["data"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|m| m["id"].as_str().map(str::to_owned))
                .collect()
        }
        "openai" => {
            let r = send(
                http.get("https://api.openai.com/v1/models")
                    .bearer_auth(key()?),
            )
            .await?;
            r["data"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|m| m["id"].as_str().map(str::to_owned))
                .collect()
        }
        "gemini" => {
            let r = send(
                http.get("https://generativelanguage.googleapis.com/v1beta/models?pageSize=200")
                    .header("x-goog-api-key", key()?),
            )
            .await?;
            r["models"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|m| {
                    m["supportedGenerationMethods"]
                        .as_array()
                        .is_some_and(|a| a.iter().any(|x| x == "generateContent"))
                })
                .filter_map(|m| {
                    m["name"]
                        .as_str()
                        .map(|n| n.trim_start_matches("models/").to_owned())
                })
                .collect()
        }
        "ollama" => {
            let r = send(http.get(format!(
                "{}/api/tags",
                settings.ollama_url.trim_end_matches('/')
            )))
            .await?;
            r["models"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|m| m["name"].as_str().map(str::to_owned))
                .collect()
        }
        other => {
            return Err(AppError::InvalidInput(format!(
                "proveedor no válido: {other}"
            )));
        }
    };
    models.retain(|m| valid_model(m) && chat_model(provider, m));
    models.sort();
    models.dedup();
    // Los más nuevos primero (los ids suelen llevar versión o fecha).
    models.reverse();
    Ok(models)
}

/// Solo modelos de chat: fuera voz, imágenes, embeddings, moderación…
pub(super) fn chat_model(provider: &str, m: &str) -> bool {
    const NOT_CHAT: &[&str] = &[
        "embed",
        "tts",
        "whisper",
        "dall-e",
        "image",
        "audio",
        "realtime",
        "transcribe",
        "moderation",
        "search",
        "davinci",
        "babbage",
        "instruct",
        "aqa",
        "imagen",
        "veo",
        "computer-use",
        "live",
        "native-audio",
    ];
    let lower = m.to_ascii_lowercase();
    if NOT_CHAT.iter().any(|x| lower.contains(x)) {
        return false;
    }
    match provider {
        "openai" => ["gpt-", "o1", "o3", "o4", "o5", "chatgpt-"]
            .iter()
            .any(|p| lower.starts_with(p)),
        "gemini" => lower.starts_with("gemini"),
        _ => true,
    }
}

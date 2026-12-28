use reqwest::Client;
use serde_json::{json, Value};
use std::time::Duration;

pub const PROVIDERS: [&str; 3] = ["openai", "openrouter", "gemini"];
pub const MAX_TRANSLATION_LINES: usize = 120;

pub fn default_model(provider: &str) -> &'static str {
    match provider {
        "openrouter" => "google/gemini-2.0-flash-001",
        "gemini" => "gemini-2.0-flash",
        _ => "gpt-4o-mini",
    }
}

pub fn normalize_provider(provider: Option<&str>) -> &'static str {
    match provider.map(str::trim) {
        Some("openrouter") => "openrouter",
        Some("gemini") => "gemini",
        _ => "openai",
    }
}

pub fn config_from_preferences(preferences: &Value) -> Value {
    let provider = normalize_provider(preferences["aiProvider"].as_str());
    let api_key = preferences["aiApiKey"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .to_string();
    let model = preferences["aiModel"]
        .as_str()
        .map(str::trim)
        .filter(|model| !model.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| default_model(provider).to_string());
    let target_language = preferences["aiTargetLanguage"]
        .as_str()
        .map(str::trim)
        .filter(|language| !language.is_empty())
        .unwrap_or("English")
        .to_string();
    json!({
        "configured": !api_key.is_empty(),
        "provider": provider,
        "apiKey": api_key,
        "model": model,
        "targetLanguage": target_language
    })
}

pub fn public_config(config: &Value) -> Value {
    json!({
        "configured": config["apiKey"].as_str().is_some_and(|key| !key.trim().is_empty()),
        "provider": config["provider"],
        "model": config["model"],
        "targetLanguage": config["targetLanguage"]
    })
}

pub fn merge_config_input(input: &Value, current: &Value) -> Value {
    let provider = normalize_provider(input["provider"].as_str().or(current["provider"].as_str()));
    let existing_key = current["apiKey"].as_str().unwrap_or_default().trim();
    let submitted_key = input["apiKey"].as_str().unwrap_or_default().trim();
    let api_key = if submitted_key.is_empty() {
        existing_key.to_string()
    } else {
        submitted_key.to_string()
    };
    let model = input["model"]
        .as_str()
        .map(str::trim)
        .filter(|model| !model.is_empty())
        .unwrap_or_else(|| default_model(provider));
    let target_language = input["targetLanguage"]
        .as_str()
        .map(str::trim)
        .filter(|language| !language.is_empty())
        .or_else(|| {
            current["targetLanguage"]
                .as_str()
                .map(str::trim)
                .filter(|language| !language.is_empty())
        })
        .unwrap_or("English");
    json!({
        "configured": !api_key.is_empty(),
        "provider": provider,
        "apiKey": api_key,
        "model": model,
        "targetLanguage": target_language
    })
}

pub async fn translate_lyrics(
    config: &Value,
    lines: &[String],
    override_language: Option<&str>,
) -> Result<Value, String> {
    let api_key = config["apiKey"]
        .as_str()
        .map(str::trim)
        .filter(|key| !key.is_empty())
        .ok_or_else(|| "Configure an AI API key in Settings first.".to_string())?;
    let provider = normalize_provider(config["provider"].as_str());
    let model = config["model"]
        .as_str()
        .map(str::trim)
        .filter(|model| !model.is_empty())
        .unwrap_or_else(|| default_model(provider));
    let target_language = override_language
        .map(str::trim)
        .filter(|language| !language.is_empty())
        .or_else(|| {
            config["targetLanguage"]
                .as_str()
                .map(str::trim)
                .filter(|language| !language.is_empty())
        })
        .unwrap_or("English")
        .to_string();

    let clean_lines: Vec<&str> = lines
        .iter()
        .map(String::as_str)
        .take(MAX_TRANSLATION_LINES)
        .collect();
    if clean_lines.is_empty() {
        return Ok(json!({"translated": [], "language": target_language}));
    }

    let numbered = clean_lines
        .iter()
        .enumerate()
        .map(|(index, line)| format!("{}. {}", index + 1, line))
        .collect::<Vec<_>>()
        .join("\n");
    let prompt = format!(
        "Translate each numbered lyric line naturally into {target_language}. Return ONLY a JSON array of {} strings matching each line index 1-to-1.\n\n{numbered}",
        clean_lines.len()
    );

    let client = Client::builder()
        .timeout(Duration::from_secs(60))
        .user_agent(concat!("TuneRust/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|error| format!("Could not create AI client: {error}"))?;
    let raw = call_llm(&client, provider, api_key, model, &prompt).await?;
    let parsed = extract_translation_array(&raw)?;
    let translated = clean_lines
        .iter()
        .enumerate()
        .map(|(index, original)| {
            parsed
                .get(index)
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| (*original).to_string())
        })
        .collect::<Vec<_>>();
    Ok(json!({
        "translated": translated,
        "language": target_language
    }))
}

async fn call_llm(
    client: &Client,
    provider: &str,
    api_key: &str,
    model: &str,
    prompt: &str,
) -> Result<String, String> {
    if provider == "gemini" {
        let url = format!(
            "https://generativelanguage.googleapis.com/v1beta/models/{}:generateContent?key={}",
            urlencoding(model),
            urlencoding(api_key)
        );
        let response = client
            .post(url)
            .json(&json!({"contents": [{"parts": [{"text": prompt}]}]}))
            .send()
            .await
            .map_err(|error| format!("Gemini request failed: {error}"))?;
        let status = response.status();
        let body: Value = response
            .json()
            .await
            .map_err(|error| format!("Gemini returned invalid JSON: {error}"))?;
        if !status.is_success() {
            return Err(error_message(&body, &format!("Gemini HTTP {status}")));
        }
        return Ok(body
            .pointer("/candidates/0/content/parts/0/text")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string());
    }

    let endpoint = if provider == "openrouter" {
        "https://openrouter.ai/api/v1/chat/completions"
    } else {
        "https://api.openai.com/v1/chat/completions"
    };
    let response = client
        .post(endpoint)
        .bearer_auth(api_key)
        .json(&json!({
            "model": model,
            "temperature": 0.2,
            "messages": [{"role": "user", "content": prompt}]
        }))
        .send()
        .await
        .map_err(|error| format!("AI request failed: {error}"))?;
    let status = response.status();
    let body: Value = response
        .json()
        .await
        .map_err(|error| format!("AI provider returned invalid JSON: {error}"))?;
    if !status.is_success() {
        return Err(error_message(&body, &format!("AI HTTP {status}")));
    }
    Ok(body
        .pointer("/choices/0/message/content")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string())
}

fn error_message(body: &Value, fallback: &str) -> String {
    body.pointer("/error/message")
        .and_then(Value::as_str)
        .or_else(|| body.get("error").and_then(Value::as_str))
        .map(str::to_string)
        .unwrap_or_else(|| fallback.to_string())
}

fn urlencoding(value: &str) -> String {
    url::form_urlencoded::byte_serialize(value.as_bytes()).collect()
}

fn extract_translation_array(raw: &str) -> Result<Vec<Value>, String> {
    let start = raw
        .find('[')
        .ok_or_else(|| "Invalid translation format from model".to_string())?;
    let end = raw
        .rfind(']')
        .filter(|end| *end > start)
        .ok_or_else(|| "Invalid translation format from model".to_string())?;
    let parsed: Value = serde_json::from_str(&raw[start..=end])
        .map_err(|error| format!("Invalid translation JSON from model: {error}"))?;
    parsed
        .as_array()
        .cloned()
        .ok_or_else(|| "Expected a JSON array of translated lyric lines".to_string())
}

#[cfg(test)]
mod tests {
    use super::{
        config_from_preferences, extract_translation_array, merge_config_input, public_config,
    };
    use serde_json::json;

    #[test]
    fn blank_api_key_keeps_existing_key_and_public_config_redacts_it() {
        let current = config_from_preferences(&json!({
            "aiProvider": "openai",
            "aiApiKey": "secret-key",
            "aiModel": "gpt-4o-mini",
            "aiTargetLanguage": "Spanish"
        }));
        let merged = merge_config_input(
            &json!({"provider": "gemini", "apiKey": "  ", "model": "", "targetLanguage": "French"}),
            &current,
        );
        assert_eq!(merged["apiKey"], "secret-key");
        assert_eq!(merged["provider"], "gemini");
        assert_eq!(merged["model"], "gemini-2.0-flash");
        assert_eq!(merged["targetLanguage"], "French");
        assert!(merged["configured"].as_bool().unwrap());
        let public = public_config(&merged);
        assert!(public.get("apiKey").is_none());
        assert_eq!(public["configured"], true);
    }

    #[test]
    fn extracts_json_array_from_markdown_or_prose() {
        let array = extract_translation_array("```json\n[\"hola\", \"mundo\"]\n```").unwrap();
        assert_eq!(array, vec![json!("hola"), json!("mundo")]);
        assert!(extract_translation_array("not json").is_err());
    }
}

use crate::storage::Store;
use reqwest::Client;
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    sync::Mutex,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const API_ENDPOINT: &str = "https://libre.fm/2.0/";
// Libre.fm (GNU FM) accepts any 32-character API key and secret.
const API_KEY: &str = "74756e65727573740000000000000000";
const API_SECRET: &str = "74756e65727573743100000000000000";

#[derive(Clone)]
struct Session {
    username: String,
    key: String,
}

pub struct LibreFmState {
    session: Mutex<Option<Session>>,
}

impl LibreFmState {
    pub fn new(saved_session: Option<(String, String)>) -> Self {
        Self {
            session: Mutex::new(saved_session.map(|(username, key)| Session { username, key })),
        }
    }

    pub fn status(&self) -> Result<Value, String> {
        let session = self.session()?;
        Ok(json!({
            "ok": true,
            "configured": true,
            "connected": session.is_some(),
            "username": session.map(|session| session.username)
        }))
    }

    fn session(&self) -> Result<Option<Session>, String> {
        self.session
            .lock()
            .map(|session| session.clone())
            .map_err(|_| "Libre.fm session lock was poisoned".to_string())
    }

    fn set_session(&self, session: Option<Session>) -> Result<(), String> {
        *self
            .session
            .lock()
            .map_err(|_| "Libre.fm session lock was poisoned".to_string())? = session;
        Ok(())
    }
}

fn http_client() -> Result<Client, String> {
    Client::builder()
        .timeout(Duration::from_secs(20))
        .user_agent(concat!("TuneRust/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|error| format!("Could not create Libre.fm client: {error}"))
}

fn auth_token(username: &str, password: &str) -> String {
    let password_hash = format!("{:x}", md5::compute(password.as_bytes()));
    format!(
        "{:x}",
        md5::compute(format!("{username}{password_hash}").as_bytes())
    )
}

fn api_signature(params: &BTreeMap<String, String>) -> String {
    let mut message = params
        .iter()
        .filter(|(key, _)| key.as_str() != "format" && key.as_str() != "api_sig")
        .map(|(key, value)| format!("{key}{value}"))
        .collect::<String>();
    message.push_str(API_SECRET);
    format!("{:x}", md5::compute(message.as_bytes()))
}

fn required_text<'a>(track: &'a Value, key: &str, label: &str) -> Result<&'a str, String> {
    track
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| format!("Track {label} is required for Libre.fm scrobbling."))
}

fn optional_text<'a>(track: &'a Value, key: &str) -> Option<&'a str> {
    track
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
}

fn duration_seconds(track: &Value) -> Option<u64> {
    track
        .get("duration")
        .and_then(Value::as_f64)
        .filter(|duration| duration.is_finite() && *duration > 0.0)
        .map(|duration| duration.round() as u64)
        .or_else(|| {
            track
                .get("duration_ms")
                .and_then(Value::as_u64)
                .filter(|duration| *duration > 0)
                .map(|duration| duration / 1000)
        })
}

fn base_params(method: &str, session: &Session) -> BTreeMap<String, String> {
    BTreeMap::from([
        ("api_key".to_string(), API_KEY.to_string()),
        ("method".to_string(), method.to_string()),
        ("sk".to_string(), session.key.clone()),
    ])
}

async fn signed_request(mut params: BTreeMap<String, String>) -> Result<Value, String> {
    let signature = api_signature(&params);
    params.insert("api_sig".to_string(), signature);
    params.insert("format".to_string(), "json".to_string());
    let response = http_client()?
        .post(API_ENDPOINT)
        .form(&params)
        .send()
        .await
        .map_err(|error| format!("Could not contact Libre.fm: {error}"))?;
    let status = response.status();
    let body = response.text().await.unwrap_or_default();
    let payload: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
    if let Some(error) = payload.get("error") {
        let message = payload
            .get("message")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|message| !message.is_empty())
            .unwrap_or("The request was rejected.");
        return Err(format!("Libre.fm error {error}: {message}"));
    }
    if !status.is_success() {
        let message = payload
            .get("message")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|message| !message.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| body.trim().chars().take(180).collect());
        return Err(format!(
            "Libre.fm rejected the request (HTTP {status}): {message}"
        ));
    }
    if payload.is_null() {
        return Err("Libre.fm returned an invalid response.".to_string());
    }
    Ok(payload)
}

pub async fn connect(
    state: &LibreFmState,
    store: &Store,
    raw_username: &Value,
    raw_password: &Value,
) -> Result<Value, String> {
    let username = raw_username
        .as_str()
        .map(str::trim)
        .filter(|username| !username.is_empty())
        .ok_or_else(|| "Enter your Libre.fm username.".to_string())?;
    let password = raw_password
        .as_str()
        .filter(|password| !password.is_empty())
        .ok_or_else(|| "Enter your Libre.fm password.".to_string())?;
    let params = BTreeMap::from([
        ("api_key".to_string(), API_KEY.to_string()),
        (
            "authToken".to_string(),
            auth_token(username, password),
        ),
        ("method".to_string(), "auth.getMobileSession".to_string()),
        ("username".to_string(), username.to_string()),
    ]);
    let payload = signed_request(params).await?;
    let session = payload
        .get("session")
        .ok_or_else(|| "Libre.fm did not return a session.".to_string())?;
    let session_username = session
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .unwrap_or(username);
    let key = session
        .get("key")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|key| !key.is_empty())
        .ok_or_else(|| "Libre.fm did not return a session key.".to_string())?;
    let session = Session {
        username: session_username.to_string(),
        key: key.to_string(),
    };
    store.save_preferences(&json!({
        "librefmUsername": session.username,
        "librefmSessionKey": session.key
    }))?;
    let username = session.username.clone();
    state.set_session(Some(session))?;
    Ok(json!({"ok": true, "connected": true, "username": username}))
}

pub fn logout(state: &LibreFmState, store: &Store) -> Result<Value, String> {
    store.save_preferences(&json!({
        "librefmUsername": "",
        "librefmSessionKey": ""
    }))?;
    state.set_session(None)?;
    Ok(json!({"ok": true, "connected": false}))
}

pub async fn update_now_playing(state: &LibreFmState, track: &Value) -> Result<Value, String> {
    let session = require_session(state)?;
    let mut params = base_params("track.updateNowPlaying", &session);
    params.insert(
        "artist".to_string(),
        required_text(track, "artist", "artist")?.to_string(),
    );
    params.insert(
        "track".to_string(),
        required_text(track, "track", "title")?.to_string(),
    );
    if let Some(album) = optional_text(track, "album") {
        params.insert("album".to_string(), album.to_string());
    }
    if let Some(duration) = duration_seconds(track) {
        params.insert("duration".to_string(), duration.to_string());
    }
    signed_request(params).await?;
    Ok(json!({"ok": true}))
}

pub async fn scrobble(state: &LibreFmState, track: &Value) -> Result<Value, String> {
    let session = require_session(state)?;
    let timestamp = track
        .get("timestamp")
        .and_then(Value::as_i64)
        .unwrap_or_else(current_timestamp);
    let mut params = base_params("track.scrobble", &session);
    params.insert(
        "artist[0]".to_string(),
        required_text(track, "artist", "artist")?.to_string(),
    );
    params.insert(
        "track[0]".to_string(),
        required_text(track, "track", "title")?.to_string(),
    );
    params.insert("timestamp[0]".to_string(), timestamp.to_string());
    if let Some(album) = optional_text(track, "album") {
        params.insert("album[0]".to_string(), album.to_string());
    }
    if let Some(duration) = duration_seconds(track) {
        params.insert("duration[0]".to_string(), duration.to_string());
    }
    signed_request(params).await?;
    Ok(json!({"ok": true}))
}

fn require_session(state: &LibreFmState) -> Result<Session, String> {
    state
        .session()?
        .ok_or_else(|| "Connect Libre.fm before scrobbling.".to_string())
}

fn current_timestamp() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::{api_signature, auth_token, duration_seconds, API_KEY, API_SECRET};
    use serde_json::json;
    use std::collections::BTreeMap;

    #[test]
    fn libre_fm_accepts_any_32_character_key_and_secret() {
        assert_eq!(API_KEY.len(), 32);
        assert_eq!(API_SECRET.len(), 32);
    }

    #[test]
    fn auth_token_is_deterministic_and_uses_the_password() {
        let token = auth_token("alice", "secret");
        assert_eq!(token.len(), 32);
        assert!(token.chars().all(|c| c.is_ascii_hexdigit()));
        assert_eq!(token, auth_token("alice", "secret"));
        assert_ne!(token, auth_token("alice", "other"));
    }

    #[test]
    fn signature_includes_sorted_parameters_and_excludes_format() {
        let params = BTreeMap::from([
            ("api_key".to_string(), "key".to_string()),
            ("method".to_string(), "track.scrobble".to_string()),
            ("format".to_string(), "json".to_string()),
        ]);
        let without_format = BTreeMap::from([
            ("api_key".to_string(), "key".to_string()),
            ("method".to_string(), "track.scrobble".to_string()),
        ]);
        assert_eq!(api_signature(&params), api_signature(&without_format));
    }

    #[test]
    fn duration_accepts_seconds_or_milliseconds() {
        assert_eq!(duration_seconds(&json!({"duration": 125.4})), Some(125));
        assert_eq!(duration_seconds(&json!({"duration_ms": 125400})), Some(125));
        assert_eq!(duration_seconds(&json!({})), None);
    }
}

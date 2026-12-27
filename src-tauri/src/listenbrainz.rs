use crate::storage::Store;
use reqwest::Client;
use serde_json::{json, Map, Value};
use std::{
    sync::Mutex,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const API_BASE: &str = "https://api.listenbrainz.org/1";

#[derive(Clone)]
struct Session {
    username: String,
    token: String,
}

pub struct ListenBrainzState {
    session: Mutex<Option<Session>>,
}

impl ListenBrainzState {
    pub fn new(saved_session: Option<(String, String)>) -> Self {
        Self {
            session: Mutex::new(saved_session.map(|(username, token)| Session { username, token })),
        }
    }

    pub fn status(&self) -> Result<Value, String> {
        let session = self.session()?;
        Ok(json!({
            "ok": true,
            "connected": session.is_some(),
            "username": session.map(|session| session.username)
        }))
    }

    fn session(&self) -> Result<Option<Session>, String> {
        self.session
            .lock()
            .map(|session| session.clone())
            .map_err(|_| "ListenBrainz session lock was poisoned".to_string())
    }

    fn set_session(&self, session: Option<Session>) -> Result<(), String> {
        *self
            .session
            .lock()
            .map_err(|_| "ListenBrainz session lock was poisoned".to_string())? = session;
        Ok(())
    }
}

fn http_client() -> Result<Client, String> {
    Client::builder()
        .timeout(Duration::from_secs(20))
        .user_agent(concat!("TuneRust/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|error| format!("Could not create ListenBrainz client: {error}"))
}

fn required_text<'a>(track: &'a Value, key: &str, label: &str) -> Result<&'a str, String> {
    track
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| format!("Track {label} is required for ListenBrainz scrobbling."))
}

pub async fn connect(
    state: &ListenBrainzState,
    store: &Store,
    raw_token: &Value,
) -> Result<Value, String> {
    let token = raw_token
        .as_str()
        .map(str::trim)
        .filter(|token| !token.is_empty())
        .ok_or_else(|| "Enter your ListenBrainz user token.".to_string())?;
    let response = http_client()?
        .get(format!("{API_BASE}/validate-token"))
        .header("Authorization", format!("Token {token}"))
        .send()
        .await
        .map_err(|error| format!("Could not contact ListenBrainz: {error}"))?;
    let status = response.status();
    let body = response.text().await.unwrap_or_default();
    let payload: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
    if !status.is_success() {
        let message = payload
            .get("message")
            .or_else(|| payload.get("error"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|message| !message.is_empty())
            .unwrap_or("The token was rejected.");
        return Err(format!("ListenBrainz error: {message}"));
    }
    let username = payload
        .get("user_name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|username| !username.is_empty())
        .ok_or_else(|| "ListenBrainz did not return a username for this token.".to_string())?;
    let session = Session {
        username: username.to_string(),
        token: token.to_string(),
    };
    store.save_preferences(&json!({
        "listenbrainzUsername": session.username,
        "listenbrainzToken": session.token
    }))?;
    let username = session.username.clone();
    state.set_session(Some(session))?;
    Ok(json!({"ok": true, "connected": true, "username": username}))
}

pub fn logout(state: &ListenBrainzState, store: &Store) -> Result<Value, String> {
    store.save_preferences(&json!({
        "listenbrainzUsername": "",
        "listenbrainzToken": ""
    }))?;
    state.set_session(None)?;
    Ok(json!({"ok": true, "connected": false}))
}

pub async fn update_now_playing(state: &ListenBrainzState, track: &Value) -> Result<Value, String> {
    let session = require_session(state)?;
    let payload = submit_payload("playing_now", track, None)?;
    submit(&session.token, &payload).await?;
    Ok(json!({"ok": true}))
}

pub async fn scrobble(state: &ListenBrainzState, track: &Value) -> Result<Value, String> {
    let session = require_session(state)?;
    let timestamp = track
        .get("timestamp")
        .and_then(Value::as_i64)
        .unwrap_or_else(current_timestamp);
    let payload = submit_payload("single", track, Some(timestamp))?;
    submit(&session.token, &payload).await?;
    Ok(json!({"ok": true}))
}

fn submit_payload(
    listen_type: &str,
    track: &Value,
    timestamp: Option<i64>,
) -> Result<Value, String> {
    let artist = required_text(track, "artist", "artist")?;
    let title = track
        .get("track")
        .or_else(|| track.get("title"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|title| !title.is_empty())
        .ok_or_else(|| "Track title is required for ListenBrainz scrobbling.".to_string())?;
    let mut metadata = Map::new();
    metadata.insert("artist_name".to_string(), json!(artist));
    metadata.insert("track_name".to_string(), json!(title));
    if let Some(album) = track
        .get("album")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|album| !album.is_empty())
    {
        metadata.insert("release_name".to_string(), json!(album));
    }
    let duration_ms = track
        .get("duration_ms")
        .and_then(Value::as_u64)
        .or_else(|| {
            track
                .get("duration")
                .and_then(Value::as_f64)
                .filter(|duration| duration.is_finite() && *duration > 0.0)
                .map(|duration| (duration * 1000.0).round() as u64)
        });
    if let Some(duration_ms) = duration_ms {
        metadata.insert(
            "additional_info".to_string(),
            json!({"duration_ms": duration_ms}),
        );
    }
    let mut item = Map::new();
    item.insert("track_metadata".to_string(), Value::Object(metadata));
    if let Some(timestamp) = timestamp {
        item.insert("listened_at".to_string(), json!(timestamp));
    }
    Ok(json!({
        "listen_type": listen_type,
        "payload": [Value::Object(item)]
    }))
}

async fn submit(token: &str, payload: &Value) -> Result<(), String> {
    let response = http_client()?
        .post(format!("{API_BASE}/submit-listens"))
        .header("Authorization", format!("Token {token}"))
        .json(payload)
        .send()
        .await
        .map_err(|error| format!("Could not contact ListenBrainz: {error}"))?;
    let status = response.status();
    let body = response.text().await.unwrap_or_default();
    if status.is_success() {
        return Ok(());
    }
    let payload: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
    let message = payload
        .get("error")
        .or_else(|| payload.get("message"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|message| !message.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| body.trim().chars().take(180).collect());
    Err(format!(
        "ListenBrainz rejected the scrobble (HTTP {status}): {message}"
    ))
}

fn require_session(state: &ListenBrainzState) -> Result<Session, String> {
    state
        .session()?
        .ok_or_else(|| "Connect ListenBrainz before scrobbling.".to_string())
}

fn current_timestamp() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::submit_payload;
    use serde_json::json;

    #[test]
    fn builds_a_playing_now_submission() {
        let payload = submit_payload(
            "playing_now",
            &json!({
                "artist": "Artist",
                "track": "Song",
                "album": "Album",
                "duration": 125.4
            }),
            None,
        )
        .unwrap();
        assert_eq!(payload["listen_type"], "playing_now");
        let item = &payload["payload"][0];
        assert!(item.get("listened_at").is_none());
        assert_eq!(item["track_metadata"]["artist_name"], "Artist");
        assert_eq!(item["track_metadata"]["track_name"], "Song");
        assert_eq!(item["track_metadata"]["release_name"], "Album");
        assert_eq!(item["track_metadata"]["additional_info"]["duration_ms"], 125400);
    }

    #[test]
    fn builds_a_timestamped_scrobble_submission() {
        let payload = submit_payload(
            "single",
            &json!({"artist": "Artist", "title": "Song"}),
            Some(1_700_000_000),
        )
        .unwrap();
        assert_eq!(payload["listen_type"], "single");
        assert_eq!(payload["payload"][0]["listened_at"], 1_700_000_000);
        assert_eq!(payload["payload"][0]["track_metadata"]["track_name"], "Song");
    }

    #[test]
    fn requires_artist_and_title() {
        assert!(submit_payload("playing_now", &json!({"artist": "Artist"}), None).is_err());
        assert!(submit_payload("playing_now", &json!({"track": "Song"}), None).is_err());
    }
}

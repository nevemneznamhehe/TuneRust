// Spotify web-player sign-in, token capture, silent session refresh, and
// persisted GraphQL query helpers.
use crate::{storage::Store, ytmusic};
use reqwest::{header::CONTENT_TYPE, Client, Response, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    fs,
    path::PathBuf,
    sync::Mutex,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tao::{
    dpi::LogicalSize,
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder},
    platform::run_return::EventLoopExtRunReturn,
    window::WindowBuilder,
};
use url::Url;
use wry::{WebContext, WebView, WebViewBuilder};

const API_BASE: &str = "https://api.spotify.com/v1";
const GRAPHQL_URL: &str = "https://api-partner.spotify.com/pathfinder/v2/query";
const WEB_PLAYER_URL: &str = "https://open.spotify.com/";
pub const LOGIN_URL: &str =
    "https://accounts.spotify.com/login?continue=https%3A%2F%2Fopen.spotify.com%2F";
const MAX_GRAPHQL_RETRIES: usize = 3;
const MAX_GRAPHQL_RETRY_WAIT: u64 = 15;
const TOKEN_LIFETIME_MS: u64 = 3_600_000;
const TOKEN_EXPIRY_GRACE_MS: u64 = 60_000;
const LOGIN_TIMEOUT: Duration = Duration::from_secs(180);
const REFRESH_TIMEOUT: Duration = Duration::from_secs(15);
const WEB_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
struct SpotifySession {
    access_token: Option<String>,
    sp_dc: Option<String>,
    expires_at: Option<u64>,
    user: Option<SpotifyUser>,
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
struct SpotifyUser {
    id: String,
    display_name: String,
    avatar_url: Option<String>,
    product: Option<String>,
}

pub struct SpotifyState {
    session: Mutex<SpotifySession>,
    refresh_lock: tokio::sync::Mutex<()>,
    web_session_lock: tokio::sync::Mutex<()>,
}

impl SpotifyState {
    pub fn new(saved_session: Value) -> Result<Self, String> {
        let session = serde_json::from_value(saved_session)
            .map_err(|error| format!("Could not load saved Spotify session: {error}"))?;
        Ok(Self {
            session: Mutex::new(session),
            refresh_lock: tokio::sync::Mutex::new(()),
            web_session_lock: tokio::sync::Mutex::new(()),
        })
    }

    fn snapshot(&self) -> Result<SpotifySession, String> {
        self.session
            .lock()
            .map(|session| session.clone())
            .map_err(|_| "Spotify session lock was poisoned".to_string())
    }

    fn set_session(&self, session: SpotifySession) -> Result<(), String> {
        *self
            .session
            .lock()
            .map_err(|_| "Spotify session lock was poisoned".to_string())? = session;
        Ok(())
    }

    pub fn status(&self) -> Result<Value, String> {
        let session = self.snapshot()?;
        let has_cookie = session
            .sp_dc
            .as_deref()
            .map(|cookie| !cookie.trim().is_empty())
            .unwrap_or(false);
        let has_live_token = stored_token_is_live(&session);
        Ok(json!({
            "connected": has_cookie || has_live_token || session.user.is_some(),
            "user": session.user
        }))
    }

    pub fn token_needs_refresh(&self) -> Result<bool, String> {
        let session = self.snapshot()?;
        let has_session = session.user.is_some()
            || session
                .sp_dc
                .as_deref()
                .map(|cookie| !cookie.trim().is_empty())
                .unwrap_or(false)
            || session
                .access_token
                .as_deref()
                .map(|token| !token.trim().is_empty())
                .unwrap_or(false);
        Ok(has_session && !stored_token_is_live(&session))
    }
}

fn stored_token_is_live(session: &SpotifySession) -> bool {
    session
        .access_token
        .as_deref()
        .map(|token| !token.trim().is_empty())
        .unwrap_or(false)
        && session
            .expires_at
            .map(|expires_at| expires_at > now_millis().saturating_add(TOKEN_EXPIRY_GRACE_MS))
            .unwrap_or(false)
}

pub async fn connect(state: &SpotifyState, store: &Store) -> Result<Value, String> {
    let _web_guard = state.web_session_lock.lock().await;
    let captured =
        tokio::task::spawn_blocking(|| open_web_token_window(WebWindowMode::Login, None))
            .await
            .map_err(|error| format!("Spotify sign-in window failed: {error}"))??;
    let user = spotify_user(&captured.access_token)
        .await
        .map_err(|error| format!("Spotify sign-in could not be verified: {error}"))?;
    let session = SpotifySession {
        access_token: Some(captured.access_token),
        sp_dc: captured.sp_dc,
        expires_at: Some(now_millis().saturating_add(TOKEN_LIFETIME_MS)),
        user: Some(user.clone()),
    };
    save_session(state, store, session)?;
    Ok(json!({"ok": true, "user": user}))
}

pub async fn disconnect(state: &SpotifyState, store: &Store) -> Result<Value, String> {
    // Serialize with any in-flight token refresh and sign-in window before
    // clearing the session so a refresh cannot re-persist credentials after
    // the user has signed out.
    let _refresh_guard = state.refresh_lock.lock().await;
    let _web_guard = state.web_session_lock.lock().await;
    let session = SpotifySession::default();
    persist_session(store, &session)?;
    state.set_session(session)?;
    let _ = tokio::task::spawn_blocking(clear_web_session).await;
    Ok(json!({"ok": true}))
}

pub async fn refresh_if_needed(state: &SpotifyState, store: &Store) -> Result<bool, String> {
    if !state.token_needs_refresh()? {
        return Ok(false);
    }
    ensure_access_token(state, store, None).await?;
    Ok(true)
}

pub async fn liked_songs(
    state: &SpotifyState,
    store: &Store,
    limit: Option<&Value>,
    offset: Option<&Value>,
) -> Result<Value, String> {
    let limit = limit.and_then(Value::as_u64).unwrap_or(50).clamp(1, 50);
    let mut offset = offset.and_then(Value::as_u64).unwrap_or(0);
    let mut tracks = Vec::new();
    loop {
        if tracks.len() >= 500 {
            break;
        }
        let variables = json!({"offset": offset, "limit": limit});
        let page = spotify_graphql(state, store, "fetchLibraryTracks", variables).await?;
        let (page_tracks, count, total) = parse_gql_liked_tracks(&page)?;
        tracks.extend(page_tracks);
        offset = offset.saturating_add(count as u64);
        if count == 0 || count < limit as usize || offset >= total || tracks.len() >= 500 {
            break;
        }
    }
    Ok(Value::Array(tracks))
}

pub async fn playlists(
    state: &SpotifyState,
    store: &Store,
    limit: Option<&Value>,
) -> Result<Value, String> {
    let limit = limit.and_then(Value::as_u64).unwrap_or(50).clamp(1, 50);
    let mut offset = 0u64;
    let mut result = Vec::new();
    loop {
        if result.len() >= 500 {
            break;
        }
        let variables = json!({
            "filters": ["Playlists"],
            "order": null,
            "textFilter": "",
            "features": ["LIKED_SONGS", "YOUR_EPISODES_V2", "PRERELEASES", "EVENTS"],
            "limit": limit,
            "offset": offset,
            "flatten": true,
            "expandedFolders": [],
            "folderUri": null,
            "includeFoldersWhenFlattening": false
        });
        let page = spotify_graphql(state, store, "libraryV3", variables).await?;
        let (mut page_playlists, count, total) = parse_gql_playlists(&page)?;
        for playlist in &mut page_playlists {
            if playlist.get("trackCount").and_then(Value::as_u64).is_none() {
                let playlist_id = playlist["id"].as_str().unwrap_or_default();
                match gql_playlist_track_count(state, store, playlist_id).await {
                    Ok(track_count) => playlist["trackCount"] = json!(track_count),
                    Err(error) => playlist["trackCountError"] = json!(error),
                }
            }
        }
        result.extend(page_playlists);
        offset = offset.saturating_add(count as u64);
        if count == 0 || count < limit as usize || offset >= total || result.len() >= 500 {
            break;
        }
    }
    Ok(Value::Array(result))
}

pub async fn playlist_tracks(
    state: &SpotifyState,
    store: &Store,
    playlist_id: &Value,
) -> Result<Value, String> {
    let playlist_id = playlist_id
        .as_str()
        .filter(|id| !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_alphanumeric()))
        .ok_or_else(|| "Spotify playlist id is invalid.".to_string())?;
    let mut offset = 0u64;
    let mut tracks = Vec::new();
    loop {
        if tracks.len() >= 1000 {
            break;
        }
        let page = gql_playlist_page(state, store, playlist_id, offset, 100).await?;
        let (page_tracks, count, total) = parse_gql_playlist_tracks(&page)?;
        tracks.extend(page_tracks);
        offset = offset.saturating_add(count as u64);
        if count == 0 || count < 100 || offset >= total || tracks.len() >= 1000 {
            break;
        }
    }
    Ok(Value::Array(tracks))
}

async fn gql_playlist_track_count(
    state: &SpotifyState,
    store: &Store,
    playlist_id: &str,
) -> Result<u64, String> {
    let page = gql_playlist_page(state, store, playlist_id, 0, 1).await?;
    let (_, _, total) = parse_gql_playlist_tracks(&page)?;
    Ok(total)
}

async fn gql_playlist_page(
    state: &SpotifyState,
    store: &Store,
    playlist_id: &str,
    offset: u64,
    limit: u64,
) -> Result<Value, String> {
    let variables = json!({
        "uri": format!("spotify:playlist:{playlist_id}"),
        "offset": offset,
        "limit": limit,
        "enableWatchFeedEntrypoint": false
    });
    spotify_graphql(state, store, "fetchPlaylist", variables).await
}

pub async fn resolve_track(track: &Value, resource_dir: &std::path::Path) -> Result<Value, String> {
    let title = required_text(track.get("title"), "track title")?;
    let artist = required_text(track.get("artist"), "artist")?;
    let search = ytmusic::search(&json!(format!("{artist} - {title} official audio"))).await?;
    let video_id = search
        .as_array()
        .and_then(|tracks| tracks.first())
        .and_then(|track| track.get("id"))
        .and_then(Value::as_str)
        .ok_or_else(|| "Could not match this Spotify track on YouTube Music.".to_string())?;
    let stream = ytmusic::stream_url(&json!(video_id), resource_dir).await?;
    let url = stream
        .get("url")
        .and_then(Value::as_str)
        .ok_or_else(|| "YouTube Music did not return a playable stream.".to_string())?;
    Ok(json!({"url": url, "id": video_id}))
}

#[cfg(test)]
fn normalize_track(track: &Value) -> Option<Value> {
    let id = track.get("id")?.as_str()?;
    let title = track.get("name")?.as_str()?;
    let artists = track.get("artists")?.as_array()?;
    let artist = artists
        .iter()
        .filter_map(|artist| artist.get("name").and_then(Value::as_str))
        .collect::<Vec<_>>()
        .join(", ");
    if artist.is_empty() {
        return None;
    }
    Some(json!({
        "id": format!("spotify:{id}"),
        "title": title,
        "artist": artist,
        "album": track["album"]["name"],
        "duration": track["duration_ms"].as_u64().unwrap_or(0) / 1000,
        "thumbnail": track["album"]["images"].as_array()
            .and_then(|images| images.first())
            .and_then(|image| image["url"].as_str()),
        "source": "spotify"
    }))
}

fn graphql_request_body(operation_name: &str, query_hash: &str, variables: Value) -> Value {
    json!({
        "operationName": operation_name,
        "variables": variables,
        "extensions": {
            "persistedQuery": {
                "version": 1,
                "sha256Hash": query_hash
            }
        }
    })
}

fn spotify_graphql_url() -> Result<Url, String> {
    let url = Url::parse(GRAPHQL_URL)
        .map_err(|error| format!("Could not create Spotify GraphQL URL: {error}"))?;
    if url.scheme() != "https" || url.host_str() != Some("api-partner.spotify.com") {
        return Err("Spotify returned an unexpected GraphQL host.".to_string());
    }
    Ok(url)
}

fn parse_gql_liked_tracks(payload: &Value) -> Result<(Vec<Value>, usize, u64), String> {
    let tracks_data = payload.pointer("/data/me/library/tracks").ok_or_else(|| {
        "Spotify liked songs response did not contain library tracks.".to_string()
    })?;
    let items = tracks_data
        .get("items")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            "Spotify liked songs response did not contain an items array.".to_string()
        })?;
    let mut tracks = Vec::new();
    for item in items {
        let Some(wrapper) = item.get("track") else {
            continue;
        };
        let Some(track_data) = wrapper.get("data") else {
            continue;
        };
        let uri = wrapper
            .get("_uri")
            .or_else(|| wrapper.get("uri"))
            .and_then(Value::as_str);
        if let Some(track) = normalize_gql_track(track_data, uri) {
            tracks.push(track);
        }
    }
    Ok((
        tracks,
        items.len(),
        tracks_data
            .get("totalCount")
            .and_then(Value::as_u64)
            .unwrap_or(0),
    ))
}

fn parse_gql_playlists(payload: &Value) -> Result<(Vec<Value>, usize, u64), String> {
    let library = payload
        .pointer("/data/me/libraryV3")
        .ok_or_else(|| "Spotify playlist response did not contain libraryV3.".to_string())?;
    let items = library
        .get("items")
        .and_then(Value::as_array)
        .ok_or_else(|| "Spotify playlist response did not contain an items array.".to_string())?;
    let mut playlists = Vec::new();
    for entry in items {
        let Some(wrapper) = entry.get("item") else {
            continue;
        };
        if wrapper.get("__typename").and_then(Value::as_str) != Some("PlaylistResponseWrapper") {
            continue;
        }
        let Some(data) = wrapper.get("data") else {
            continue;
        };
        let Some(uri) = wrapper.get("_uri").and_then(Value::as_str) else {
            continue;
        };
        let Some(id) = uri.rsplit(':').next().filter(|id| !id.is_empty()) else {
            continue;
        };
        let thumbnail = data
            .pointer("/images/items/0/sources/0/url")
            .and_then(Value::as_str);
        let track_count = data.pointer("/content/totalCount").and_then(Value::as_u64);
        playlists.push(json!({
            "id": id,
            "name": data.get("name").and_then(Value::as_str).unwrap_or("Untitled playlist"),
            "description": data.get("description"),
            "trackCount": track_count,
            "thumbnail": thumbnail
        }));
    }
    Ok((
        playlists,
        items.len(),
        library
            .get("totalCount")
            .and_then(Value::as_u64)
            .unwrap_or(0),
    ))
}

fn parse_gql_playlist_tracks(payload: &Value) -> Result<(Vec<Value>, usize, u64), String> {
    let content = payload
        .pointer("/data/playlistV2/content")
        .ok_or_else(|| "Spotify playlist response did not contain playlist content.".to_string())?;
    let items = content
        .get("items")
        .and_then(Value::as_array)
        .ok_or_else(|| "Spotify playlist response did not contain an items array.".to_string())?;
    let mut tracks = Vec::new();
    for entry in items {
        let Some(wrapper) = entry.get("itemV2") else {
            continue;
        };
        let Some(track_data) = wrapper.get("data") else {
            continue;
        };
        let uri = wrapper
            .get("_uri")
            .or_else(|| wrapper.get("uri"))
            .and_then(Value::as_str);
        if let Some(track) = normalize_gql_track(track_data, uri) {
            tracks.push(track);
        }
    }
    Ok((
        tracks,
        items.len(),
        content
            .get("totalCount")
            .and_then(Value::as_u64)
            .unwrap_or(0),
    ))
}

fn normalize_gql_track(track: &Value, uri_override: Option<&str>) -> Option<Value> {
    let uri = uri_override
        .or_else(|| track.get("uri").and_then(Value::as_str))
        .or_else(|| track.get("_uri").and_then(Value::as_str))?;
    if uri.starts_with("spotify:local:") {
        return None;
    }
    let id = uri.rsplit(':').next().filter(|id| !id.is_empty())?;
    let title = track.get("name")?.as_str()?;
    let artists = track
        .pointer("/artists/items")
        .and_then(Value::as_array)?
        .iter()
        .filter_map(|artist| {
            artist
                .pointer("/profile/name")
                .or_else(|| artist.get("name"))
                .and_then(Value::as_str)
        })
        .collect::<Vec<_>>()
        .join(", ");
    if artists.is_empty() {
        return None;
    }
    let album = track.get("albumOfTrack").or_else(|| track.get("album"));
    let album_name = album
        .and_then(|album| album.get("name"))
        .cloned()
        .unwrap_or(Value::Null);
    let thumbnail = album
        .and_then(|album| {
            album
                .pointer("/coverArt/sources/0/url")
                .or_else(|| album.pointer("/images/0/url"))
        })
        .and_then(Value::as_str);
    let duration_ms = track
        .pointer("/duration/totalMilliseconds")
        .and_then(Value::as_u64)
        .or_else(|| track.get("durationMs").and_then(Value::as_u64))
        .or_else(|| track.get("duration_ms").and_then(Value::as_u64))
        .unwrap_or(0);
    Some(json!({
        "id": format!("spotify:{id}"),
        "title": title,
        "artist": artists,
        "album": album_name,
        "duration": duration_ms / 1000,
        "thumbnail": thumbnail,
        "source": "spotify"
    }))
}

enum GraphqlError {
    Unauthorized,
    PersistedQueryNotFound,
    Other(String),
}

fn gql_hash(operation_name: &str) -> Result<(&'static str, Option<&'static str>), String> {
    let entry = match operation_name {
        "profileAttributes" => (
            "53bcb064f6cd18c23f752bc324a791194d20df612d8e1239c735144ab0399ced",
            None,
        ),
        "libraryV3" => (
            "973e511ca44261fda7eebac8b653155e7caee3675abb4fb110cc1b8c78b091c3",
            None,
        ),
        "fetchPlaylist" => (
            "346811f856fb0b7e4f6c59f8ebea78dd081c6e2fb01b77c954b26259d5fc6763",
            None,
        ),
        "fetchLibraryTracks" => (
            "087278b20b743578a6262c2b0b4bcd20d879c503cc359a2285baf083ef944240",
            None,
        ),
        "searchDesktop" => (
            "4801118d4a100f756e833d33984436a3899cff359c532f8fd3aaf174b60b3b49",
            None,
        ),
        "queryArtistOverview" => (
            "5b9e64f43843fa3a9b6a98543600299b0a2cbbbccfdcdcef2402eb9c1017ca4c",
            None,
        ),
        "getAlbum" => (
            "b9bfabef66ed756e5e13f68a942deb60bd4125ec1f1be8cc42769dc0259b4b10",
            None,
        ),
        "queryWhatsNewFeed" => (
            "3b53dede3c6054e8b7c962dd280eb6761c5d1c82b06b039f4110d76a62b4966b",
            None,
        ),
        "addToPlaylist" | "removeFromPlaylist" | "moveItemsInPlaylist" => (
            "47b2a1234b17748d332dd0431534f22450e9ecbb3d5ddcdacbd83368636a0990",
            None,
        ),
        "editPlaylistAttributes" => (
            "35a1a9ce3a2f4f8c32ee0e24c63c2069c6613c0a0b7e56d0e40dabe69a0b4f80",
            None,
        ),
        "addToLibrary" | "removeFromLibrary" => (
            "7c5a69420e2bfae3da5cc4e14cbc8bb3f6090f80afc00ffc179177f19be3f33d",
            None,
        ),
        "home" => (
            "23e37f2e58d82d567f27080101d36609009d8c3676457b1086cb0acc55b72a5d",
            None,
        ),
        _ => {
            return Err(format!(
                "No Spotify GraphQL hash is registered for {operation_name}."
            ))
        }
    };
    Ok(entry)
}

fn gql_hash_candidates(operation_name: &str) -> Result<Vec<&'static str>, String> {
    let (primary, previous) = gql_hash(operation_name)?;
    let mut candidates = vec![primary];
    if let Some(previous) = previous {
        if previous != primary {
            candidates.push(previous);
        }
    }
    Ok(candidates)
}

async fn execute_gql_with_retries(
    client: &Client,
    token: &str,
    operation_name: &str,
    query_hash: &str,
    variables: &Value,
) -> Result<Value, GraphqlError> {
    let url = spotify_graphql_url().map_err(GraphqlError::Other)?;
    let operation = format!("Spotify {operation_name} GraphQL request");
    let body = graphql_request_body(operation_name, query_hash, variables.clone());
    for attempt in 0..MAX_GRAPHQL_RETRIES {
        let response = client
            .post(url.clone())
            .bearer_auth(token)
            .header("Accept", "application/json")
            .header("User-Agent", WEB_USER_AGENT)
            .header("App-Platform", "WebPlayer")
            .header("Origin", "https://open.spotify.com")
            .header("Referer", "https://open.spotify.com/")
            .header(CONTENT_TYPE, "application/json; charset=UTF-8")
            .body(body.to_string())
            .send()
            .await
            .map_err(|error| {
                GraphqlError::Other(format!("Could not contact {operation}: {error}"))
            })?;

        let status = response.status();
        if status == StatusCode::UNAUTHORIZED {
            return Err(GraphqlError::Unauthorized);
        }
        if status == StatusCode::PRECONDITION_FAILED {
            return Err(GraphqlError::PersistedQueryNotFound);
        }
        if status == StatusCode::TOO_MANY_REQUESTS {
            let retry_after_header = response
                .headers()
                .get("Retry-After")
                .and_then(|value| value.to_str().ok())
                .map(str::to_string);
            let retry_after = match retry_after_header {
                Some(value) => match value.trim().parse::<u64>() {
                    Ok(seconds) => Some(seconds),
                    Err(_) => {
                        let error = response_json(response, &operation)
                            .await
                            .err()
                            .unwrap_or_else(|| format!("{operation} was rate limited."));
                        return Err(GraphqlError::Other(format!(
                            "{error} Spotify supplied a non-numeric Retry-After value ({value}); not retrying automatically."
                        )));
                    }
                },
                None => None,
            };
            let wait_seconds = retry_after.unwrap_or(2 * (attempt as u64 + 1));
            if attempt + 1 >= MAX_GRAPHQL_RETRIES || wait_seconds > MAX_GRAPHQL_RETRY_WAIT {
                let error = response_json(response, &operation)
                    .await
                    .err()
                    .unwrap_or_else(|| format!("{operation} was rate limited."));
                return Err(GraphqlError::Other(match retry_after {
                    Some(seconds) => {
                        format!("{error} Spotify requested a retry after {seconds}s.")
                    }
                    None => error,
                }));
            }
            drop(response);
            tokio::time::sleep(Duration::from_secs(wait_seconds)).await;
            continue;
        }

        let payload = response_json(response, &operation)
            .await
            .map_err(GraphqlError::Other)?;
        if let Some(errors) = payload.get("errors").and_then(Value::as_array) {
            if let Some(first) = errors.first() {
                let message = first
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("Unknown GraphQL error");
                if message
                    .to_ascii_lowercase()
                    .contains("persistedquerynotfound")
                {
                    return Err(GraphqlError::PersistedQueryNotFound);
                }
                return Err(GraphqlError::Other(format!(
                    "{operation} failed: {message}"
                )));
            }
        }
        return Ok(payload);
    }

    Err(GraphqlError::Other(format!(
        "{operation} was rate limited after bounded retries."
    )))
}

async fn spotify_graphql(
    state: &SpotifyState,
    store: &Store,
    operation_name: &str,
    variables: Value,
) -> Result<Value, String> {
    let client = http_client()?;
    let mut token = ensure_access_token(state, store, None).await?;
    let mut refreshed_after_unauthorized = false;
    let candidates = gql_hash_candidates(operation_name)?;
    for query_hash in candidates {
        loop {
            match execute_gql_with_retries(
                &client,
                &token,
                operation_name,
                query_hash,
                &variables,
            )
            .await
            {
                Ok(payload) => return Ok(payload),
                Err(GraphqlError::Unauthorized) => {
                    if refreshed_after_unauthorized {
                        return Err(
                            "Spotify access token is invalid or expired. Reconnect your Spotify account."
                                .to_string(),
                        );
                    }
                    refreshed_after_unauthorized = true;
                    token = ensure_access_token(state, store, Some(&token)).await?;
                }
                Err(GraphqlError::PersistedQueryNotFound) => break,
                Err(GraphqlError::Other(message)) => return Err(message),
            }
        }
    }
    Err(format!(
        "Spotify {operation_name} failed: PersistedQueryNotFound; Spotify may have rotated its persisted-query hash."
    ))
}

async fn ensure_access_token(
    state: &SpotifyState,
    store: &Store,
    rejected_access_token: Option<&str>,
) -> Result<String, String> {
    let _guard = state.refresh_lock.lock().await;
    let mut session = state.snapshot()?;
    let can_use = |session: &SpotifySession| {
        stored_token_is_live(session)
            && rejected_access_token
                .map(|rejected| session.access_token.as_deref() != Some(rejected))
                .unwrap_or(true)
    };
    if can_use(&session) {
        return Ok(session.access_token.unwrap_or_default());
    }

    let _web_guard = state.web_session_lock.lock().await;
    session = state.snapshot()?;
    if can_use(&session) {
        return Ok(session.access_token.unwrap_or_default());
    }
    let has_saved_login = session.user.is_some()
        || session
            .sp_dc
            .as_deref()
            .map(|cookie| !cookie.trim().is_empty())
            .unwrap_or(false);
    if !has_saved_login {
        return Err("Not connected to Spotify.".to_string());
    }
    let saved_sp_dc = session.sp_dc.clone();
    let captured = tokio::task::spawn_blocking(move || {
        open_web_token_window(WebWindowMode::Refresh, saved_sp_dc.as_deref())
    })
    .await
    .map_err(|error| format!("Spotify session refresh failed: {error}"))??;
    drop(_web_guard);
    let user = spotify_user(&captured.access_token).await.map_err(|error| {
        format!("Spotify session refresh could not be verified: {error}. Reconnect your Spotify account.")
    })?;
    session.access_token = Some(captured.access_token.clone());
    session.expires_at = Some(now_millis().saturating_add(TOKEN_LIFETIME_MS));
    if let Some(sp_dc) = captured.sp_dc.filter(|value| !value.trim().is_empty()) {
        session.sp_dc = Some(sp_dc);
    }
    session.user = Some(user);
    persist_session(store, &session)?;
    state.set_session(session)?;
    Ok(captured.access_token)
}

async fn spotify_profile_graphql(
    client: &Client,
    access_token: &str,
) -> Result<SpotifyUser, String> {
    let (hash, _) = gql_hash("profileAttributes")?;
    let payload = execute_gql_with_retries(
        client,
        access_token,
        "profileAttributes",
        hash,
        &json!({}),
    )
    .await
    .map_err(|error| match error {
        GraphqlError::Unauthorized => "Spotify access token expired or invalid.".to_string(),
        GraphqlError::PersistedQueryNotFound => {
            "Spotify profileAttributes query hash was rejected.".to_string()
        }
        GraphqlError::Other(message) => message,
    })?;
    parse_profile_user(&payload).ok_or_else(|| {
        "Spotify profileAttributes response did not include a profile.".to_string()
    })
}

fn parse_profile_user(payload: &Value) -> Option<SpotifyUser> {
    let profile = payload.pointer("/data/me/profile")?;
    let uri = profile.get("uri").and_then(Value::as_str).unwrap_or_default();
    let id = uri
        .rsplit(':')
        .next()
        .filter(|value| !value.is_empty())
        .unwrap_or_default()
        .to_string();
    let display_name = profile
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let avatar_url = profile
        .pointer("/avatar/sources/0/url")
        .and_then(Value::as_str)
        .map(str::to_string);
    Some(SpotifyUser {
        id,
        display_name,
        avatar_url,
        product: None,
    })
}

async fn spotify_user(access_token: &str) -> Result<SpotifyUser, String> {
    let client = http_client()?;
    match spotify_profile_graphql(&client, access_token).await {
        Ok(user) => Ok(user),
        Err(_) => spotify_user_rest(&client, access_token).await,
    }
}

async fn spotify_user_rest(client: &Client, access_token: &str) -> Result<SpotifyUser, String> {
    let url = spotify_api_url(&format!("{API_BASE}/me"))?;
    let response = client
        .get(url)
        .bearer_auth(access_token)
        .header("Accept", "application/json")
        .header("User-Agent", WEB_USER_AGENT)
        .header("App-Platform", "WebPlayer")
        .header("Origin", "https://open.spotify.com")
        .header("Referer", "https://open.spotify.com/")
        .send()
        .await
        .map_err(|error| format!("Could not verify Spotify account: {error}"))?;
    let payload = response_json(response, "Spotify account verification").await?;
    parse_rest_user(&payload).ok_or_else(|| {
        "Spotify did not return an account id. Check that the web-player session is valid."
            .to_string()
    })
}

fn parse_rest_user(payload: &Value) -> Option<SpotifyUser> {
    let id = payload
        .get("id")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty())?
        .to_string();
    let display_name = payload
        .get("display_name")
        .and_then(Value::as_str)
        .unwrap_or(&id)
        .to_string();
    let avatar_url = payload
        .get("images")
        .and_then(Value::as_array)
        .and_then(|images| images.first())
        .and_then(|image| image.get("url"))
        .and_then(Value::as_str)
        .map(str::to_string);
    let product = payload
        .get("product")
        .and_then(Value::as_str)
        .map(str::to_string);
    Some(SpotifyUser {
        id,
        display_name,
        avatar_url,
        product,
    })
}

#[derive(Clone, Copy)]
enum WebWindowMode {
    Login,
    Refresh,
}

impl WebWindowMode {
    fn visible(self) -> bool {
        matches!(self, Self::Login)
    }

    fn url(self) -> &'static str {
        match self {
            Self::Login => LOGIN_URL,
            Self::Refresh => WEB_PLAYER_URL,
        }
    }

    fn timeout(self) -> Duration {
        match self {
            Self::Login => LOGIN_TIMEOUT,
            Self::Refresh => REFRESH_TIMEOUT,
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::Login => "Connect to Spotify",
            Self::Refresh => "Refreshing Spotify session",
        }
    }

    fn closed_message(self) -> &'static str {
        match self {
            Self::Login => "Spotify sign-in window was closed before completing sign-in.",
            Self::Refresh => "Spotify session refresh window was closed before completing.",
        }
    }

    fn timeout_message(self) -> &'static str {
        match self {
            Self::Login => {
                "Spotify sign-in timed out before a verified web-player token was captured. Sign in and open your Spotify library, then try again."
            }
            Self::Refresh => {
                "Spotify session refresh timed out. Reconnect your Spotify account."
            }
        }
    }
}

struct CapturedWebToken {
    access_token: String,
    sp_dc: Option<String>,
}

enum WebEvent {
    Token(String),
}

#[derive(Debug, Deserialize)]
struct WebTokenMessage {
    #[serde(rename = "type")]
    kind: String,
    token: String,
}

const SPOTIFY_WEB_SCRIPT: &str = r#"
(() => {
  if (window.location.hostname !== "open.spotify.com") return;
  if (window.__tunerustSpotifyCaptureStarted) return;
  window.__tunerustSpotifyCaptureStarted = true;
  let sent = false;
  const sendToken = (token, source) => {
    if (sent || typeof token !== "string") return;
    const trimmed = token.trim();
    if (!/^[\x21-\x7e]{30,8192}$/.test(trimmed)) return;
    try {
      window.ipc.postMessage(JSON.stringify({
        type: "tunerust-spotify-token",
        token: trimmed,
        source: String(source || "unknown")
      }));
      sent = true;
    } catch (_) {}
  };
  const credentialRequestUrl = (value) => {
    try {
      const url = new URL(value, window.location.href);
      return (
        (url.origin === "https://api.spotify.com" && url.pathname.startsWith("/v1/"))
        || url.origin === "https://spclient.wg.spotify.com"
      );
    } catch (_) {
      return false;
    }
  };
  const bearerFromFetch = (input, init) => {
    try {
      const headers = new Headers(input instanceof Request ? input.headers : undefined);
      if (init && init.headers) {
        new Headers(init.headers).forEach((value, key) => headers.set(key, value));
      }
      const authorization = headers.get("authorization") || "";
      return authorization.startsWith("Bearer ") ? authorization.slice(7) : null;
    } catch (_) {
      return null;
    }
  };
  const originalFetch = window.fetch.bind(window);
  window.fetch = function(input, init) {
    let requestUrl = "";
    let token = null;
    try {
      requestUrl = typeof input === "string" ? input : (input && input.url) || "";
      token = bearerFromFetch(input, init);
    } catch (_) {}
    const promise = originalFetch(input, init);
    if (token && credentialRequestUrl(requestUrl)) {
      promise.then((response) => {
        if (response && response.status >= 200 && response.status < 300) {
          sendToken(token, "network");
        }
      }).catch(() => {});
    }
    return promise;
  };

  const xhrDetails = new WeakMap();
  const originalXhrOpen = XMLHttpRequest.prototype.open;
  const originalXhrSetHeader = XMLHttpRequest.prototype.setRequestHeader;
  const originalXhrSend = XMLHttpRequest.prototype.send;
  XMLHttpRequest.prototype.open = function(method, url, ...args) {
    xhrDetails.set(this, { url: String(url), authorization: null });
    return originalXhrOpen.call(this, method, url, ...args);
  };
  XMLHttpRequest.prototype.setRequestHeader = function(name, value) {
    const details = xhrDetails.get(this);
    if (details && String(name).toLowerCase() === "authorization") {
      details.authorization = String(value);
    }
    return originalXhrSetHeader.call(this, name, value);
  };
  XMLHttpRequest.prototype.send = function(...args) {
    const details = xhrDetails.get(this);
    if (
      details
      && details.authorization
      && details.authorization.startsWith("Bearer ")
      && credentialRequestUrl(details.url)
    ) {
      const token = details.authorization.slice(7);
      this.addEventListener("loadend", () => {
        if (this.status >= 200 && this.status < 300) {
          sendToken(token, "network-xhr");
        }
      }, { once: true });
    }
    return originalXhrSend.apply(this, args);
  };

  const findToken = (value, depth) => {
    if (depth > 6 || value == null) return null;
    if (typeof value === "string") {
      const text = value.trim();
      if (
        text.length > 40
        && text.length < 2000000
        && text.startsWith("{")
        && (text.includes("accessToken") || text.includes("access_token"))
      ) {
        try {
          return findToken(JSON.parse(text), depth + 1);
        } catch (_) {
          return null;
        }
      }
      return null;
    }
    if (typeof value !== "object") return null;
    if (
      typeof value.accessToken === "string"
      && value.accessToken.length >= 30
      && value.isAnonymous !== true
    ) {
      return value.accessToken;
    }
    if (typeof value.access_token === "string" && value.access_token.length >= 30) {
      return value.access_token;
    }
    for (const key of Object.keys(value)) {
      if (key.length > 120) continue;
      const found = findToken(value[key], depth + 1);
      if (found) return found;
    }
    return null;
  };
  const scanStorage = () => {
    for (const storage of [window.sessionStorage, window.localStorage]) {
      try {
        for (let i = 0; i < storage.length && !sent; i++) {
          const key = storage.key(i);
          if (!key) continue;
          const token = findToken(storage.getItem(key), 0);
          if (token) {
            sendToken(token, "storage");
            return;
          }
        }
      } catch (_) {}
    }
  };
  const checkAccessToken = async () => {
    if (sent) return;
    try {
      const response = await originalFetch(
        "/get_access_token?reason=transport&productType=web_player",
        { credentials: "same-origin" }
      );
      if (!response.ok) return;
      const payload = await response.json();
      if (
        payload
        && payload.isAnonymous === false
        && typeof payload.accessToken === "string"
      ) {
        sendToken(payload.accessToken, "get_access_token");
      }
    } catch (_) {}
  };
  setInterval(() => {
    if (sent) return;
    scanStorage();
    void checkAccessToken();
  }, 2000);
  setTimeout(() => {
    if (sent) return;
    scanStorage();
    void checkAccessToken();
  }, 500);
})();
"#;

fn valid_access_token(token: &str) -> bool {
    let token = token.trim();
    token.len() >= 30
        && token.len() <= 8192
        && token.bytes().all(|byte| byte.is_ascii_graphic())
}

fn app_data_base() -> PathBuf {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("XDG_DATA_HOME")
                .map(PathBuf::from)
                .or_else(|| {
                    std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share"))
                })
        })
        .unwrap_or_else(std::env::temp_dir)
}

fn webview_data_dir() -> PathBuf {
    app_data_base()
        .join("com.hari45wavin.tunerust")
        .join("spotify-webview")
}

fn new_web_event_loop<T: 'static>() -> tao::event_loop::EventLoop<T> {
    let mut builder = EventLoopBuilder::<T>::with_user_event();
    #[cfg(target_os = "windows")]
    {
        use tao::platform::windows::EventLoopBuilderExtWindows;
        builder.with_any_thread(true);
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        use tao::platform::unix::EventLoopBuilderExtUnix;
        builder.with_any_thread(true);
    }
    builder.build()
}

fn web_window_builder(
    title: &str,
    width: f64,
    height: f64,
    visible: bool,
) -> tao::window::WindowBuilder {
    let builder = WindowBuilder::new()
        .with_title(title)
        .with_inner_size(LogicalSize::new(width, height))
        .with_visible(visible)
        .with_always_on_top(visible);
    #[cfg(target_os = "windows")]
    {
        use tao::platform::windows::WindowBuilderExtWindows;
        // Iced/winit already registered the default "Window Class" name in
        // this process with its own window procedure. Reusing it would route
        // tao's window messages to winit's callback and hang or crash.
        builder
            .with_window_classname("TuneRustSpotifyWebView")
            .with_drag_and_drop(false)
    }
    #[cfg(not(target_os = "windows"))]
    {
        builder
    }
}

#[cfg(not(target_os = "linux"))]
fn build_window_webview<'a>(
    builder: WebViewBuilder<'a>,
    window: &'a tao::window::Window,
) -> Result<WebView, String> {
    builder
        .build(window)
        .map_err(|error| format!("Could not open Spotify webview: {error}"))
}

#[cfg(target_os = "linux")]
fn build_window_webview<'a>(
    builder: WebViewBuilder<'a>,
    window: &'a tao::window::Window,
) -> Result<WebView, String> {
    use tao::platform::unix::WindowExtUnix;
    use wry::WebViewBuilderExtUnix;
    let vbox = window
        .default_vbox()
        .ok_or_else(|| "Could not create Spotify webview container.".to_string())?;
    builder
        .build_gtk(vbox)
        .map_err(|error| format!("Could not open Spotify webview: {error}"))
}

fn read_cookie(webview: &WebView, name: &str) -> Option<String> {
    let mut cookies = webview
        .cookies_for_url(WEB_PLAYER_URL)
        .unwrap_or_default();
    if cookies.is_empty() {
        cookies = webview.cookies().unwrap_or_default();
    }
    cookies
        .into_iter()
        .find(|cookie| cookie.name() == name)
        .map(|cookie| cookie.value().to_string())
        .filter(|value| !value.trim().is_empty())
}

fn restore_web_cookie(webview: &WebView, sp_dc: &str) -> Result<(), String> {
    let cookie = wry::cookie::Cookie::build(("sp_dc", sp_dc))
        .domain(".spotify.com")
        .path("/")
        .secure(true)
        .http_only(true)
        .same_site(wry::cookie::SameSite::Lax)
        .build();
    webview
        .set_cookie(&cookie)
        .map_err(|error| format!("Could not restore the Spotify web session: {error}"))
}

fn open_web_token_window(
    mode: WebWindowMode,
    saved_sp_dc: Option<&str>,
) -> Result<CapturedWebToken, String> {
    let data_dir = webview_data_dir();
    fs::create_dir_all(&data_dir)
        .map_err(|error| format!("Could not prepare Spotify sign-in storage: {error}"))?;
    let mut event_loop = new_web_event_loop::<WebEvent>();
    let proxy = event_loop.create_proxy();
    let visible = mode.visible();
    let restore_cookie = matches!(mode, WebWindowMode::Refresh);
    let saved_sp_dc = saved_sp_dc
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let initial_url = if restore_cookie && saved_sp_dc.is_some() {
        "about:blank"
    } else {
        mode.url()
    };
    let window = web_window_builder(mode.title(), 560.0, 760.0, visible)
        .build(&event_loop)
        .map_err(|error| format!("Could not open Spotify sign-in window: {error}"))?;
    let mut web_context = WebContext::new(Some(data_dir));
    let builder = WebViewBuilder::new_with_web_context(&mut web_context)
        .with_url(initial_url)
        .with_user_agent(WEB_USER_AGENT)
        .with_initialization_script(SPOTIFY_WEB_SCRIPT)
        .with_visible(visible)
        .with_devtools(visible)
        .with_navigation_handler(|_| true)
        .with_ipc_handler(move |request| {
            if let Ok(message) = serde_json::from_str::<WebTokenMessage>(request.body()) {
                if message.kind == "tunerust-spotify-token" && valid_access_token(&message.token) {
                    let _ = proxy.send_event(WebEvent::Token(message.token));
                }
            }
        });
    let webview = build_window_webview(builder, &window)?;
    if restore_cookie {
        if let Some(sp_dc) = saved_sp_dc {
            restore_web_cookie(&webview, sp_dc)?;
            webview
                .load_url(mode.url())
                .map_err(|error| format!("Could not open Spotify web player: {error}"))?;
        }
    }
    let deadline = Instant::now() + mode.timeout();
    let mut captured: Option<String> = None;
    let mut closed = false;
    event_loop.run_return(|event, _, control_flow| {
        match event {
            Event::UserEvent(WebEvent::Token(token)) => {
                if captured.is_none() {
                    captured = Some(token);
                }
                *control_flow = ControlFlow::Exit;
            }
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                closed = true;
                *control_flow = ControlFlow::Exit;
            }
            _ => {}
        }
        if captured.is_none() && !closed {
            if Instant::now() >= deadline {
                *control_flow = ControlFlow::Exit;
            } else {
                *control_flow = ControlFlow::WaitUntil(deadline);
            }
        }
    });

    let result = if let Some(token) = captured {
        Ok(CapturedWebToken {
            access_token: token,
            sp_dc: read_cookie(&webview, "sp_dc"),
        })
    } else if closed {
        Err(mode.closed_message().to_string())
    } else {
        Err(mode.timeout_message().to_string())
    };
    drop(webview);
    drop(web_context);
    drop(window);
    result
}

fn clear_web_session() -> Result<(), String> {
    let data_dir = webview_data_dir();
    if !data_dir.exists() {
        return Ok(());
    }
    let cleared = (|| -> Result<(), String> {
        let mut event_loop = new_web_event_loop::<()>();
        let window = web_window_builder("TuneRust Spotify cleanup", 1.0, 1.0, false)
            .build(&event_loop)
            .map_err(|error| format!("Could not open Spotify cleanup window: {error}"))?;
        let mut web_context = WebContext::new(Some(data_dir.clone()));
        let builder = WebViewBuilder::new_with_web_context(&mut web_context)
            .with_url("about:blank")
            .with_user_agent(WEB_USER_AGENT)
            .with_visible(false);
        let webview = build_window_webview(builder, &window)?;
        webview
            .clear_all_browsing_data()
            .map_err(|error| format!("Could not clear Spotify browsing data: {error}"))?;
        let deadline = Instant::now() + Duration::from_millis(1500);
        event_loop.run_return(|_, _, control_flow| {
            if Instant::now() >= deadline {
                *control_flow = ControlFlow::Exit;
            } else {
                *control_flow = ControlFlow::WaitUntil(deadline);
            }
        });
        drop(webview);
        drop(web_context);
        drop(window);
        Ok(())
    })();
    if cleared.is_err() || data_dir.exists() {
        let _ = fs::remove_dir_all(&data_dir);
    }
    Ok(())
}

async fn response_json(response: Response, operation: &str) -> Result<Value, String> {
    let status: StatusCode = response.status();
    let content_type = response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("unknown")
        .to_string();
    let body = response
        .text()
        .await
        .map_err(|error| format!("{operation} response could not be read: {error}"))?;
    parse_response_body(status, &content_type, &body, operation)
}

fn parse_response_body(
    status: StatusCode,
    content_type: &str,
    body: &str,
    operation: &str,
) -> Result<Value, String> {
    let payload: Value = match serde_json::from_str(body) {
        Ok(payload) => payload,
        Err(_error) if !status.is_success() => {
            let preview: String = body.trim().chars().take(240).collect();
            let details = if preview.is_empty() {
                "The server returned an empty response.".to_string()
            } else {
                format!("Response: {preview}")
            };
            return Err(format!(
                "{operation} failed (HTTP {status}, content type {content_type}). {details}"
            ));
        }
        Err(error) => {
            return Err(format!(
                "{operation} returned invalid JSON (HTTP {status}, content type {content_type}): {error}"
            ));
        }
    };
    if !status.is_success() {
        let message = payload
            .get("error_description")
            .and_then(Value::as_str)
            .or_else(|| {
                payload
                    .get("error")
                    .and_then(|error| error.get("message"))
                    .and_then(Value::as_str)
            })
            .or_else(|| payload.get("error").and_then(Value::as_str))
            .unwrap_or("The request was rejected.");
        return Err(format!(
            "{operation} failed (HTTP {status}, content type {content_type}): {message}"
        ));
    }
    if let Some(error) = payload.get("error") {
        let message = error
            .get("message")
            .and_then(Value::as_str)
            .or_else(|| error.as_str())
            .unwrap_or("The request was rejected.");
        return Err(format!("{operation} failed: {message}"));
    }
    Ok(payload)
}

fn spotify_api_url(endpoint: &str) -> Result<Url, String> {
    let url = if endpoint.starts_with("https://") {
        Url::parse(endpoint)
    } else {
        Url::parse(API_BASE).and_then(|base| base.join(endpoint))
    }
    .map_err(|error| format!("Spotify returned an invalid API URL: {error}"))?;
    if url.scheme() != "https" || url.host_str() != Some("api.spotify.com") {
        return Err("Spotify returned an unexpected API host.".to_string());
    }
    Ok(url)
}

fn http_client() -> Result<Client, String> {
    Client::builder()
        .timeout(Duration::from_secs(20))
        .user_agent(concat!("TuneRust/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|error| format!("Could not create Spotify client: {error}"))
}

fn save_session(
    state: &SpotifyState,
    store: &Store,
    session: SpotifySession,
) -> Result<(), String> {
    persist_session(store, &session)?;
    state.set_session(session)
}

fn persist_session(store: &Store, session: &SpotifySession) -> Result<(), String> {
    store.save_preferences(&json!({
        "spotifyAccessToken": session.access_token,
        "spotifyRefreshToken": Value::Null,
        "spotifySpDc": session.sp_dc,
        "spotifySpKey": Value::Null,
        "spotifyTokenExpiresAt": session.expires_at,
        "spotifyUser": session.user
    }))?;
    Ok(())
}

fn required_text(value: Option<&Value>, label: &str) -> Result<String, String> {
    value
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .ok_or_else(|| format!("Spotify {label} is required."))
}

fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::{
        gql_hash, gql_hash_candidates, graphql_request_body, normalize_gql_track, normalize_track,
        now_millis, parse_gql_liked_tracks, parse_gql_playlist_tracks, parse_gql_playlists,
        parse_profile_user, parse_response_body, parse_rest_user, spotify_api_url,
        spotify_graphql_url, valid_access_token, SpotifyState,
    };
    use reqwest::StatusCode;
    use serde_json::{json, Value};

    #[test]
    fn spotify_track_response_maps_to_the_player_track_shape() {
        let track = normalize_track(&json!({
            "id": "123",
            "name": "Song",
            "artists": [{"name": "Artist"}],
            "album": {"name": "Album", "images": [{"url": "https://img.test/cover.jpg"}]},
            "duration_ms": 125000
        }))
        .unwrap();
        assert_eq!(track["id"], "spotify:123");
        assert_eq!(track["artist"], "Artist");
        assert_eq!(track["duration"], 125);
        assert_eq!(track["source"], "spotify");
    }

    #[test]
    fn graphql_request_uses_the_persisted_query_format_and_expected_host() {
        let variables = json!({"limit": 50, "offset": 0});
        let (hash, _) = gql_hash("fetchLibraryTracks").unwrap();
        let body = graphql_request_body("fetchLibraryTracks", hash, variables.clone());
        assert_eq!(body["operationName"], "fetchLibraryTracks");
        assert_eq!(body["variables"], variables);
        assert_eq!(body["extensions"]["persistedQuery"]["version"], 1);
        assert_eq!(body["extensions"]["persistedQuery"]["sha256Hash"], hash);
        assert_eq!(
            spotify_graphql_url().unwrap().host_str(),
            Some("api-partner.spotify.com")
        );
        for operation in [
            "profileAttributes",
            "libraryV3",
            "fetchPlaylist",
            "fetchLibraryTracks",
            "searchDesktop",
            "home",
        ] {
            assert_eq!(gql_hash(operation).unwrap().0.len(), 64);
            assert_eq!(gql_hash_candidates(operation).unwrap().len(), 1);
        }
        assert!(gql_hash("unknownOperation").is_err());
    }

    #[test]
    fn graphql_liked_tracks_parse_to_the_player_track_shape() {
        let payload = json!({
            "data": {"me": {"library": {"tracks": {
                "totalCount": 1,
                "items": [{
                    "track": {
                        "_uri": "spotify:track:track-id",
                        "data": {
                            "name": "Song",
                            "artists": {"items": [{"profile": {"name": "Artist"}}]},
                            "albumOfTrack": {
                                "name": "Album",
                                "coverArt": {"sources": [{"url": "https://img.test/cover.jpg"}]}
                            },
                            "duration": {"totalMilliseconds": 125000}
                        }
                    }
                }]
            }}}}
        });
        let (tracks, page_count, total) = parse_gql_liked_tracks(&payload).unwrap();
        assert_eq!(page_count, 1);
        assert_eq!(total, 1);
        assert_eq!(tracks[0]["id"], "spotify:track-id");
        assert_eq!(tracks[0]["title"], "Song");
        assert_eq!(tracks[0]["artist"], "Artist");
        assert_eq!(tracks[0]["album"], "Album");
        assert_eq!(tracks[0]["duration"], 125);
        assert_eq!(tracks[0]["thumbnail"], "https://img.test/cover.jpg");
    }

    #[test]
    fn graphql_playlist_responses_parse_list_and_track_pages() {
        let playlists_payload = json!({
            "data": {"me": {"libraryV3": {
                "totalCount": 1,
                "items": [{
                    "item": {
                        "__typename": "PlaylistResponseWrapper",
                        "_uri": "spotify:playlist:playlist-id",
                        "data": {
                            "name": "Favorites",
                            "description": "Saved",
                            "content": {"totalCount": 3},
                            "images": {"items": [{"sources": [{"url": "https://img.test/list.jpg"}]}]}
                        }
                    }
                }]
            }}}
        });
        let (playlists, playlist_count, total_playlists) =
            parse_gql_playlists(&playlists_payload).unwrap();
        assert_eq!(playlist_count, 1);
        assert_eq!(total_playlists, 1);
        assert_eq!(playlists[0]["id"], "playlist-id");
        assert_eq!(playlists[0]["name"], "Favorites");
        assert_eq!(playlists[0]["trackCount"], 3);
        assert_eq!(playlists[0]["thumbnail"], "https://img.test/list.jpg");

        let mut missing_count_payload = playlists_payload.clone();
        missing_count_payload
            .pointer_mut("/data/me/libraryV3/items/0/item/data")
            .and_then(Value::as_object_mut)
            .unwrap()
            .remove("content");
        let (playlists_without_counts, _, _) = parse_gql_playlists(&missing_count_payload).unwrap();
        assert!(playlists_without_counts[0]["trackCount"].is_null());

        let tracks_payload = json!({
            "data": {"playlistV2": {"content": {
                "totalCount": 1,
                "items": [{
                    "itemV2": {
                        "_uri": "spotify:track:track-id",
                        "data": {
                            "name": "Song",
                            "artists": {"items": [{"profile": {"name": "Artist"}}]},
                            "albumOfTrack": {"name": "Album"},
                            "duration": {"totalMilliseconds": 90000}
                        }
                    }
                }]
            }}}
        });
        let (tracks, track_count, total_tracks) =
            parse_gql_playlist_tracks(&tracks_payload).unwrap();
        assert_eq!(track_count, 1);
        assert_eq!(total_tracks, 1);
        assert_eq!(tracks[0]["id"], "spotify:track-id");
        assert_eq!(tracks[0]["artist"], "Artist");
    }

    #[test]
    fn graphql_track_parser_skips_local_tracks_and_accepts_uri_override() {
        let track = json!({
            "name": "Song",
            "artists": {"items": [{"profile": {"name": "Artist"}}]},
            "durationMs": 90000
        });
        assert!(normalize_gql_track(&track, Some("spotify:local:Artist:Song")).is_none());
        assert_eq!(
            normalize_gql_track(&track, Some("spotify:track:track-id")).unwrap()["id"],
            "spotify:track-id"
        );
    }

    #[test]
    fn pagination_does_not_allow_forwarding_tokens_to_other_hosts() {
        assert!(spotify_api_url("https://api.spotify.com/v1/me").is_ok());
        assert!(spotify_api_url("https://example.com/steal").is_err());
    }

    #[test]
    fn spotify_non_json_errors_report_status_and_response_type() {
        let error = parse_response_body(
            StatusCode::FORBIDDEN,
            "text/plain",
            "access is not enabled for this user",
            "Spotify account verification",
        )
        .unwrap_err();
        assert!(error.contains("HTTP 403"));
        assert!(error.contains("text/plain"));
        assert!(error.contains("access is not enabled for this user"));
    }

    #[test]
    fn webview_captured_tokens_are_strictly_validated() {
        assert!(valid_access_token(
            "BQabcdefghijklmnopqrstuvwxyz1234567890"
        ));
        assert!(!valid_access_token("short"));
        assert!(!valid_access_token(
            "BQabcdefghijklmnopqrstuvwxyz1234567890 with space"
        ));
        assert!(!valid_access_token(&"a".repeat(8193)));
    }

    #[test]
    fn spotify_profile_parsers_handle_graphql_and_rest_fallbacks() {
        let graphql_user = parse_profile_user(&json!({
            "data": {"me": {"profile": {
                "uri": "spotify:user:alice",
                "name": "Alice",
                "avatar": {"sources": [{"url": "https://img.test/alice.jpg"}]}
            }}}
        }))
        .unwrap();
        assert_eq!(graphql_user.id, "alice");
        assert_eq!(graphql_user.display_name, "Alice");
        assert_eq!(
            graphql_user.avatar_url.as_deref(),
            Some("https://img.test/alice.jpg")
        );

        let rest_user = parse_rest_user(&json!({
            "id": "bob",
            "display_name": "Bob",
            "images": [{"url": "https://img.test/bob.jpg"}],
            "product": "premium"
        }))
        .unwrap();
        assert_eq!(rest_user.id, "bob");
        assert_eq!(rest_user.display_name, "Bob");
        assert_eq!(rest_user.avatar_url.as_deref(), Some("https://img.test/bob.jpg"));
        assert_eq!(rest_user.product.as_deref(), Some("premium"));
    }

    #[test]
    fn spotify_status_requires_cookie_or_live_token() {
        let with_cookie = SpotifyState::new(json!({"spDc": "cookie"})).unwrap();
        assert_eq!(with_cookie.status().unwrap()["connected"], true);
        let empty = SpotifyState::new(json!({})).unwrap();
        assert_eq!(empty.status().unwrap()["connected"], false);
        let expired = SpotifyState::new(json!({"accessToken": "token", "expiresAt": 1})).unwrap();
        assert_eq!(expired.status().unwrap()["connected"], false);
        let expired_with_user = SpotifyState::new(json!({
            "accessToken": "token",
            "expiresAt": 1,
            "user": {"id": "alice"}
        }))
        .unwrap();
        assert_eq!(expired_with_user.status().unwrap()["connected"], true);
    }

    #[test]
    fn spotify_refresh_is_needed_before_token_expiry() {
        let now = now_millis();
        let live = SpotifyState::new(json!({
            "accessToken": "live-token",
            "expiresAt": now + 3_600_000,
            "user": {"id": "alice"}
        }))
        .unwrap();
        assert_eq!(live.token_needs_refresh().unwrap(), false);
        let expiring = SpotifyState::new(json!({
            "accessToken": "live-token",
            "expiresAt": now + 30_000,
            "user": {"id": "alice"}
        }))
        .unwrap();
        assert_eq!(expiring.token_needs_refresh().unwrap(), true);
        let expired = SpotifyState::new(json!({
            "accessToken": "live-token",
            "expiresAt": 1,
            "user": {"id": "alice"}
        }))
        .unwrap();
        assert_eq!(expired.token_needs_refresh().unwrap(), true);
        let empty = SpotifyState::new(json!({})).unwrap();
        assert_eq!(empty.token_needs_refresh().unwrap(), false);
    }

    #[test]
    fn refresh_without_saved_login_fails_without_opening_a_webview() {
        let directory = tempfile::tempdir().unwrap();
        let store =
            crate::storage::Store::open(directory.path().join("library-data.json")).unwrap();
        let state = SpotifyState::new(json!({})).unwrap();
        let result = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(super::ensure_access_token(&state, &store, None));
        assert_eq!(result.unwrap_err(), "Not connected to Spotify.");
    }
}

// Spotify authentication, token refresh, TOTP generation, and persisted-query
// hashes are adapted from ArchiveTune's spotifycore (GPL-3.0):
// https://github.com/rukamori/ArchiveTune/tree/main/spotifycore
use crate::{storage::Store, ytmusic};
use reqwest::{header::CONTENT_TYPE, Client, Response, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha1::{Digest, Sha1};
use std::{
    sync::Mutex,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use url::Url;

const API_BASE: &str = "https://api.spotify.com/v1";
const GRAPHQL_URL: &str = "https://api-partner.spotify.com/pathfinder/v2/query";
const TOKEN_URL: &str = "https://open.spotify.com/api/token";
const SERVER_TIME_URL: &str = "https://open.spotify.com/api/server-time";
const NUANCE_URL: &str =
    "https://gist.githubusercontent.com/sonic-liberation/22ed9c6ba463899e933427f7de1f0eef/raw/nuances.json";
const NUANCE_CACHE_TTL: Duration = Duration::from_secs(5 * 60);
pub const LOGIN_URL: &str =
    "https://accounts.spotify.com/login?continue=https%3A%2F%2Fopen.spotify.com%2F";
const MAX_GRAPHQL_RETRIES: usize = 3;
const MAX_GRAPHQL_RETRY_WAIT: u64 = 15;
const TOKEN_EXPIRY_GRACE_MS: u64 = 60_000;
const WEB_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
struct SpotifySession {
    access_token: Option<String>,
    sp_dc: Option<String>,
    sp_key: Option<String>,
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
}

impl SpotifyState {
    pub fn new(saved_session: Value) -> Result<Self, String> {
        let session = serde_json::from_value(saved_session)
            .map_err(|error| format!("Could not load saved Spotify session: {error}"))?;
        Ok(Self {
            session: Mutex::new(session),
            refresh_lock: tokio::sync::Mutex::new(()),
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
        let has_live_token = session
            .access_token
            .as_deref()
            .map(|token| !token.trim().is_empty())
            .unwrap_or(false)
            && session
                .expires_at
                .map(|expires_at| expires_at > now_millis())
                .unwrap_or(false);
        Ok(json!({
            "connected": has_cookie || has_live_token,
            "user": session.user
        }))
    }
}

pub async fn connect(
    state: &SpotifyState,
    store: &Store,
    raw_sp_dc: &str,
    raw_sp_key: &str,
) -> Result<Value, String> {
    let (sp_dc, sp_key) = normalize_cookie_inputs(raw_sp_dc, raw_sp_key)?;
    let token = fetch_internal_token(&sp_dc, &sp_key).await?;
    let user = spotify_user(&token.access_token).await.ok();
    let session = SpotifySession {
        access_token: Some(token.access_token),
        sp_dc: Some(sp_dc),
        sp_key: if sp_key.is_empty() {
            None
        } else {
            Some(sp_key)
        },
        expires_at: Some(token.expires_at),
        user: user.clone(),
    };
    save_session(state, store, session)?;
    Ok(json!({"ok": true, "user": user}))
}

pub fn disconnect(state: &SpotifyState, store: &Store) -> Result<Value, String> {
    let session = SpotifySession::default();
    persist_session(store, &session)?;
    state.set_session(session)?;
    Ok(json!({"ok": true}))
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
    let can_reuse_stored_token = match (&session.access_token, session.expires_at) {
        (Some(token), Some(expires_at)) => {
            !token.is_empty()
                && expires_at
                    > now_millis().saturating_add(TOKEN_EXPIRY_GRACE_MS)
                && rejected_access_token
                    .map(|rejected| rejected != token)
                    .unwrap_or(true)
        }
        _ => false,
    };
    if can_reuse_stored_token {
        return Ok(session.access_token.unwrap_or_default());
    }

    let sp_dc = session
        .sp_dc
        .clone()
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| {
            "Spotify is not connected. Connect with your Web Player sp_dc cookie first.".to_string()
        })?;
    let sp_key = session.sp_key.clone().unwrap_or_default();
    let token = fetch_internal_token(&sp_dc, &sp_key).await?;
    session.access_token = Some(token.access_token.clone());
    session.expires_at = Some(token.expires_at);
    if let Ok(user) = spotify_user(&token.access_token).await {
        session.user = Some(user);
    }
    persist_session(store, &session)?;
    state.set_session(session)?;
    Ok(token.access_token)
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

#[derive(Clone, Debug, Deserialize, Serialize)]
struct Nuance {
    s: String,
    v: i64,
}

#[derive(Clone)]
struct CachedNuance {
    value: Nuance,
    fetched_at: Instant,
}

static NUANCE_CACHE: Mutex<Option<CachedNuance>> = Mutex::new(None);

fn cached_nuance() -> Option<CachedNuance> {
    NUANCE_CACHE.lock().ok().and_then(|cache| cache.clone())
}

fn fresh_cached_nuance() -> Option<Nuance> {
    cached_nuance()
        .filter(|cached| cached.fetched_at.elapsed() < NUANCE_CACHE_TTL)
        .map(|cached| cached.value)
}

fn store_cached_nuance(value: Nuance) {
    if let Ok(mut cache) = NUANCE_CACHE.lock() {
        *cache = Some(CachedNuance {
            value,
            fetched_at: Instant::now(),
        });
    }
}

fn is_valid_base32_secret(secret: &str) -> bool {
    !secret.trim().is_empty()
        && secret.chars().all(|character| {
            character == '='
                || character.to_ascii_uppercase().is_ascii_uppercase()
                || ('2'..='7').contains(&character)
        })
}

fn parse_latest_nuance(payload: &Value) -> Result<Nuance, String> {
    let items = payload
        .as_array()
        .ok_or_else(|| "Spotify TOTP configuration was not a JSON array.".to_string())?;
    items
        .iter()
        .filter_map(|item| serde_json::from_value::<Nuance>(item.clone()).ok())
        .filter(|nuance| nuance.v > 0 && is_valid_base32_secret(&nuance.s))
        .max_by_key(|nuance| nuance.v)
        .ok_or_else(|| "No valid Spotify TOTP configuration was returned.".to_string())
}

fn base32_decode(input: &str) -> Vec<u8> {
    let mut output = Vec::new();
    let mut buffer: u32 = 0;
    let mut bits_left: u32 = 0;
    for character in input.to_ascii_uppercase().chars() {
        let value = match character {
            'A'..='Z' => character as u32 - 'A' as u32,
            '2'..='7' => character as u32 - '2' as u32 + 26,
            _ => continue,
        };
        buffer = (buffer << 5) | value;
        bits_left += 5;
        if bits_left >= 8 {
            bits_left -= 8;
            output.push(((buffer >> bits_left) & 0xFF) as u8);
        }
    }
    output
}

fn hmac_sha1(key: &[u8], message: &[u8]) -> [u8; 20] {
    let mut key_block = [0u8; 64];
    if key.len() > 64 {
        let digest = Sha1::digest(key);
        key_block[..20].copy_from_slice(&digest);
    } else {
        key_block[..key.len()].copy_from_slice(key);
    }

    let mut inner = Sha1::new();
    for byte in key_block {
        inner.update(&[byte ^ 0x36]);
    }
    inner.update(message);
    let inner_digest = inner.finalize();

    let mut outer = Sha1::new();
    for byte in key_block {
        outer.update(&[byte ^ 0x5c]);
    }
    outer.update(&inner_digest[..]);
    let digest = outer.finalize();
    let mut output = [0u8; 20];
    output.copy_from_slice(&digest);
    output
}

fn generate_totp(secret: &str, server_time_sec: u64) -> String {
    let key = base32_decode(secret);
    let time_step = server_time_sec / 30;
    let counter = time_step.to_be_bytes();
    let hash = hmac_sha1(&key, &counter);
    let offset = (hash[19] & 0x0f) as usize;
    let code = (((hash[offset] & 0x7f) as u32) << 24)
        | ((hash[offset + 1] as u32) << 16)
        | ((hash[offset + 2] as u32) << 8)
        | (hash[offset + 3] as u32);
    format!("{:06}", code % 1_000_000)
}

fn parse_server_time(payload: &Value) -> Result<u64, String> {
    payload
        .get("serverTime")
        .and_then(Value::as_u64)
        .filter(|value| *value > 0)
        .ok_or_else(|| "Spotify server time response was invalid.".to_string())
}

async fn auth_get(
    client: &Client,
    url: &str,
    cookie: Option<&str>,
) -> Result<Response, String> {
    let mut request = client
        .get(url)
        .header("User-Agent", WEB_USER_AGENT)
        .header("Accept", "application/json, text/plain, */*")
        .header("Accept-Language", "en");
    if let Some(cookie) = cookie {
        request = request.header("Cookie", cookie);
    }
    request
        .send()
        .await
        .map_err(|error| format!("Spotify authentication request failed: {error}"))
}

async fn fetch_nuance() -> Result<Nuance, String> {
    if let Some(nuance) = fresh_cached_nuance() {
        return Ok(nuance);
    }
    let fallback = cached_nuance().map(|cached| cached.value);
    let unavailable = || "Spotify authentication is temporarily unavailable. Please try again.".to_string();
    let client = match http_client() {
        Ok(client) => client,
        Err(_) => return fallback.ok_or_else(unavailable),
    };
    let fetched = async {
        let response = auth_get(&client, NUANCE_URL, None).await?;
        let payload = response_json(response, "Spotify TOTP configuration").await?;
        parse_latest_nuance(&payload)
    }
    .await;
    match fetched {
        Ok(nuance) => {
            store_cached_nuance(nuance.clone());
            Ok(nuance)
        }
        Err(_) => fallback.ok_or_else(unavailable),
    }
}

async fn fetch_server_time() -> Result<u64, String> {
    let unavailable = || "Spotify authentication is temporarily unavailable. Please try again.".to_string();
    let client = http_client().map_err(|_| unavailable())?;
    let response = auth_get(&client, SERVER_TIME_URL, None)
        .await
        .map_err(|_| unavailable())?;
    let payload = response_json(response, "Spotify server time")
        .await
        .map_err(|_| unavailable())?;
    parse_server_time(&payload).map_err(|_| unavailable())
}

fn validate_cookie_value(value: &str, label: &str) -> Result<(), String> {
    if value.is_empty()
        || value.len() > 8192
        || value
            .chars()
            .any(|character| character.is_control() || character == ';')
    {
        return Err(format!("Spotify {label} cookie is invalid."));
    }
    Ok(())
}

fn cookie_pairs(input: &str) -> Vec<(String, String)> {
    let trimmed = input.trim();
    let header = trimmed
        .strip_prefix("Cookie:")
        .or_else(|| trimmed.strip_prefix("cookie:"))
        .unwrap_or(trimmed);
    header
        .split(';')
        .filter_map(|part| {
            let (key, value) = part.split_once('=')?;
            let key = key.trim();
            let value = value.trim();
            if key.is_empty() || value.is_empty() {
                None
            } else {
                Some((key.to_string(), value.to_string()))
            }
        })
        .collect()
}

fn normalize_cookie_inputs(raw_sp_dc: &str, raw_sp_key: &str) -> Result<(String, String), String> {
    let raw_dc = raw_sp_dc.trim();
    let mut sp_dc = None;
    let mut supplied_key = None;
    let looks_like_cookie_header = raw_dc.starts_with("sp_dc=")
        || raw_dc.to_ascii_lowercase().starts_with("cookie:")
        || raw_dc.contains(';');
    if looks_like_cookie_header {
        for (key, value) in cookie_pairs(raw_dc) {
            match key.as_str() {
                "sp_dc" => sp_dc = Some(value),
                "sp_key" => supplied_key = Some(value),
                _ => {}
            }
        }
    } else if !raw_dc.is_empty() {
        sp_dc = Some(raw_dc.to_string());
    }

    let raw_key = raw_sp_key.trim();
    let sp_key = if raw_key.is_empty() {
        supplied_key
    } else {
        Some(
            raw_key
                .strip_prefix("sp_key=")
                .unwrap_or(raw_key)
                .split(';')
                .next()
                .unwrap_or("")
                .trim()
                .to_string(),
        )
        .filter(|value| !value.is_empty())
    };

    let sp_dc = sp_dc
        .filter(|value| !value.is_empty())
        .ok_or_else(|| "Enter your Spotify sp_dc cookie.".to_string())?;
    validate_cookie_value(&sp_dc, "sp_dc")?;
    let sp_key = sp_key.unwrap_or_default();
    if !sp_key.is_empty() {
        validate_cookie_value(&sp_key, "sp_key")?;
    }
    Ok((sp_dc, sp_key))
}

struct InternalToken {
    access_token: String,
    expires_at: u64,
}

fn parse_internal_token(payload: &Value) -> Result<InternalToken, String> {
    let anonymous = payload
        .get("isAnonymous")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let access_token = payload
        .get("accessToken")
        .and_then(Value::as_str)
        .filter(|token| !token.is_empty());
    let Some(access_token) = access_token.filter(|_| !anonymous) else {
        return Err(
            "Spotify returned an anonymous web-player token. The sp_dc cookie is invalid or expired."
                .to_string(),
        );
    };
    let expires_at = payload
        .get("accessTokenExpirationTimestampMs")
        .and_then(Value::as_u64)
        .unwrap_or_else(|| now_millis().saturating_add(3_600_000));
    Ok(InternalToken {
        access_token: access_token.to_string(),
        expires_at,
    })
}

async fn fetch_internal_token(sp_dc: &str, sp_key: &str) -> Result<InternalToken, String> {
    validate_cookie_value(sp_dc, "sp_dc")?;
    if !sp_key.is_empty() {
        validate_cookie_value(sp_key, "sp_key")?;
    }
    let nuance = fetch_nuance().await?;
    let server_time = fetch_server_time().await?;
    let totp = generate_totp(&nuance.s, server_time);
    let mut url =
        Url::parse(TOKEN_URL).map_err(|error| format!("Could not create Spotify token URL: {error}"))?;
    url.query_pairs_mut()
        .append_pair("reason", "transport")
        .append_pair("productType", "web-player")
        .append_pair("totp", &totp)
        .append_pair("totpServer", &totp)
        .append_pair("totpVer", &nuance.v.to_string());
    let cookie_header = if sp_key.is_empty() {
        format!("sp_dc={sp_dc}")
    } else {
        format!("sp_dc={sp_dc}; sp_key={sp_key}")
    };
    let client = http_client()?;
    let response = auth_get(&client, url.as_str(), Some(&cookie_header)).await?;
    let payload = response_json(response, "Spotify web-player token request").await?;
    parse_internal_token(&payload)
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
        "spotifySpKey": session.sp_key,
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
        base32_decode, generate_totp, gql_hash, gql_hash_candidates, graphql_request_body,
        is_valid_base32_secret, normalize_cookie_inputs, normalize_gql_track, normalize_track,
        parse_gql_liked_tracks, parse_gql_playlist_tracks, parse_gql_playlists,
        parse_internal_token, parse_latest_nuance, parse_profile_user, parse_response_body,
        parse_rest_user, parse_server_time, spotify_api_url, spotify_graphql_url, SpotifyState,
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
    fn archive_tune_totp_matches_rfc6238_vectors() {
        let secret = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";
        assert_eq!(base32_decode(secret), b"12345678901234567890");
        assert_eq!(generate_totp(secret, 59), "287082");
        assert_eq!(generate_totp(secret, 1111111109), "081804");
        assert_eq!(generate_totp(secret, 1234567890), "005924");
        assert_eq!(generate_totp(secret, 20000000000), "353130");
    }

    #[test]
    fn nuance_selection_ignores_invalid_entries_and_picks_latest_version() {
        let payload = json!([
            {"s": "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ", "v": 61},
            {"s": "not-base32!", "v": 99},
            {"s": "MZXW6YTBOI======", "v": 60}
        ]);
        let nuance = parse_latest_nuance(&payload).unwrap();
        assert_eq!(nuance.v, 61);
        assert!(is_valid_base32_secret(&nuance.s));
        assert!(!is_valid_base32_secret("bad!"));
        assert!(parse_latest_nuance(&json!([{"s": "bad!", "v": 1}])).is_err());
    }

    #[test]
    fn cookie_inputs_accept_raw_values_and_cookie_headers() {
        assert_eq!(
            normalize_cookie_inputs("  sp-dc-value  ", "").unwrap(),
            ("sp-dc-value".to_string(), String::new())
        );
        assert_eq!(
            normalize_cookie_inputs("sp_dc=abc; sp_key=xyz", "").unwrap(),
            ("abc".to_string(), "xyz".to_string())
        );
        assert_eq!(
            normalize_cookie_inputs("abc", "sp_key=xyz; Path=/").unwrap(),
            ("abc".to_string(), "xyz".to_string())
        );
        assert!(normalize_cookie_inputs("", "").is_err());
        assert!(normalize_cookie_inputs("abc\nCookie: evil", "").is_err());
    }

    #[test]
    fn internal_token_and_server_time_responses_are_validated() {
        let token = parse_internal_token(&json!({
            "accessToken": "token",
            "accessTokenExpirationTimestampMs": 1234,
            "isAnonymous": false
        }))
        .unwrap();
        assert_eq!(token.access_token, "token");
        assert_eq!(token.expires_at, 1234);
        assert!(parse_internal_token(&json!({"accessToken": "", "isAnonymous": false})).is_err());
        assert!(parse_internal_token(&json!({"accessToken": "token", "isAnonymous": true})).is_err());
        assert_eq!(
            parse_server_time(&json!({"serverTime": 1700000000})).unwrap(),
            1700000000
        );
        assert!(parse_server_time(&json!({"serverTime": 0})).is_err());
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
    }
}

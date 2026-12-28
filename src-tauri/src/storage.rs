use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;

pub struct Store {
    path: PathBuf,
    data: Mutex<Value>,
}

impl Store {
    pub fn open(path: PathBuf) -> Result<Self, String> {
        let data = if path.exists() {
            let contents = fs::read_to_string(&path)
                .map_err(|error| format!("Could not read library data: {error}"))?;
            serde_json::from_str(&contents)
                .map_err(|error| format!("Could not parse library data: {error}"))?
        } else {
            default_data()
        };
        Ok(Self {
            path,
            data: Mutex::new(normalize(data)),
        })
    }

    pub fn get_state(&self) -> Result<Value, String> {
        self.data
            .lock()
            .map(|data| {
                let mut state = data.clone();
                if let Some(preferences) =
                    state.get_mut("preferences").and_then(Value::as_object_mut)
                {
                    preferences.remove("listenbrainzToken");
                    preferences.remove("librefmSessionKey");
                    preferences.remove("spotifyAccessToken");
                    preferences.remove("spotifyRefreshToken");
                    preferences.remove("spotifySpDc");
                    preferences.remove("spotifySpKey");
                    preferences.remove("youtubeCookie");
                    preferences.remove("aiApiKey");
                }
                state
            })
            .map_err(|_| "Library data lock was poisoned".to_string())
    }

    pub fn get_spotify_session(&self) -> Result<Value, String> {
        let data = self
            .data
            .lock()
            .map_err(|_| "Library data lock was poisoned".to_string())?;
        let preferences = data.get("preferences").and_then(Value::as_object);
        Ok(json!({
            "accessToken": preferences.and_then(|values| values.get("spotifyAccessToken")).cloned().unwrap_or(Value::Null),
            "refreshToken": preferences.and_then(|values| values.get("spotifyRefreshToken")).cloned().unwrap_or(Value::Null),
            "spDc": preferences.and_then(|values| values.get("spotifySpDc")).cloned().unwrap_or(Value::Null),
            "spKey": preferences.and_then(|values| values.get("spotifySpKey")).cloned().unwrap_or(Value::Null),
            "expiresAt": preferences.and_then(|values| values.get("spotifyTokenExpiresAt")).cloned().unwrap_or(Value::Null),
            "user": preferences.and_then(|values| values.get("spotifyUser")).cloned().unwrap_or(Value::Null)
        }))
    }

    pub fn get_listenbrainz_session(&self) -> Result<Option<(String, String)>, String> {
        let data = self
            .data
            .lock()
            .map_err(|_| "Library data lock was poisoned".to_string())?;
        let preferences = data.get("preferences").and_then(Value::as_object);
        let username = preferences
            .and_then(|preferences| preferences.get("listenbrainzUsername"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim();
        let token = preferences
            .and_then(|preferences| preferences.get("listenbrainzToken"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim();
        if username.is_empty() || token.is_empty() {
            Ok(None)
        } else {
            Ok(Some((username.to_string(), token.to_string())))
        }
    }

    pub fn get_librefm_session(&self) -> Result<Option<(String, String)>, String> {
        let data = self
            .data
            .lock()
            .map_err(|_| "Library data lock was poisoned".to_string())?;
        let preferences = data.get("preferences").and_then(Value::as_object);
        let username = preferences
            .and_then(|preferences| preferences.get("librefmUsername"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim();
        let session_key = preferences
            .and_then(|preferences| preferences.get("librefmSessionKey"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim();
        if username.is_empty() || session_key.is_empty() {
            Ok(None)
        } else {
            Ok(Some((username.to_string(), session_key.to_string())))
        }
    }

    pub fn get_youtube_cookie(&self) -> Result<Option<String>, String> {
        let data = self
            .data
            .lock()
            .map_err(|_| "Library data lock was poisoned".to_string())?;
        Ok(data
            .pointer("/preferences/youtubeCookie")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|cookie| !cookie.is_empty())
            .map(str::to_string))
    }

    pub fn save_youtube_cookie(&self, cookie: Option<&str>) -> Result<Value, String> {
        let trimmed = cookie.map(str::trim).filter(|cookie| !cookie.is_empty());
        self.update(|data| {
            let preferences = data["preferences"]
                .as_object_mut()
                .ok_or_else(|| "Preferences have invalid data".to_string())?;
            match trimmed {
                Some(cookie) => {
                    preferences.insert("youtubeCookie".into(), Value::String(cookie.to_string()));
                }
                None => {
                    preferences.remove("youtubeCookie");
                }
            }
            Ok(Value::Null)
        })?;
        Ok(json!({"connected": trimmed.is_some()}))
    }

    pub fn get_ai_config(&self) -> Result<Value, String> {
        let data = self
            .data
            .lock()
            .map_err(|_| "Library data lock was poisoned".to_string())?;
        Ok(crate::ai::config_from_preferences(&data["preferences"]))
    }

    pub fn save_ai_config(&self, input: &Value) -> Result<Value, String> {
        let current = self.get_ai_config()?;
        let next = crate::ai::merge_config_input(input, &current);
        self.update(|data| {
            let preferences = data["preferences"]
                .as_object_mut()
                .ok_or_else(|| "Preferences have invalid data".to_string())?;
            preferences.insert("aiProvider".into(), next["provider"].clone());
            preferences.insert("aiApiKey".into(), next["apiKey"].clone());
            preferences.insert("aiModel".into(), next["model"].clone());
            preferences.insert(
                "aiTargetLanguage".into(),
                next["targetLanguage"].clone(),
            );
            Ok(Value::Null)
        })?;
        Ok(crate::ai::public_config(&next))
    }

    pub fn export_backup(&self) -> Result<Value, String> {
        let library = self.get_state()?;
        let podcasts = library["podcastSubscriptions"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        Ok(json!({
            "app": "TuneRust",
            "backupVersion": 1,
            "exportedAt": now_millis(),
            "library": library,
            "podcasts": podcasts
        }))
    }

    pub fn import_backup(&self, backup: &Value) -> Result<Value, String> {
        let library = backup.get("library").unwrap_or(backup);
        if !library.is_object() {
            return Err("Invalid backup format".to_string());
        }
        let podcasts = backup
            .get("podcasts")
            .or_else(|| library.get("podcastSubscriptions"))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        self.update(|data| {
            let mut existing_favorites: HashSet<String> = data["favorites"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|item| item["id"].as_str().map(str::to_string))
                .collect();
            let mut favorites = data["favorites"].as_array().cloned().unwrap_or_default();
            for favorite in library["favorites"].as_array().into_iter().flatten() {
                if let Some(id) = favorite["id"].as_str() {
                    if existing_favorites.insert(id.to_string()) {
                        favorites.push(favorite.clone());
                    }
                }
            }
            data["favorites"] = Value::Array(favorites);

            let mut existing_playlists: HashSet<String> = data["playlists"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|item| item["id"].as_str().map(str::to_string))
                .collect();
            let mut playlists = data["playlists"].as_array().cloned().unwrap_or_default();
            for playlist in library["playlists"].as_array().into_iter().flatten() {
                if let Some(id) = playlist["id"].as_str() {
                    if playlist["name"].is_string() && existing_playlists.insert(id.to_string()) {
                        playlists.push(playlist.clone());
                    }
                }
            }
            data["playlists"] = Value::Array(playlists);

            if let Some(incoming_stats) = library["playStats"].as_object() {
                let stats = data["playStats"]
                    .as_object_mut()
                    .ok_or_else(|| "Listening statistics have invalid data".to_string())?;
                for (key, incoming) in incoming_stats {
                    if !incoming["track"].is_object() {
                        continue;
                    }
                    match stats.get_mut(key) {
                        Some(existing) if existing["track"].is_object() => {
                            let existing_count = existing["playCount"].as_u64().unwrap_or(0);
                            let incoming_count = incoming["playCount"].as_u64().unwrap_or(0);
                            existing["playCount"] = json!(existing_count.max(incoming_count));
                            let existing_time = existing["lastPlayedAt"].as_u64().unwrap_or(0);
                            let incoming_time = incoming["lastPlayedAt"].as_u64().unwrap_or(0);
                            existing["lastPlayedAt"] = json!(existing_time.max(incoming_time));
                        }
                        _ => {
                            stats.insert(key.clone(), incoming.clone());
                        }
                    }
                }
            }

            let current_total = data["totalListeningSeconds"].as_f64().unwrap_or(0.0);
            let backup_total = library["totalListeningSeconds"].as_f64().unwrap_or(0.0);
            data["totalListeningSeconds"] = json!(current_total.max(backup_total));

            let history_empty = data["history"]
                .as_array()
                .map_or(true, Vec::is_empty);
            if history_empty {
                if let Some(incoming_history) = library["history"].as_array() {
                    data["history"] = Value::Array(
                        incoming_history.iter().take(30).cloned().collect(),
                    );
                }
            }

            let mut existing_feeds: HashSet<String> = data["podcastSubscriptions"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|item| item["feedUrl"].as_str().map(str::to_string))
                .collect();
            let subscriptions = array_mut(data, "podcastSubscriptions");
            for show in podcasts {
                if let Some(feed_url) = show["feedUrl"].as_str() {
                    if existing_feeds.insert(feed_url.to_string()) {
                        subscriptions.push(show);
                    }
                }
            }

            Ok(json!({
                "favorites": data["favorites"].as_array().map_or(0, Vec::len),
                "playlists": data["playlists"].as_array().map_or(0, Vec::len),
                "podcasts": data["podcastSubscriptions"].as_array().map_or(0, Vec::len)
            }))
        })
    }

    pub fn export_m3u(&self, playlist_id: &Value) -> Result<String, String> {
        let playlist_id = playlist_id
            .as_str()
            .filter(|id| !id.is_empty())
            .ok_or_else(|| "Playlist id must be a non-empty string".to_string())?;
        let data = self
            .data
            .lock()
            .map_err(|_| "Library data lock was poisoned".to_string())?;
        let playlist = data["playlists"]
            .as_array()
            .and_then(|playlists| playlists.iter().find(|playlist| playlist["id"] == playlist_id))
            .ok_or_else(|| "Playlist not found".to_string())?;
        let name = playlist["name"].as_str().unwrap_or("Playlist");
        let mut lines = vec!["#EXTM3U".to_string(), format!("#PLAYLIST:{name}")];
        for track in playlist["tracks"].as_array().into_iter().flatten() {
            let artist = track["artist"].as_str().unwrap_or("Unknown Artist");
            let title = track["title"].as_str().unwrap_or("Unknown Track");
            let duration = track["duration"].as_f64().unwrap_or(-1.0);
            let duration = if duration > 0.0 {
                duration.round() as i64
            } else {
                -1
            };
            lines.push(format!("#EXTINF:{duration},{artist} - {title}"));
            let source = track["source"].as_str().unwrap_or("local");
            let location = match source {
                "local" => track["path"]
                    .as_str()
                    .map(str::to_string),
                "youtube" => track["id"]
                    .as_str()
                    .map(|id| format!("https://www.youtube.com/watch?v={id}")),
                "spotify" => track["id"]
                    .as_str()
                    .map(|id| format!("https://open.spotify.com/track/{id}")),
                _ => track["streamUrl"]
                    .as_str()
                    .or_else(|| track["stream_url"].as_str())
                    .or_else(|| track["path"].as_str())
                    .map(str::to_string),
            };
            if let Some(location) = location {
                lines.push(location);
            }
        }
        Ok(lines.join("\n"))
    }

    pub fn import_m3u(&self, path: &Path) -> Result<Value, String> {
        let metadata = fs::metadata(path)
            .map_err(|error| format!("Could not open M3U playlist: {error}"))?;
        if metadata.len() > 4 * 1024 * 1024 {
            return Err("M3U playlist is too large to import.".to_string());
        }
        let content = fs::read_to_string(path)
            .map_err(|error| format!("Could not read M3U playlist: {error}"))?;
        let fallback_name = path
            .file_stem()
            .and_then(|name| name.to_str())
            .filter(|name| !name.trim().is_empty())
            .unwrap_or("Imported Playlist");
        let base_dir = path.parent().unwrap_or_else(|| Path::new("."));
        let (name, tracks) = parse_m3u(&content, base_dir, fallback_name);
        let imported_count = tracks.len();
        let playlist = json!({
            "id": format!("pl-{}", Uuid::new_v4()),
            "name": name,
            "tracks": tracks,
            "createdAt": now_millis()
        });
        let playlists = self.update(|data| {
            let playlists = array_mut(data, "playlists");
            playlists.insert(0, playlist.clone());
            Ok(Value::Array(playlists.clone()))
        })?;
        Ok(json!({
            "ok": true,
            "playlistId": playlist["id"],
            "name": playlist["name"],
            "importedCount": imported_count,
            "playlists": playlists
        }))
    }

    pub fn toggle_favorite(&self, track: &Value) -> Result<Value, String> {
        let id = string_field(track, "id")?;
        self.update(|data| {
            let favorites = array_mut(data, "favorites");
            if let Some(position) = favorites.iter().position(|item| item["id"] == id) {
                favorites.remove(position);
            } else {
                favorites.insert(0, track.clone());
            }
            Ok(Value::Array(favorites.clone()))
        })
    }

    pub fn create_playlist(&self, name: &Value) -> Result<Value, String> {
        let name = name.as_str().unwrap_or_default().trim().to_string();
        self.update(|data| {
            if name.is_empty() {
                return Ok(data["playlists"].clone());
            }
            let playlist = json!({
                "id": format!("pl-{}", Uuid::new_v4()),
                "name": name,
                "tracks": [],
                "createdAt": now_millis()
            });
            let playlists = array_mut(data, "playlists");
            playlists.insert(0, playlist);
            Ok(Value::Array(playlists.clone()))
        })
    }

    pub fn delete_playlist(&self, playlist_id: &Value) -> Result<Value, String> {
        let playlist_id = playlist_id.as_str().unwrap_or_default();
        self.update(|data| {
            let playlists = array_mut(data, "playlists");
            playlists.retain(|playlist| playlist["id"] != playlist_id);
            Ok(Value::Array(playlists.clone()))
        })
    }

    pub fn add_track_to_playlist(
        &self,
        playlist_id: &Value,
        track: &Value,
    ) -> Result<Value, String> {
        let playlist_id = playlist_id.as_str().unwrap_or_default();
        let track_id = string_field(track, "id")?;
        self.update(|data| {
            let playlists = array_mut(data, "playlists");
            let playlist = playlists
                .iter_mut()
                .find(|playlist| playlist["id"] == playlist_id)
                .ok_or_else(|| format!("Playlist `{playlist_id}` was not found"))?;
            let tracks = playlist["tracks"]
                .as_array_mut()
                .ok_or_else(|| "Playlist has invalid track data".to_string())?;
            if !tracks.iter().any(|item| item["id"] == track_id) {
                tracks.push(track.clone());
            }
            Ok(Value::Array(playlists.clone()))
        })
    }

    pub fn remove_track_from_playlist(
        &self,
        playlist_id: &Value,
        track_id: &Value,
    ) -> Result<Value, String> {
        let playlist_id = playlist_id.as_str().unwrap_or_default();
        let track_id = track_id.as_str().unwrap_or_default();
        self.update(|data| {
            let playlists = array_mut(data, "playlists");
            let playlist = playlists
                .iter_mut()
                .find(|playlist| playlist["id"] == playlist_id)
                .ok_or_else(|| format!("Playlist `{playlist_id}` was not found"))?;
            let tracks = playlist["tracks"]
                .as_array_mut()
                .ok_or_else(|| "Playlist has invalid track data".to_string())?;
            tracks.retain(|item| item["id"] != track_id);
            Ok(Value::Array(playlists.clone()))
        })
    }

    pub fn record_play(&self, track: &Value) -> Result<Value, String> {
        let id = string_field(track, "id")?;
        self.update(|data| {
            let event_id = format!("play-{}", Uuid::new_v4());
            let played_at = now_millis();
            let play_stats = data["playStats"]
                .as_object_mut()
                .ok_or_else(|| "Listening statistics have invalid data".to_string())?;
            let stat = play_stats
                .entry(id)
                .or_insert_with(|| json!({"track": track, "playCount": 0, "lastPlayedAt": 0}));
            stat["track"] = track.clone();
            stat["playCount"] = json!(stat["playCount"].as_u64().unwrap_or(0) + 1);
            stat["lastPlayedAt"] = json!(played_at);

            let history = array_mut(data, "history");
            history.retain(|item| item["id"] != track["id"]);
            history.insert(0, track.clone());
            history.truncate(30);

            array_mut(data, "listeningEvents").insert(
                0,
                json!({
                    "id": event_id,
                    "track": {
                        "id": track["id"],
                        "title": track["title"],
                        "artist": track["artist"],
                        "album": track["album"],
                        "source": track["source"]
                    },
                    "playedAt": played_at,
                    "listenedSeconds": 0
                }),
            );
            Ok(json!({
                "playStats": data["playStats"],
                "totalListeningSeconds": data["totalListeningSeconds"],
                "playEventId": event_id
            }))
        })
    }

    pub fn record_listening_time(
        &self,
        event_id: &Value,
        seconds: &Value,
    ) -> Result<Value, String> {
        let event_id = event_id
            .as_str()
            .filter(|value| !value.is_empty())
            .ok_or_else(|| "Listening event id must be a non-empty string".to_string())?;
        let seconds = seconds
            .as_f64()
            .filter(|value| value.is_finite() && *value > 0.0 && *value <= 60.0)
            .ok_or_else(|| "Listening time must be between 0 and 60 seconds".to_string())?;
        self.update(|data| {
            let event = array_mut(data, "listeningEvents")
                .iter_mut()
                .find(|event| event["id"].as_str() == Some(event_id))
                .ok_or_else(|| format!("Listening event `{event_id}` was not found"))?;
            event["listenedSeconds"] =
                json!(event["listenedSeconds"].as_f64().unwrap_or(0.0) + seconds);
            let total = data["totalListeningSeconds"].as_f64().unwrap_or(0.0) + seconds;
            data["totalListeningSeconds"] = json!(total);
            Ok(json!({"totalListeningSeconds": total}))
        })
    }

    pub fn get_recap(&self, start_ms: &Value, end_ms: &Value) -> Result<Value, String> {
        let start_ms = start_ms
            .as_f64()
            .filter(|value| value.is_finite())
            .ok_or_else(|| "Recap start must be a timestamp in milliseconds".to_string())?;
        let end_ms = end_ms
            .as_f64()
            .filter(|value| value.is_finite() && *value > start_ms)
            .ok_or_else(|| "Recap end must be after its start".to_string())?;
        let data = self
            .data
            .lock()
            .map_err(|_| "Library data lock was poisoned".to_string())?;

        let mut play_count = 0;
        let mut listening_seconds = 0.0;
        let mut tracks: BTreeMap<String, (Value, u64, f64)> = BTreeMap::new();
        let mut artists: BTreeMap<String, (u64, f64)> = BTreeMap::new();
        for event in data["listeningEvents"]
            .as_array()
            .ok_or_else(|| "Listening events have invalid data".to_string())?
        {
            let Some(played_at) = event["playedAt"].as_f64() else {
                continue;
            };
            if played_at < start_ms || played_at >= end_ms {
                continue;
            }
            let track = &event["track"];
            let Some(id) = track["id"].as_str() else {
                continue;
            };
            let seconds = event["listenedSeconds"].as_f64().unwrap_or(0.0);
            let artist = track["artist"]
                .as_str()
                .filter(|artist| !artist.is_empty())
                .unwrap_or("Unknown artist")
                .to_string();

            play_count += 1;
            listening_seconds += seconds;
            let track_total = tracks
                .entry(id.to_string())
                .or_insert_with(|| (track.clone(), 0, 0.0));
            track_total.1 += 1;
            track_total.2 += seconds;
            let artist_total = artists.entry(artist).or_insert((0, 0.0));
            artist_total.0 += 1;
            artist_total.1 += seconds;
        }

        let unique_tracks = tracks.len();
        let mut top_tracks: Vec<_> = tracks
            .into_iter()
            .map(|(id, (track, plays, listened_seconds))| {
                json!({
                    "id": id,
                    "title": track["title"],
                    "artist": track["artist"],
                    "plays": plays,
                    "listenedSeconds": listened_seconds
                })
            })
            .collect();
        top_tracks.sort_by(|left, right| {
            right["plays"]
                .as_u64()
                .cmp(&left["plays"].as_u64())
                .then_with(|| left["title"].as_str().cmp(&right["title"].as_str()))
        });
        top_tracks.truncate(5);

        let unique_artists = artists.len();
        let mut top_artists: Vec<_> = artists
            .into_iter()
            .map(|(name, (plays, listened_seconds))| {
                json!({
                    "name": name,
                    "plays": plays,
                    "listenedSeconds": listened_seconds
                })
            })
            .collect();
        top_artists.sort_by(|left, right| {
            right["plays"]
                .as_u64()
                .cmp(&left["plays"].as_u64())
                .then_with(|| left["name"].as_str().cmp(&right["name"].as_str()))
        });
        top_artists.truncate(5);

        Ok(json!({
            "playCount": play_count,
            "uniqueTracks": unique_tracks,
            "uniqueArtists": unique_artists,
            "listeningSeconds": listening_seconds,
            "topTracks": top_tracks,
            "topArtists": top_artists
        }))
    }

    pub fn save_preferences(&self, preferences: &Value) -> Result<Value, String> {
        let preferences = preferences
            .as_object()
            .ok_or_else(|| "Preferences must be an object".to_string())?
            .clone();
        self.update(|data| {
            let current = data["preferences"]
                .as_object_mut()
                .ok_or_else(|| "Preferences have invalid data".to_string())?;
            current.extend(preferences);
            Ok(Value::Null)
        })
    }

    pub fn save_directories(&self, directories: &Value) -> Result<Value, String> {
        let directories = directories
            .as_array()
            .ok_or_else(|| "Directories must be an array".to_string())?
            .clone();
        self.update(|data| {
            data["localDirectories"] = Value::Array(directories);
            Ok(Value::Null)
        })
    }

    pub fn get_podcast_subscriptions(&self) -> Result<Value, String> {
        let data = self
            .data
            .lock()
            .map_err(|_| "Library data lock was poisoned".to_string())?;
        Ok(data["podcastSubscriptions"].clone())
    }

    pub fn update_podcast_subscription(
        &self,
        show: &Value,
        subscribe: bool,
    ) -> Result<Value, String> {
        let feed_url = show
            .as_str()
            .or_else(|| show.get("feedUrl").and_then(Value::as_str))
            .filter(|value| !value.is_empty())
            .ok_or_else(|| "Podcast subscription is missing a feed URL".to_string())?;
        self.update(|data| {
            let subscriptions = array_mut(data, "podcastSubscriptions");
            if subscribe {
                if !subscriptions
                    .iter()
                    .any(|item| item["feedUrl"].as_str() == Some(feed_url))
                {
                    if !show.is_object() {
                        return Err("Podcast subscription must be an object".to_string());
                    }
                    subscriptions.insert(0, show.clone());
                }
            } else {
                subscriptions.retain(|item| item["feedUrl"].as_str() != Some(feed_url));
            }
            Ok(Value::Array(subscriptions.clone()))
        })
    }

    pub fn get_installed_addons(&self) -> Result<Value, String> {
        let data = self
            .data
            .lock()
            .map_err(|_| "Library data lock was poisoned".to_string())?;
        Ok(json!({
            "themes": data["installedThemes"],
            "extensions": data["installedExtensions"]
        }))
    }

    pub fn set_addon_installed(
        &self,
        id: &str,
        kind: &str,
        installed: bool,
    ) -> Result<Value, String> {
        let key = match kind {
            "theme" => "installedThemes",
            "extension" => "installedExtensions",
            _ => return Err(format!("Unsupported marketplace package kind: {kind}")),
        };
        self.update(|data| {
            let installed_ids = array_mut(data, key);
            if installed && !installed_ids.iter().any(|item| item.as_str() == Some(id)) {
                installed_ids.push(Value::String(id.to_string()));
            } else if !installed {
                installed_ids.retain(|item| item.as_str() != Some(id));
            }
            Ok(json!({
                "themes": data["installedThemes"],
                "extensions": data["installedExtensions"]
            }))
        })
    }

    fn update<F>(&self, action: F) -> Result<Value, String>
    where
        F: FnOnce(&mut Value) -> Result<Value, String>,
    {
        let mut data = self
            .data
            .lock()
            .map_err(|_| "Library data lock was poisoned".to_string())?;
        let previous = data.clone();
        let result = action(&mut data)?;
        if let Err(error) = persist(&self.path, &data) {
            *data = previous;
            return Err(error);
        }
        Ok(result)
    }
}

fn normalize(mut data: Value) -> Value {
    let defaults = default_data();
    let object = data.as_object_mut();
    let Some(object) = object else {
        return defaults;
    };
    for key in [
        "favorites",
        "playlists",
        "history",
        "installedThemes",
        "installedExtensions",
        "podcastSubscriptions",
        "listeningEvents",
    ] {
        if !object.get(key).map(Value::is_array).unwrap_or(false) {
            object.insert(key.into(), defaults[key].clone());
        }
    }
    if !object
        .get("playStats")
        .map(Value::is_object)
        .unwrap_or(false)
    {
        object.insert("playStats".into(), defaults["playStats"].clone());
    }
    if !object
        .get("localDirectories")
        .map(Value::is_array)
        .unwrap_or(false)
    {
        object.insert(
            "localDirectories".into(),
            defaults["localDirectories"].clone(),
        );
    }
    if !object
        .get("totalListeningSeconds")
        .map(Value::is_number)
        .unwrap_or(false)
    {
        object.insert(
            "totalListeningSeconds".into(),
            defaults["totalListeningSeconds"].clone(),
        );
    }
    let preferences = object
        .entry("preferences")
        .or_insert_with(|| defaults["preferences"].clone());
    if !preferences.is_object() {
        *preferences = defaults["preferences"].clone();
    } else if let (Some(existing), Some(defaults)) = (
        preferences.as_object_mut(),
        defaults["preferences"].as_object(),
    ) {
        for (key, value) in defaults {
            existing.entry(key.clone()).or_insert_with(|| value.clone());
        }
    }
    data
}

fn default_data() -> Value {
    json!({
        "favorites": [],
        "playlists": [],
        "playStats": {},
        "totalListeningSeconds": 0,
        "localDirectories": [],
        "history": [],
        "listeningEvents": [],
        "installedThemes": [],
        "installedExtensions": [],
        "podcastSubscriptions": [],
        "preferences": {
            "theme": "dark",
            "seedColor": "#cbb9f5",
            "canvasEnabled": true,
            "normalization": false,
            "crossfade": 0,
            "lyricsOffset": 0,
            "lyricsFontSize": "medium",
            "lyricsControlsMode": "auto",
            "sponsorBlockEnabled": true,
            "discordRpcEnabled": true,
            "eqBands": [0, 0, 0, 0, 0],
            "eqPreset": "Flat",
            "volume": 1.0
        }
    })
}

fn persist(path: &Path, data: &Value) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| "Library data path has no parent directory".to_string())?;
    fs::create_dir_all(parent)
        .map_err(|error| format!("Could not create library directory: {error}"))?;
    let temporary_path = path.with_extension("json.tmp");
    let contents = serde_json::to_vec_pretty(data)
        .map_err(|error| format!("Could not serialize library data: {error}"))?;
    fs::write(&temporary_path, contents)
        .map_err(|error| format!("Could not write library data: {error}"))?;
    fs::rename(&temporary_path, path)
        .map_err(|error| format!("Could not replace library data: {error}"))
}

fn array_mut<'a>(data: &'a mut Value, key: &str) -> &'a mut Vec<Value> {
    data[key]
        .as_array_mut()
        .expect("normalized library arrays are always arrays")
}

fn string_field<'a>(value: &'a Value, key: &str) -> Result<&'a str, String> {
    value[key]
        .as_str()
        .filter(|value| !value.is_empty())
        .ok_or_else(|| format!("Track is missing a valid `{key}`"))
}

fn extract_youtube_id(line: &str) -> Option<String> {
    let marker = if let Some(index) = line.find("youtu.be/") {
        index + "youtu.be/".len()
    } else if let Some(index) = line.find("v=") {
        index + 2
    } else {
        return None;
    };
    let candidate = line.get(marker..marker + 11)?;
    if candidate.len() == 11
        && candidate
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
    {
        Some(candidate.to_string())
    } else {
        None
    }
}

fn parse_m3u(content: &str, base_dir: &Path, fallback_name: &str) -> (String, Vec<Value>) {
    let mut playlist_name = fallback_name.trim().to_string();
    if playlist_name.is_empty() {
        playlist_name = "Imported Playlist".to_string();
    }
    let mut pending_title = String::new();
    let mut pending_artist = "Unknown Artist".to_string();
    let mut pending_duration = 0i64;
    let mut tracks = Vec::new();
    for raw_line in content.lines() {
        let line = raw_line.trim().trim_start_matches('\u{feff}');
        if line.is_empty() {
            continue;
        }
        if let Some(name) = line.strip_prefix("#PLAYLIST:") {
            let name = name.trim();
            if !name.is_empty() {
                playlist_name = name.to_string();
            }
            continue;
        }
        if let Some(rest) = line.strip_prefix("#EXTINF:") {
            let (duration_part, label) = rest.split_once(',').unwrap_or((rest, ""));
            pending_duration = duration_part
                .trim()
                .parse::<f64>()
                .ok()
                .filter(|duration| duration.is_finite() && *duration > 0.0)
                .map(|duration| duration.round() as i64)
                .unwrap_or(0);
            let label = label.trim();
            if let Some((artist, title)) = label.split_once(" - ") {
                let artist = artist.trim();
                pending_artist = if artist.is_empty() {
                    "Unknown Artist".to_string()
                } else {
                    artist.to_string()
                };
                pending_title = title.trim().to_string();
                if pending_title.is_empty() {
                    pending_title = label.to_string();
                }
            } else {
                pending_title = label.to_string();
                pending_artist = "Unknown Artist".to_string();
            }
            continue;
        }
        if line.starts_with('#') {
            continue;
        }
        if let Some(video_id) = extract_youtube_id(line) {
            tracks.push(json!({
                "id": video_id,
                "title": if pending_title.trim().is_empty() {
                    format!("YouTube Track ({video_id})")
                } else {
                    pending_title.clone()
                },
                "artist": pending_artist,
                "duration": pending_duration,
                "thumbnail": format!("https://i.ytimg.com/vi/{video_id}/hqdefault.jpg"),
                "source": "youtube"
            }));
        } else if line.starts_with("https://") || line.starts_with("http://") {
            tracks.push(json!({
                "id": line,
                "title": if pending_title.trim().is_empty() { line } else { pending_title.as_str() },
                "artist": pending_artist,
                "duration": pending_duration,
                "source": "podcast",
                "streamUrl": line
            }));
        } else {
            let raw_path = Path::new(line);
            let resolved = if raw_path.is_absolute() {
                raw_path.to_path_buf()
            } else {
                base_dir.join(raw_path)
            };
            let resolved_string = resolved.to_string_lossy().to_string();
            let title = if pending_title.trim().is_empty() {
                resolved
                    .file_stem()
                    .and_then(|stem| stem.to_str())
                    .filter(|stem| !stem.is_empty())
                    .unwrap_or("Imported Track")
                    .to_string()
            } else {
                pending_title.clone()
            };
            tracks.push(json!({
                "id": resolved_string,
                "title": title,
                "artist": pending_artist,
                "duration": pending_duration,
                "source": "local",
                "path": resolved_string
            }));
        }
        pending_title.clear();
        pending_artist = "Unknown Artist".to_string();
        pending_duration = 0;
    }
    (playlist_name, tracks)
}

fn now_millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
}

#[cfg(test)]
mod tests {
    use super::{now_millis, Store};
    use serde_json::json;

    #[test]
    fn favorites_and_playlists_survive_reopening_the_store() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("library-data.json");
        let store = Store::open(path.clone()).unwrap();

        store
            .toggle_favorite(&json!({"id": "track-1", "title": "First"}))
            .unwrap();
        store.create_playlist(&json!("Road trip")).unwrap();

        let reopened = Store::open(path).unwrap();
        let data = reopened.get_state().unwrap();
        assert_eq!(data["favorites"][0]["id"], "track-1");
        assert_eq!(data["playlists"][0]["name"], "Road trip");
    }

    #[test]
    fn listenbrainz_session_survives_reopening_without_exposing_its_token_to_the_renderer() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("library-data.json");
        let store = Store::open(path.clone()).unwrap();
        store
            .save_preferences(&json!({
                "listenbrainzUsername": "alice",
                "listenbrainzToken": "private-user-token"
            }))
            .unwrap();

        let reopened = Store::open(path).unwrap();
        assert_eq!(
            reopened.get_listenbrainz_session().unwrap(),
            Some(("alice".to_string(), "private-user-token".to_string()))
        );
        assert!(reopened.get_state().unwrap()["preferences"]
            .get("listenbrainzToken")
            .is_none());
    }

    #[test]
    fn librefm_session_survives_reopening_without_exposing_its_key_to_the_renderer() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("library-data.json");
        let store = Store::open(path.clone()).unwrap();
        store
            .save_preferences(&json!({
                "librefmUsername": "alice",
                "librefmSessionKey": "private-session-key"
            }))
            .unwrap();

        let reopened = Store::open(path).unwrap();
        assert_eq!(
            reopened.get_librefm_session().unwrap(),
            Some(("alice".to_string(), "private-session-key".to_string()))
        );
        assert!(reopened.get_state().unwrap()["preferences"]
            .get("librefmSessionKey")
            .is_none());
    }

    #[test]
    fn spotify_credentials_are_persisted_but_redacted_from_renderer_state() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("library-data.json");
        let store = Store::open(path.clone()).unwrap();
        store
            .save_preferences(&json!({
                "spotifyAccessToken": "private-access-token",
                "spotifyRefreshToken": "private-refresh-token",
                "spotifySpDc": "private-cookie",
                "spotifySpKey": "private-key-cookie",
                "spotifyTokenExpiresAt": 1234,
                "spotifyUser": {"id": "alice"}
            }))
            .unwrap();

        let reopened = Store::open(path).unwrap();
        let session = reopened.get_spotify_session().unwrap();
        assert_eq!(session["accessToken"], "private-access-token");
        assert_eq!(session["refreshToken"], "private-refresh-token");
        assert_eq!(session["spDc"], "private-cookie");
        assert_eq!(session["spKey"], "private-key-cookie");
        let preferences = reopened.get_state().unwrap()["preferences"].clone();
        assert!(preferences.get("spotifyAccessToken").is_none());
        assert!(preferences.get("spotifyRefreshToken").is_none());
        assert!(preferences.get("spotifySpDc").is_none());
        assert!(preferences.get("spotifySpKey").is_none());
    }

    #[test]
    fn toggling_a_favorite_removes_an_existing_track() {
        let directory = tempfile::tempdir().unwrap();
        let store = Store::open(directory.path().join("library-data.json")).unwrap();
        let track = json!({"id": "track-1", "title": "First"});

        store.toggle_favorite(&track).unwrap();
        let favorites = store.toggle_favorite(&track).unwrap();

        assert_eq!(favorites, json!([]));
    }

    #[test]
    fn recording_a_play_returns_updated_statistics() {
        let directory = tempfile::tempdir().unwrap();
        let store = Store::open(directory.path().join("library-data.json")).unwrap();
        let track = json!({"id": "track-1", "title": "First", "duration": 180});

        let result = store.record_play(&track).unwrap();

        assert_eq!(result["playStats"]["track-1"]["playCount"], 1);
        assert_eq!(result["totalListeningSeconds"].as_f64(), Some(0.0));
        assert!(result["playEventId"].as_str().is_some());
        assert_eq!(store.get_state().unwrap()["history"][0]["id"], "track-1");
    }

    #[test]
    fn listening_time_is_aggregated_only_inside_the_requested_recap_period() {
        let directory = tempfile::tempdir().unwrap();
        let store = Store::open(directory.path().join("library-data.json")).unwrap();
        let first = store
            .record_play(&json!({
                "id": "track-1", "title": "First", "artist": "Artist A"
            }))
            .unwrap();
        let event_id = json!(first["playEventId"]);
        store.record_listening_time(&event_id, &json!(45)).unwrap();
        store
            .record_play(&json!({
                "id": "track-2", "title": "Second", "artist": "Artist B"
            }))
            .unwrap();

        let current_time = now_millis();
        let current = store
            .get_recap(&json!(0), &json!(current_time + 10_000))
            .unwrap();
        let outside_period = store
            .get_recap(&json!(current_time + 10_000), &json!(current_time + 20_000))
            .unwrap();

        assert_eq!(current["playCount"], 2);
        assert_eq!(current["uniqueTracks"], 2);
        assert_eq!(current["listeningSeconds"], 45.0);
        assert_eq!(current["topTracks"][0]["id"], "track-1");
        assert_eq!(outside_period["playCount"], 0);
    }

    #[test]
    fn listening_time_rejects_invalid_chunks() {
        let directory = tempfile::tempdir().unwrap();
        let store = Store::open(directory.path().join("library-data.json")).unwrap();
        let event = store.record_play(&json!({"id": "track-1"})).unwrap();

        let error = store
            .record_listening_time(&event["playEventId"], &json!(61))
            .unwrap_err();

        assert_eq!(error, "Listening time must be between 0 and 60 seconds");
    }

    #[test]
    fn native_extensions_are_persisted_without_duplicates() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("library-data.json");
        let store = Store::open(path.clone()).unwrap();

        store
            .set_addon_installed("compact-sidebar", "extension", true)
            .unwrap();
        store
            .set_addon_installed("compact-sidebar", "extension", true)
            .unwrap();
        let reopened = Store::open(path).unwrap();

        assert_eq!(
            reopened.get_installed_addons().unwrap()["extensions"],
            json!(["compact-sidebar"])
        );
    }

    #[test]
    fn youtube_cookie_and_ai_key_stay_private_and_ai_settings_round_trip() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("library-data.json");
        let store = Store::open(path.clone()).unwrap();
        store
            .save_youtube_cookie(Some("SAPISID=private-sid"))
            .unwrap();
        let configured = store
            .save_ai_config(&json!({
                "provider": "openrouter",
                "apiKey": "private-ai-key",
                "model": "google/gemini-2.0-flash-001",
                "targetLanguage": "German"
            }))
            .unwrap();
        assert_eq!(configured["configured"], true);
        assert!(configured.get("apiKey").is_none());

        let reopened = Store::open(path).unwrap();
        assert_eq!(
            reopened.get_youtube_cookie().unwrap().as_deref(),
            Some("SAPISID=private-sid")
        );
        let ai = reopened.get_ai_config().unwrap();
        assert_eq!(ai["apiKey"], "private-ai-key");
        assert_eq!(ai["targetLanguage"], "German");
        let state = reopened.get_state().unwrap();
        assert!(state["preferences"].get("youtubeCookie").is_none());
        assert!(state["preferences"].get("aiApiKey").is_none());

        reopened.save_youtube_cookie(None).unwrap();
        assert!(reopened.get_youtube_cookie().unwrap().is_none());
    }

    #[test]
    fn backup_export_redacts_secrets_and_import_merges_without_duplicates() {
        let directory = tempfile::tempdir().unwrap();
        let first = Store::open(directory.path().join("first.json")).unwrap();
        first
            .toggle_favorite(&json!({"id": "fav-1", "title": "One"}))
            .unwrap();
        first.create_playlist(&json!("Road trip")).unwrap();
        first
            .save_preferences(&json!({"aiApiKey": "should-not-leak"}))
            .unwrap();
        first
            .update_podcast_subscription(
                &json!({"id": "show-1", "title": "Show", "feedUrl": "https://example.test/rss"}),
                true,
            )
            .unwrap();
        let backup = first.export_backup().unwrap();
        assert!(backup["library"]["preferences"].get("aiApiKey").is_none());

        let second = Store::open(directory.path().join("second.json")).unwrap();
        second
            .toggle_favorite(&json!({"id": "fav-2", "title": "Two"}))
            .unwrap();
        let summary = second.import_backup(&backup).unwrap();
        assert_eq!(summary["favorites"], 2);
        assert_eq!(summary["playlists"], 1);
        assert_eq!(summary["podcasts"], 1);
        let state = second.get_state().unwrap();
        let ids: Vec<_> = state["favorites"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|favorite| favorite["id"].as_str())
            .collect();
        assert!(ids.contains(&"fav-1"));
        assert!(ids.contains(&"fav-2"));
    }

    #[test]
    fn m3u_round_trip_exports_and_imports_local_and_online_tracks() {
        let directory = tempfile::tempdir().unwrap();
        let store = Store::open(directory.path().join("library-data.json")).unwrap();
        let playlist = store.create_playlist(&json!("Mixed")).unwrap();
        let playlist_id = playlist[0]["id"].clone();
        store
            .add_track_to_playlist(
                &playlist_id,
                &json!({
                    "id": "local-1",
                    "title": "Local Song",
                    "artist": "Local Artist",
                    "duration": 180,
                    "source": "local",
                    "path": "C:\\Music\\local.mp3"
                }),
            )
            .unwrap();
        store
            .add_track_to_playlist(
                &playlist_id,
                &json!({
                    "id": "abcdefghijk",
                    "title": "Online Song",
                    "artist": "Online Artist",
                    "duration": 200,
                    "source": "youtube"
                }),
            )
            .unwrap();
        let exported = store.export_m3u(&playlist_id).unwrap();
        assert!(exported.contains("#PLAYLIST:Mixed"));
        assert!(exported.contains("https://www.youtube.com/watch?v=abcdefghijk"));

        let m3u_path = directory.path().join("list.m3u8");
        std::fs::write(
            &m3u_path,
            "#EXTM3U\n#EXTINF:123,Artist - Title\nhttps://www.youtube.com/watch?v=abcdefghijk\n#EXTINF:45,Local - File\nsongs/song.mp3\n",
        )
        .unwrap();
        let imported = store.import_m3u(&m3u_path).unwrap();
        assert_eq!(imported["importedCount"], 2);
        let playlists = imported["playlists"].as_array().unwrap();
        assert_eq!(playlists[0]["name"], "list");
        assert_eq!(playlists[0]["tracks"][0]["id"], "abcdefghijk");
        assert_eq!(playlists[0]["tracks"][0]["source"], "youtube");
        assert_eq!(playlists[0]["tracks"][1]["source"], "local");
        assert!(playlists[0]["tracks"][1]["path"]
            .as_str()
            .unwrap()
            .ends_with("songs\\song.mp3")
            || playlists[0]["tracks"][1]["path"]
                .as_str()
                .unwrap()
                .ends_with("songs/song.mp3"));
    }

    #[test]
    fn podcast_subscriptions_are_persisted_idempotently_and_removed_by_feed_url() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("library-data.json");
        let store = Store::open(path.clone()).unwrap();
        let show = json!({"id": "show-1", "title": "Show", "feedUrl": "https://example.test/rss"});

        store.update_podcast_subscription(&show, true).unwrap();
        store.update_podcast_subscription(&show, true).unwrap();
        assert_eq!(store.get_podcast_subscriptions().unwrap(), json!([show]));

        let reopened = Store::open(path).unwrap();
        let subscriptions = reopened
            .update_podcast_subscription(&json!("https://example.test/rss"), false)
            .unwrap();
        assert_eq!(subscriptions, json!([]));
    }
}

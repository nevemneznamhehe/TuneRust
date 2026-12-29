<p align="center">
  <img src="assets/icon.png" alt="TuneRust icon" width="128" height="128" />
</p>

# TuneRust

> **A standalone desktop music player inspired by ArchiveTune, built as a native Rust + Iced application (release 1.3.3).**

[![License: GPL-3.0-only](https://img.shields.io/badge/License-GPL--3.0--only-blue.svg)](LICENSE)
[![Platform](https://img.shields.io/badge/Platform-Windows%20%7C%20Linux-blue.svg)](https://github.com/nevemneznamhehe/TuneRust/releases)
[![Rust](https://img.shields.io/badge/Rust-Iced-DEA584.svg)](https://iced.rs/)

---

## 🌟 Overview

TuneRust is a standalone desktop music player inspired by ArchiveTune Desktop. The desktop UI is written entirely in Rust with **Iced 0.13** and uses **rodio** for local audio playback. Spotify sign-in opens a dedicated native WebView popup (`wry` + `tao`) backed by a persistent web session, and there is no Node.js build step.

### Current implementation status

The native desktop app provides:

* Signal Design themes: Signal Dark, AMOLED Black, and Clean Light
* Desktop sidebar, player footer, MiniPlayer, and full Now Playing overlay
* Local library scanning and metadata, favorites, playlists, and queue controls
* Local audio playback and HTTP audio streaming into `rodio` for YouTube Music tracks and podcast episodes, with seeking, volume, and auto-advance
* Synced LRCLIB lyrics (with optional AI translation) and SponsorBlock lookups
* YouTube Music search, home/category feeds, collection drill-down, stream resolution, and optional account sign-in via a YouTube Music cookie header / `SAPISID`
* Podcast search/RSS feeds with episode playback, Marketplace catalog, and local monthly/yearly listening recaps
* ListenBrainz user-token connection and Libre.fm account connection, both with Now Playing updates and scrobbling (free services, no API key or secret required)
* Spotify sign-in through a built-in Spotify Web Player popup that captures and silently refreshes the Bearer token from the persistent web session, browses Liked Songs and playlists with artwork and track counts, and plays matched tracks through YouTube Music; credentials are stored locally in `library-data.json`
* AI lyrics translation using your own OpenAI, OpenRouter, or Google Gemini API key (stored locally and excluded from exports)
* Together Mode: LAN/VPN listening rooms with a built-in WebSocket host and joinable client
* JSON backup/restore (favorites, playlists, stats, podcasts) and M3U/M3U8 playlist import/export
* Discord Rich Presence with a persistent IPC connection (build/runtime `DISCORD_CLIENT_ID`)
* GitHub release update checks

The repository previously shipped a React/TypeScript + Tauri build. That frontend and the legacy Electron reference implementation have been removed; releases are now built from the Rust sources only.

---

## Download (Windows & Linux)

Releases provide a native Windows installer (`.exe`) and a Linux AppImage (`.AppImage`). GitHub also provides source archives for each release tag.

### Spotify connection

Open **Spotify** in the sidebar and click **Connect with Spotify**. A dedicated Spotify Web Player sign-in popup opens using a persistent local web session:

1. Sign in with your Spotify account in the popup (or continue if the saved web session is already signed in).
2. TuneRust captures the web-player Bearer token from successful Spotify API requests and verifies it with `/v1/me`; if it is not captured automatically, open a playlist or start a track in the popup.
3. After sign-in, browse **Liked Songs** and **Playlists** with artwork and track counts directly in the Spotify page.

The web session is kept in a local WebView data folder so TuneRust can silently refresh expired access tokens without showing the popup again, and the session metadata is persisted in `library-data.json`. Tokens and cookies are hidden from renderer state and backups, and **Disconnect** clears the local session and browsing data. TuneRust resolves selected Spotify tracks through YouTube Music; it does not stream audio from Spotify.

### YouTube Music account

Public YouTube Music search and playback work without an account. To use a signed-in session in **Settings → Integrations → YouTube Music Account**, paste the `Cookie` request header from `music.youtube.com` (or just its `SAPISID` / `__Secure-3PAPISID` value). TuneRust signs its InnerTube requests with a `SAPISIDHASH` authorization header, stores the cookie locally, and hides it from the UI state and backups. Sign out at any time to return to anonymous requests.

### AI lyrics translation

Open a track's **Now Playing** overlay and choose **Translate with AI**. Configure a provider (OpenAI, OpenRouter, or Google Gemini), model, target language, and API key in **Settings → Integrations → AI Lyrics Translation**. Translation requests go directly from the desktop app to the provider you configured; the API key is kept in your local data file, never shown back in the UI, and excluded from backups.

### Together Mode, backups, and M3U

* **Together Mode (Settings → Data & Sync)** hosts a LAN/VPN WebSocket room on port `47820` and broadcasts the current track, play/pause state, and playback position once per second. Enter the host address on another TuneRust instance to join and follow the room state.
* **Backup & Restore** exports favorites, playlists, listening stats, and podcast subscriptions to JSON and merges them back by id without overwriting existing data. Account credentials are never included.
* **M3U import/export** is available under **Library → Playlists** (import `M3U`/`M3U8` files and export any playlist), preserving YouTube links, local paths, and stream URLs.

### Scrobbling

TuneRust supports both **ListenBrainz** and **Libre.fm** at the same time. Connect ListenBrainz with your user token from `listenbrainz.org/profile`, or sign in to Libre.fm with your account credentials. Libre.fm only receives a hashed authentication token during sign-in; TuneRust stores the resulting session key locally and never retains your password. Both services receive Now Playing updates and scrobbles after 50% or 4 minutes of a track (tracks must be at least 30 seconds long). No API key or secret is required for either service.

### Discord Rich Presence

Discord Rich Presence maintains a persistent local IPC connection to show the current track and playback progress while music is playing and clears when playback is paused or disabled. Configure the public `DISCORD_CLIENT_ID` from a Discord Application you own as a build environment variable (GitHub Actions repository variable) **or** as a runtime environment variable. No bot token or client secret is needed. If the variable is missing, the setting remains unavailable.

TuneRust checks the latest release in `nevemneznamhehe/TunerRust` at startup and from **Settings → Check Updates**, then links to that GitHub release. This is a release notification, not an automatic download or installer: users must download and install the release themselves.

---

## 🚀 Development Setup

### Prerequisites

Install Rust via [rustup](https://rustup.rs/) and Python 3 for the yt-dlp helper script.

* **Windows:** Visual Studio Build Tools with **Desktop development with C++**, the MSVC tools, and a Windows SDK.
* **Linux:** `build-essential`, `pkg-config`, `libasound2-dev`, `libdbus-1-dev`, `libgl1-mesa-dev`, `libgtk-3-dev`, `libsoup-3.0-dev`, `libwebkit2gtk-4.1-dev`, `libx11-dev`, `libxcb1-dev`, `libxcursor-dev`, `libxi-dev`, `libxkbcommon-dev`, `libxrandr-dev`, and `libwayland-dev`.

The build workflow downloads the pinned yt-dlp release for the current platform and verifies it against the release's SHA-256 manifest before packaging. To prepare it locally:

```sh
python scripts/prepare_ytdlp.py
```

### Run Locally

```sh
cargo run --manifest-path src-tauri/Cargo.toml
```

### Test and Build

```sh
cargo test --manifest-path src-tauri/Cargo.toml
cargo build --release --manifest-path src-tauri/Cargo.toml
```

CI packages the release binary into a Windows NSIS installer and a Linux AppImage.

---

## 🛠️ Architecture

```
TunerRust/
├── src-tauri/
│   ├── src/
│   │   ├── iced_app.rs        # Native Rust + Iced 0.13 UI (Signal Dark/AMOLED/Light)
│   │   ├── lib.rs             # Module wiring, app entrypoint, and URL opener
│   │   ├── discord.rs         # Persistent Discord Rich Presence IPC client
│   │   ├── listenbrainz.rs    # ListenBrainz token auth, Now Playing & scrobbling helpers
│   │   ├── librefm.rs         # Libre.fm (GNU FM) session auth, Now Playing & scrobbling helpers
│   │   ├── spotify.rs         # Native Spotify popup sign-in (wry/tao), token refresh & GraphQL helpers
│   │   ├── ytmusic.rs         # YouTube Music InnerTube & yt-dlp resolver
│   │   ├── ai.rs              # User-configured AI lyrics translation
│   │   ├── together.rs        # Together Mode LAN WebSocket host/client
│   │   ├── library.rs         # Local audio scanner & metadata (lofty)
│   │   ├── lyrics.rs          # LRCLIB synced lyrics lookup
│   │   ├── podcasts.rs        # Apple Podcasts search & RSS parser
│   │   ├── sponsorblock.rs    # SponsorBlock segment lookup
│   │   ├── marketplace.rs     # Native TuneRust themes & extensions catalog
│   │   ├── storage.rs         # Persistent JSON store & recap aggregation
│   │   └── updates.rs         # GitHub release update checker
│   ├── icons/                 # App icons & branding resources
│   ├── Cargo.toml             # Rust dependencies (Iced + rodio)
│   └── build.rs               # Build-time environment rerun hints
├── assets/                    # App icon used for Linux packaging
├── installer/windows.nsi      # Native Windows NSIS installer script
├── packaging/tunerust.desktop # Linux desktop entry for the AppImage
├── scripts/prepare_ytdlp.py   # Verified yt-dlp download helper
└── .github/workflows/         # Automated Linux AppImage + Windows NSIS builds
```

---

## 📄 License

TuneRust is distributed under the GNU General Public License v3.0 only (`GPL-3.0-only`); see `LICENSE`. The original MIT license notice is retained in `LICENSE-MIT` for MIT-licensed portions and their required notices. Third-party dependencies and bundled tools remain under their respective licenses; consult their notices and license files. GitHub release pages provide the source archive matching each binary release.

## 💖 Acknowledgments

* [rukamori/ArchiveTune](https://github.com/rukamori/ArchiveTune) for the original Android design and inspiration.
* TuneRust's Spotify GraphQL operations and persisted-query hashes are adapted from ArchiveTune's [GPL-3.0-licensed `spotifycore`](https://github.com/rukamori/ArchiveTune/tree/main/spotifycore).
* [mpv](https://mpv.io/) and [yt-dlp](https://github.com/yt-dlp/yt-dlp) for audio playback and media resolution.

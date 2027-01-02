#![allow(dead_code)]

mod ai;
mod discord;
mod iced_app;
mod librefm;
mod library;
mod listenbrainz;
mod lyrics;
mod marketplace;
mod podcasts;
mod sponsorblock;
mod spotify;
mod storage;
mod together;
mod updates;
mod ytmusic;

const APP_ID: &str = "com.nevemneznam.tunerust";
const LEGACY_APP_ID: &str = "com.hari45wavin.tunerust";

pub(crate) fn app_data_root() -> std::path::PathBuf {
    use std::path::PathBuf;
    use std::sync::OnceLock;

    static ROOT: OnceLock<PathBuf> = OnceLock::new();

    ROOT.get_or_init(|| {
        let base = std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("XDG_DATA_HOME")
                    .map(PathBuf::from)
                    .or_else(|| {
                        std::env::var_os("HOME")
                            .map(|home| PathBuf::from(home).join(".local/share"))
                    })
            })
            .unwrap_or_else(std::env::temp_dir);
        let target = base.join(APP_ID);
        migrate_legacy_dir(&base.join(LEGACY_APP_ID), &target);
        #[cfg(target_os = "windows")]
        if let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
            migrate_legacy_dir(&local.join(LEGACY_APP_ID), &local.join(APP_ID));
        }
        target
    })
    .clone()
}

fn migrate_legacy_dir(old: &std::path::Path, new: &std::path::Path) {
    if old == new || !old.is_dir() {
        return;
    }
    if !new.exists() && std::fs::rename(old, new).is_ok() {
        return;
    }
    if copy_missing_files(old, new).is_ok() {
        let _ = std::fs::remove_dir_all(old);
    }
}

fn copy_missing_files(old: &std::path::Path, new: &std::path::Path) -> std::io::Result<()> {
    std::fs::create_dir_all(new)?;
    for entry in std::fs::read_dir(old)? {
        let entry = entry?;
        let target = new.join(entry.file_name());
        let file_type = entry.file_type()?;
        if file_type.is_dir() {
            copy_missing_files(&entry.path(), &target)?;
        } else if !target.exists() {
            std::fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

pub fn run() {
    iced_app::run();
}

pub(crate) fn open_url(url: &str) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        std::process::Command::new("cmd")
            .args(["/C", "start", "", url])
            .creation_flags(0x0800_0000)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    #[cfg(target_os = "linux")]
    {
        std::process::Command::new("xdg-open")
            .arg(url)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(url)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

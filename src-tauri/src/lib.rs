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

pub fn run() {
    iced_app::run();
}

pub(crate) fn open_url(url: &str) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("cmd")
            .args(["/C", "start", "", url])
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

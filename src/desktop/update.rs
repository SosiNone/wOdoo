//! Installed copies of wOdoo update themselves from GitHub Releases through
//! Velopack. The setup installs a package; this module finds and downloads a
//! newer one, and Velopack swaps it in on the next start or on request.
//!
//! Velopack's own GitHub source uses a TLS stack with bundled root
//! certificates. The source here uses wOdoo's HTTP client instead, which
//! trusts the Windows certificate store, so checks also work on company
//! networks that inspect TLS.

use std::{
    fs::File,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::mpsc::Sender,
    time::Duration,
};
use velopack::{
    Error, UpdateCheck, UpdateInfo, UpdateManager, VelopackAsset, VelopackAssetFeed,
    bundle::Manifest,
    sources::{FileSource, UpdateSource},
};

/// GitHub redirects these URLs to the newest published release, so drafts and
/// prereleases never reach users.
const LATEST_RELEASE: &str = "https://github.com/SosiNone/wOdoo/releases/latest/download";
/// Where a copy that isn't installed finds new versions.
pub const LATEST_RELEASE_PAGE: &str = "https://github.com/SosiNone/wOdoo/releases/latest";
/// Points updates at a local `vpk pack` output folder, for testing an update
/// before it is published.
const FEED_OVERRIDE: &str = "WODOO_UPDATE_FEED";
pub const CHECK_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);

#[derive(Clone)]
pub enum UpdateState {
    /// The portable exe or a build from source: not installed, so it does not
    /// update itself.
    NotInstalled,
    Idle,
    Checking,
    UpToDate,
    Downloading(String),
    /// Downloaded and applied on the next start, or now on request.
    Ready(Box<VelopackAsset>),
    Failed(&'static str),
}

impl UpdateState {
    pub fn text(&self) -> String {
        match self {
            Self::NotInstalled => "This copy isn't installed, so it doesn't update itself.".into(),
            Self::Idle => "Updates are checked automatically.".into(),
            Self::Checking => "Checking for updates…".into(),
            Self::UpToDate => "Up to date.".into(),
            Self::Downloading(version) => format!("Downloading {version}…"),
            Self::Ready(asset) => format!(
                "{} is ready. It installs the next time wOdoo starts.",
                asset.Version
            ),
            Self::Failed(message) => (*message).into(),
        }
    }

    /// A version waiting for a restart, for the status bar.
    pub fn ready_version(&self) -> Option<&str> {
        match self {
            Self::Ready(asset) => Some(&asset.Version),
            _ => None,
        }
    }

    pub fn can_check(&self) -> bool {
        matches!(self, Self::Idle | Self::UpToDate | Self::Failed(_))
    }
}

/// The update manager, or the state to show when there is none.
pub fn manager() -> Result<UpdateManager, UpdateState> {
    let source: Box<dyn UpdateSource> = match std::env::var_os(FEED_OVERRIDE) {
        Some(folder) if !folder.is_empty() => Box::new(FileSource::new(PathBuf::from(folder))),
        _ => Box::new(ReleaseFeed::new()),
    };
    UpdateManager::new_boxed(source, None, None).map_err(|error| match error {
        Error::NotInstalled(_) => UpdateState::NotInstalled,
        _ => UpdateState::Failed("The installation could not be read. Reinstall wOdoo."),
    })
}

/// A download that finished earlier but has not been applied yet.
pub fn pending(manager: &UpdateManager) -> UpdateState {
    manager
        .get_update_pending_restart()
        .map_or(UpdateState::Idle, |asset| {
            UpdateState::Ready(Box::new(asset))
        })
}

/// Blocking: asks the feed whether a newer version exists.
pub fn check(manager: &UpdateManager) -> Result<Option<UpdateInfo>, &'static str> {
    match manager.check_for_updates() {
        Ok(UpdateCheck::UpdateAvailable(update)) => Ok(Some(*update)),
        Ok(UpdateCheck::NoUpdateAvailable | UpdateCheck::RemoteIsEmpty) => Ok(None),
        Err(_) => Err("Could not check for updates. wOdoo tries again later."),
    }
}

/// Blocking: downloads and verifies the update's package.
pub fn download(
    manager: &UpdateManager,
    update: &UpdateInfo,
) -> Result<VelopackAsset, &'static str> {
    manager
        .download_updates(update, None)
        .map(|()| update.TargetFullRelease.clone())
        .map_err(|_| "Could not download the update. wOdoo tries again later.")
}

/// Quits wOdoo, installs the update and starts the new version.
pub fn restart(manager: &UpdateManager, update: &VelopackAsset) -> Result<(), &'static str> {
    manager
        .apply_updates_and_restart(update)
        .map_err(|_| "Could not start the update. It installs the next time wOdoo starts.")
}

/// License texts built into the executable, so the portable exe carries them
/// too. Release builds embed the notices that `task licenses` writes; see
/// build.rs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bundled {
    License,
    Notices,
}

impl Bundled {
    fn file(self) -> (&'static str, &'static str) {
        match self {
            Self::License => ("LICENSE.txt", include_str!("../../LICENSE")),
            Self::Notices => (
                "THIRD-PARTY-NOTICES.html",
                include_str!(concat!(env!("OUT_DIR"), "/THIRD-PARTY-NOTICES.html")),
            ),
        }
    }
}

/// Writes an embedded file to the temp folder, where its default app can
/// open it.
pub fn bundled_file(file: Bundled) -> std::io::Result<PathBuf> {
    let (name, contents) = file.file();
    let folder = std::env::temp_dir().join("wOdoo");
    std::fs::create_dir_all(&folder)?;
    let path = folder.join(name);
    std::fs::write(&path, contents)?;
    Ok(path)
}

struct ReleaseFeed {
    client: reqwest::blocking::Client,
}

impl ReleaseFeed {
    fn new() -> Self {
        let client = reqwest::blocking::Client::builder()
            .user_agent(concat!("wOdoo/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(15))
            .timeout(Duration::from_secs(10 * 60))
            .build()
            .unwrap_or_default();
        Self { client }
    }

    fn get(&self, file: &str) -> Result<reqwest::blocking::Response, Error> {
        self.client
            .get(format!("{LATEST_RELEASE}/{file}"))
            .send()
            .map_err(network)
    }
}

impl UpdateSource for ReleaseFeed {
    fn get_release_feed(
        &self,
        channel: &str,
        _app: &Manifest,
        _staged_user_id: &str,
    ) -> Result<VelopackAssetFeed, Error> {
        let response = self.get(&format!("releases.{channel}.json"))?;
        if response.status() == reqwest::StatusCode::NOT_FOUND {
            // Nothing published yet.
            return Ok(VelopackAssetFeed::default());
        }
        let json = response
            .error_for_status()
            .and_then(|response| response.text())
            .map_err(network)?;
        Ok(serde_json::from_str(&json)?)
    }

    fn download_release_entry(
        &self,
        asset: &VelopackAsset,
        local_file: &Path,
        progress: Option<Sender<i16>>,
    ) -> Result<(), Error> {
        let mut response = self
            .get(&asset.FileName)?
            .error_for_status()
            .map_err(network)?;
        let total = response.content_length().filter(|&total| total > 0);
        let mut file = File::create(local_file)?;
        let mut buffer = vec![0; 64 * 1024];
        let (mut received, mut reported) = (0u64, -1i16);
        loop {
            let read = response.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            file.write_all(&buffer[..read])?;
            received += read as u64;
            if let (Some(total), Some(progress)) = (total, &progress) {
                let percent = (received.min(total) * 100 / total) as i16;
                if percent != reported {
                    reported = percent;
                    let _ = progress.send(percent);
                }
            }
        }
        // Velopack checks the size and SHA-256 from the feed after this returns.
        file.flush()?;
        Ok(())
    }
}

fn network(error: reqwest::Error) -> Error {
    Error::Other(format!("Update download failed: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asset(version: &str) -> Box<VelopackAsset> {
        Box::new(VelopackAsset {
            Version: version.into(),
            ..VelopackAsset::default()
        })
    }

    #[test]
    fn the_license_texts_open_from_the_exe() {
        let license = bundled_file(Bundled::License).expect("writes the license");
        assert!(
            std::fs::read_to_string(&license)
                .expect("reads it back")
                .contains("MIT License")
        );
        assert!(Bundled::Notices.file().1.contains("Third-party notices"));
    }

    #[test]
    fn states_describe_what_the_user_can_expect() {
        assert_eq!(
            UpdateState::Ready(asset("0.7.0")).text(),
            "0.7.0 is ready. It installs the next time wOdoo starts."
        );
        assert_eq!(
            UpdateState::Downloading("0.7.0".into()).text(),
            "Downloading 0.7.0…"
        );
        assert!(
            UpdateState::NotInstalled
                .text()
                .contains("doesn't update itself")
        );
    }

    #[test]
    fn only_a_ready_update_shows_in_the_status_bar() {
        assert_eq!(
            UpdateState::Ready(asset("0.7.0")).ready_version(),
            Some("0.7.0")
        );
        assert_eq!(
            UpdateState::Downloading("0.7.0".into()).ready_version(),
            None
        );
        assert_eq!(UpdateState::UpToDate.ready_version(), None);
    }

    #[test]
    fn checks_start_only_when_nothing_is_in_progress() {
        assert!(UpdateState::Idle.can_check());
        assert!(UpdateState::UpToDate.can_check());
        assert!(UpdateState::Failed("offline").can_check());
        assert!(!UpdateState::NotInstalled.can_check());
        assert!(!UpdateState::Checking.can_check());
        assert!(!UpdateState::Downloading("0.7.0".into()).can_check());
        assert!(!UpdateState::Ready(asset("0.7.0")).can_check());
    }

    #[test]
    fn a_feed_parses_with_velopack_field_names() {
        let feed: VelopackAssetFeed = serde_json::from_str(
            r#"{"Assets":[{"PackageId":"wOdooApp","Version":"0.7.0","Type":"Full",
                "FileName":"wOdooApp-0.7.0-full.nupkg","SHA1":"a","SHA256":"b","Size":3}]}"#,
        )
        .unwrap();
        assert_eq!(feed.Assets[0].FileName, "wOdooApp-0.7.0-full.nupkg");
    }
}

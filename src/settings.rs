use crate::api::{Failure, Result, server_url};
use reqwest::Url;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

#[derive(Clone)]
pub struct ConnectionTarget {
    pub(crate) url: Url,
    pub(crate) staging: bool,
}

impl ConnectionTarget {
    pub fn work(input: &str) -> Result<Self> {
        Ok(Self {
            url: server_url(input)?,
            staging: false,
        })
    }

    #[cfg(feature = "staging-punches")]
    pub fn staging(input: &str) -> Result<Self> {
        Ok(Self {
            url: server_url(input)?,
            staging: true,
        })
    }

    pub fn url(&self) -> &str {
        self.url.as_str()
    }
}

pub struct SavedServer;

pub(crate) fn local_data() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .or_else(|| std::env::var_os("APPDATA"))
        .map(|base| PathBuf::from(base).join("wOdoo"))
}

impl SavedServer {
    pub fn load() -> Result<Option<ConnectionTarget>> {
        let dir = local_data().ok_or(Failure::new("Windows application data is unavailable."))?;
        match fs::read_to_string(dir.join("server.txt")) {
            Ok(value) => ConnectionTarget::work(&value).map(Some),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(_) => Err(Failure::new("Could not read the saved Odoo URL.")),
        }
    }

    pub fn save(target: &ConnectionTarget) -> Result<()> {
        if target.staging {
            return Err(Failure::new("Only a work connection can be saved."));
        }
        let dir = local_data().ok_or(Failure::new("Windows application data is unavailable."))?;
        write_atomic(&dir, "server.txt", target.url().as_bytes())
            .map_err(|_| Failure::new("Could not save the Odoo URL on this PC."))
    }
}

pub(crate) fn write_atomic(dir: &Path, name: &str, bytes: &[u8]) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    file.write_all(bytes)?;
    file.persist(dir.join(name))?;
    Ok(())
}

/// The working time today's progress is measured against until the user picks another.
pub const DEFAULT_DAILY_TARGET_MINUTES: u32 = 8 * 60 + 30;
const PREFERENCES_FILE: &str = "preferences.json";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Appearance {
    #[default]
    System,
    Light,
    Dark,
}

/// Choices made in the app's settings, kept beside the saved server URL.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub daily_target_minutes: u32,
    pub pc_activity: bool,
    pub appearance: Appearance,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            daily_target_minutes: DEFAULT_DAILY_TARGET_MINUTES,
            pc_activity: true,
            appearance: Appearance::System,
        }
    }
}

impl Preferences {
    pub fn load() -> Result<Self> {
        let dir = local_data().ok_or(Failure::new("Windows application data is unavailable."))?;
        Self::load_from(&dir)
    }

    pub fn save(&self) -> Result<()> {
        let dir = local_data().ok_or(Failure::new("Windows application data is unavailable."))?;
        self.save_to(&dir)
    }

    fn load_from(dir: &Path) -> Result<Self> {
        let text = match fs::read_to_string(dir.join(PREFERENCES_FILE)) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(_) => return Err(Failure::new("Could not read the saved settings.")),
        };
        serde_json::from_str::<Self>(&text)
            .ok()
            .filter(|preferences| valid_target(preferences.daily_target_minutes))
            .ok_or(Failure::new(
                "The saved settings are invalid. Defaults are in use.",
            ))
    }

    fn save_to(&self, dir: &Path) -> Result<()> {
        let failure = || Failure::new("Could not save the settings on this PC.");
        let bytes = serde_json::to_vec_pretty(self).map_err(|_| failure())?;
        write_atomic(dir, PREFERENCES_FILE, &bytes).map_err(|_| failure())
    }
}

fn valid_target(minutes: u32) -> bool {
    (1..=24 * 60).contains(&minutes)
}

/// Reads a daily target typed as hours and minutes ("8:30") or as whole hours ("8").
pub fn parse_daily_target(input: &str) -> Result<u32> {
    let format = || Failure::new("Enter hours and minutes, such as 8:30.");
    let input = input.trim();
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    let (hours, minutes) = match input.split_once(':') {
        Some((hours, minutes)) if digits(hours) && minutes.len() == 2 && digits(minutes) => {
            (hours, minutes)
        }
        None if digits(input) => (input, "0"),
        _ => return Err(format()),
    };
    let (Ok(hours), Ok(minutes)) = (hours.parse::<u32>(), minutes.parse::<u32>()) else {
        return Err(format());
    };
    let total = hours.saturating_mul(60).saturating_add(minutes);
    if minutes >= 60 {
        return Err(format());
    }
    if !valid_target(total) {
        return Err(Failure::new("Choose a target between 0:01 and 24:00."));
    }
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn daily_target_accepts_hours_and_minutes_or_whole_hours() {
        assert_eq!(parse_daily_target("8:30").unwrap(), 510);
        assert_eq!(parse_daily_target(" 08:05 ").unwrap(), 485);
        assert_eq!(parse_daily_target("7").unwrap(), 420);
        assert_eq!(parse_daily_target("24:00").unwrap(), 1440);
        for bad in [
            "", "8:3", "8:60", "0:00", "24:01", "8.5", "-1", "a:30", ":30", "8:",
        ] {
            assert!(parse_daily_target(bad).is_err(), "{bad:?} was accepted");
        }
    }

    #[test]
    fn preferences_default_when_missing_and_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            Preferences::load_from(dir.path()).unwrap(),
            Preferences::default()
        );
        assert!(Preferences::default().pc_activity);
        fs::write(
            dir.path().join(PREFERENCES_FILE),
            r#"{"daily_target_minutes":450}"#,
        )
        .unwrap();
        let legacy = Preferences::load_from(dir.path()).unwrap();
        assert_eq!(legacy.daily_target_minutes, 450);
        assert!(legacy.pc_activity);
        assert_eq!(legacy.appearance, Appearance::System);

        let disabled = Preferences {
            pc_activity: false,
            appearance: Appearance::Light,
            ..legacy
        };
        disabled.save_to(dir.path()).unwrap();
        assert_eq!(Preferences::load_from(dir.path()).unwrap(), disabled);

        let updated_target = Preferences {
            daily_target_minutes: 480,
            ..disabled
        };
        updated_target.save_to(dir.path()).unwrap();
        assert_eq!(Preferences::load_from(dir.path()).unwrap(), updated_target);

        fs::write(
            dir.path().join(PREFERENCES_FILE),
            r#"{"daily_target_minutes":0}"#,
        )
        .unwrap();
        assert!(Preferences::load_from(dir.path()).is_err());
    }
}

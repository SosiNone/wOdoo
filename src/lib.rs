mod api;
#[cfg(windows)]
mod browser;
#[cfg(all(windows, feature = "desktop"))]
pub mod display;
mod settings;

use chrono::{DateTime, Utc};
use serde::Deserialize;

pub use api::{Failure, Session};
pub use settings::{
    Appearance, ConnectionTarget, DEFAULT_DAILY_TARGET_MINUTES, Preferences, SavedServer,
    parse_daily_target,
};

#[cfg(windows)]
pub use browser::login;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AttendanceState {
    CheckedIn,
    CheckedOut,
}

impl AttendanceState {
    pub fn action_label(self) -> &'static str {
        match self {
            Self::CheckedIn => "Check out",
            Self::CheckedOut => "Check in",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Attendance {
    pub employee_id: u64,
    pub state: AttendanceState,
    pub hours_today: f64,
    pub last_check_in: Option<DateTime<Utc>>,
    pub display_systray: bool,
    pub device_tracking_enabled: bool,
}

impl Attendance {
    pub fn same_shift(&self, other: &Self) -> bool {
        self.employee_id == other.employee_id
            && self.state == other.state
            && self.last_check_in == other.last_check_in
    }
}

#[derive(Clone)]
pub struct Identity {
    pub name: String,
    pub company: String,
}

pub enum Punch {
    Recorded(Attendance),
    ChangedElsewhere(Attendance),
    Disabled(Attendance),
    ConfirmWithoutGps(Attendance),
}

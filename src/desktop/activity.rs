use std::time::{Duration, Instant};
use windows_sys::Win32::{
    System::SystemInformation::GetTickCount,
    UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO},
};

const IDLE_AFTER: Duration = Duration::from_secs(10);
const CLEAR_REMINDER_AFTER: Duration = Duration::from_secs(30);

pub(super) fn read_idle_duration() -> Option<Duration> {
    let mut input = LASTINPUTINFO {
        cbSize: size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    // Read the current tick after sampling the last input so it is at least as recent.
    unsafe {
        (GetLastInputInfo(&mut input) != 0).then(|| idle_duration(GetTickCount(), input.dwTime))
    }
}

fn idle_duration(now: u32, last_input: u32) -> Duration {
    Duration::from_millis(now.wrapping_sub(last_input).into())
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Status {
    Off,
    Unavailable,
    Active,
    Idle(Duration),
}

impl Status {
    pub(super) fn label(&self) -> String {
        match self {
            Self::Off => "PC activity off".into(),
            Self::Unavailable => "PC activity unavailable".into(),
            Self::Active => "PC active".into(),
            Self::Idle(idle) => {
                let seconds = idle.as_secs();
                let elapsed = match seconds {
                    0..60 => format!("{seconds}s"),
                    60..3600 => format!("{}m {}s", seconds / 60, seconds % 60),
                    _ => format!("{}h {}m", seconds / 3600, seconds / 60 % 60),
                };
                format!("PC idle · {elapsed}")
            }
        }
    }
}

#[derive(Default)]
pub(super) struct PcActivity {
    idle: Option<Duration>,
    last_valid_at: Option<Instant>,
}

impl PcActivity {
    pub(super) fn input_in_last_second(&self, enabled: bool) -> Option<bool> {
        enabled
            .then_some(self.idle)
            .flatten()
            .map(|idle| idle < Duration::from_secs(1))
    }

    fn record(&mut self, now: Instant, idle: Option<Duration>) {
        self.idle = idle;
        if idle.is_some() {
            self.last_valid_at = Some(now);
        }
    }

    pub(super) fn status(&self, enabled: bool) -> Status {
        if !enabled {
            return Status::Off;
        }
        match self.idle {
            Some(idle) if idle >= IDLE_AFTER => Status::Idle(idle),
            Some(_) => Status::Active,
            None => Status::Unavailable,
        }
    }

    pub(super) fn reminder_current(&self, now: Instant) -> bool {
        self.last_valid_at
            .is_some_and(|at| now.duration_since(at) < CLEAR_REMINDER_AFTER)
            && self.idle.is_none_or(|idle| idle < CLEAR_REMINDER_AFTER)
    }

    pub(super) fn sample(
        &mut self,
        now: Instant,
        idle: Option<Duration>,
        eligible: bool,
        latched: bool,
    ) -> bool {
        let latched = latched && self.reminder_current(now);
        self.record(now, idle);
        eligible && self.reminder_current(now) && (latched || self.status(true) == Status::Active)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_duration_crosses_tick_wraparound() {
        assert_eq!(
            idle_duration(5_000, u32::MAX - 4_999),
            Duration::from_secs(10)
        );
    }

    #[test]
    fn reports_activity_at_the_idle_boundary_and_recovers_from_failed_reads() {
        let mut activity = PcActivity::default();
        let now = Instant::now();
        assert_eq!(activity.status(true), Status::Unavailable);
        activity.record(now, Some(Duration::from_millis(9_999)));
        assert_eq!(activity.status(true), Status::Active);
        activity.record(now, Some(IDLE_AFTER));
        assert_eq!(activity.status(true), Status::Idle(IDLE_AFTER));
        assert_eq!(activity.status(false), Status::Off);
        activity.record(now, None);
        assert_eq!(activity.status(true), Status::Unavailable);
        activity.record(now, Some(Duration::ZERO));
        assert_eq!(activity.status(true), Status::Active);
    }

    #[test]
    fn reminder_starts_on_eligible_activity_and_clears_after_thirty_idle_seconds() {
        let mut activity = PcActivity::default();
        let now = Instant::now();
        assert!(!activity.sample(now, None, true, false));
        let active = Some(Duration::ZERO);
        assert!(!activity.sample(now, active, false, false));
        assert!(!activity.sample(now, active, false, true));
        assert!(activity.sample(now, active, true, false));
        let idle = Duration::from_millis(29_999);
        let nearly_expired = now + idle;
        assert!(!activity.sample(nearly_expired, Some(idle), true, false));
        assert!(activity.sample(nearly_expired, Some(idle), true, true));
        let expired = now + CLEAR_REMINDER_AFTER;
        assert!(!activity.sample(expired, Some(CLEAR_REMINDER_AFTER), true, true));
    }

    #[test]
    fn failed_samples_expire_the_reminder_thirty_seconds_after_the_last_valid_read() {
        let mut activity = PcActivity::default();
        let now = Instant::now();
        assert!(activity.sample(now, Some(Duration::ZERO), true, false));
        let before_expiry = now + Duration::from_millis(29_999);
        assert!(activity.sample(before_expiry, None, true, true));
        assert!(!activity.sample(before_expiry, None, true, false));
        let at_expiry = now + CLEAR_REMINDER_AFTER;
        assert!(!activity.sample(at_expiry, None, true, true));
        assert!(!activity.sample(at_expiry, Some(IDLE_AFTER), true, true));
    }
}

use crate::{Attendance, AttendanceState};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Feedback {
    Gps,
    Saving,
    Done(AttendanceState),
    Changed,
    Unverified,
}

impl Feedback {
    fn phase(self) -> &'static str {
        match self {
            Self::Gps => "gps",
            Self::Saving => "saving",
            Self::Done(AttendanceState::CheckedIn) => "done-in",
            Self::Done(AttendanceState::CheckedOut) => "done-out",
            Self::Changed => "changed",
            Self::Unverified => "unverified",
        }
    }
}

#[derive(Default)]
pub struct Reading {
    pub demo: bool,
    pub attendance: Option<Attendance>,
    pub fresh: bool,
    /// Whether the latest one-second sample saw input. None means off or unavailable.
    pub pc_in_use: Option<bool>,
    pub feedback: Option<Feedback>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Snapshot {
    demo: bool,
    attendance: Option<(AttendanceState, u32)>,
    fresh: bool,
    alarm: bool,
    phase: &'static str,
    pub prompt: u32,
    pc: &'static str,
}

impl Snapshot {
    pub(super) fn new(
        reading: Reading,
        alarm: bool,
        locked: bool,
        ready: bool,
        prompt: Option<(AttendanceState, u32)>,
    ) -> Self {
        let attendance = reading.attendance.and_then(|value| {
            (0.0..=10_000.0)
                .contains(&value.hours_today)
                .then(|| (value.state, (value.hours_today * 60.0).round() as u32))
        });
        let prompt = prompt.filter(|_| reading.fresh && attendance.is_some());
        let (phase, prompt) = if locked {
            ("locked", 0)
        } else if let Some((state, id)) = prompt {
            (
                match state {
                    AttendanceState::CheckedIn => "ask-out",
                    AttendanceState::CheckedOut => "ask-in",
                },
                id,
            )
        } else if let Some(feedback) = reading.feedback {
            (feedback.phase(), 0)
        } else if ready && reading.fresh && attendance.is_some() {
            ("ready", 0)
        } else {
            ("idle", 0)
        };
        Self {
            demo: reading.demo,
            attendance,
            fresh: reading.fresh,
            alarm: alarm && !locked,
            phase,
            prompt,
            pc: match reading.pc_in_use {
                Some(true) if !locked => "active",
                Some(_) => "idle",
                None => "-",
            },
        }
    }

    pub(super) fn encode(self, session: u64) -> Vec<u8> {
        let (quality, attendance, minutes) = match self.attendance {
            Some((state, minutes)) => (
                if self.fresh { "ok" } else { "stale" },
                match state {
                    AttendanceState::CheckedIn => "in",
                    AttendanceState::CheckedOut => "out",
                },
                minutes.to_string(),
            ),
            None => ("unavailable", "-", "-".into()),
        };
        format!(
            "WTERM_ODOO\t3\t{session:016x}\t{}\t{quality}\t{attendance}\t{minutes}\t{}\t{}\t{}\t{}\n",
            if self.demo { "mock" } else { "live" },
            u8::from(self.alarm),
            self.phase,
            self.prompt,
            self.pc,
        )
        .into_bytes()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Press {
    Arm,
    Confirm(u32),
    Cancel(u32),
}

enum Report {
    Press(Press),
    Firmware(u32),
}

fn parse_report(line: &[u8], session: u64) -> Option<Report> {
    let mut fields = std::str::from_utf8(line).ok()?.split('\t');
    let kind = fields.next()?;
    if !matches!(kind, "WTERM_BTN" | "WTERM_FW") || fields.next()? != "3" {
        return None;
    }
    let token = fields.next()?;
    if token.len() != 16
        || !token.bytes().all(|byte| byte.is_ascii_hexdigit())
        || u64::from_str_radix(token, 16).ok()? != session
    {
        return None;
    }
    let report = if kind == "WTERM_FW" {
        Report::Firmware(number(fields.next()?)?)
    } else {
        Report::Press(match fields.next()? {
            "arm" => Press::Arm,
            "confirm" => Press::Confirm(number(fields.next()?).filter(|id| *id != 0)?),
            "cancel" => Press::Cancel(number(fields.next()?).filter(|id| *id != 0)?),
            _ => return None,
        })
    };
    fields.next().is_none().then_some(report)
}

fn number(field: &str) -> Option<u32> {
    if field.bytes().all(|byte| byte.is_ascii_digit()) {
        field.parse().ok()
    } else {
        None
    }
}

#[derive(Default)]
pub(super) struct ButtonInput {
    line: Vec<u8>,
    discard: bool,
    pub(super) firmware: Option<u32>,
}

impl ButtonInput {
    pub(super) fn discard_through_newline(&mut self) {
        self.line.clear();
        self.discard = true;
    }

    /// None indicates input overflow. Discard the batch and cancel any active prompt.
    pub(super) fn read(&mut self, bytes: &[u8], session: u64) -> Option<Vec<Press>> {
        let mut presses = Vec::new();
        for &byte in bytes {
            if byte == b'\n' {
                if !self.discard {
                    match parse_report(&self.line, session) {
                        Some(Report::Press(press)) => {
                            if presses.len() == 16 {
                                self.discard_through_newline();
                                return None;
                            }
                            presses.push(press);
                        }
                        Some(Report::Firmware(version)) => self.firmware = Some(version),
                        None => {}
                    }
                }
                self.line.clear();
                self.discard = false;
            } else if !self.discard {
                if self.line.len() == 64 || (byte != b'\t' && !(32..=126).contains(&byte)) {
                    self.discard_through_newline();
                } else {
                    self.line.push(byte);
                }
            }
        }
        Some(presses)
    }
}

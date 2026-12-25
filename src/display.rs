//! Host side of the Doodoo USB display protocol v3.
mod protocol;
mod serial;

#[cfg(test)]
mod tests;

use crate::{
    Attendance, AttendanceState,
    settings::{local_data, write_atomic},
};
use protocol::{ButtonInput, Press, Snapshot};
pub use protocol::{Feedback, Reading};
use serde::{Deserialize, Serialize};
use serial::{Event, Worker};
use serialport::{SerialPortInfo, SerialPortType};
use std::{
    collections::hash_map::RandomState,
    fs::File,
    hash::BuildHasher,
    io::{self, Read},
    path::Path,
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
    time::{Duration, Instant},
};

const FILE: &str = "odoo-display.json";
const ESPRESSIF: u16 = 0x303a;
const SCAN_INTERVAL: Duration = Duration::from_secs(1);
const RETRY_INTERVAL: Duration = Duration::from_secs(2);
const HEARTBEAT: Duration = Duration::from_secs(5);
const FIRMWARE_VERSION: u32 = firmware_version(include_str!("../firmware/odoo_display/version.h"));
const FIRMWARE_WAIT: Duration = Duration::from_secs(12);
const ALARM_AFTER: Duration = Duration::from_secs(5);
const PROMPT_TIMEOUT: Duration = Duration::from_secs(10);
const LOCK_CHECK_INTERVAL: Duration = Duration::from_millis(250);

const fn firmware_version(header: &str) -> u32 {
    let header = header.as_bytes();
    let key = b"FIRMWARE_VERSION = ";
    let mut start = 0;
    while start + key.len() <= header.len() {
        let mut matched = 0;
        while matched < key.len() && header[start + matched] == key[matched] {
            matched += 1;
        }
        if matched == key.len() {
            let mut at = start + matched;
            let mut version = 0u32;
            while at < header.len() && header[at].is_ascii_digit() {
                version = version * 10 + (header[at] - b'0') as u32;
                at += 1;
            }
            assert!(
                at > start + matched && at < header.len() && header[at] == b';',
                "FIRMWARE_VERSION in version.h is not a plain number"
            );
            return version;
        }
        start += 1;
    }
    panic!("version.h does not define FIRMWARE_VERSION")
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct UsbId(u16, u16, String, Option<u8>);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Board {
    pub port: String,
    pub product: Option<String>,
    id: Option<UsbId>,
    likely: bool,
}

impl Board {
    fn from_port(port: SerialPortInfo) -> Option<Self> {
        let SerialPortType::UsbPort(usb) = port.port_type else {
            return None;
        };
        Some(Self {
            port: port.port_name,
            product: usb.product.filter(|product| !product.trim().is_empty()),
            id: usb
                .serial_number
                .filter(|serial| !serial.trim().is_empty())
                .map(|serial| UsbId(usb.vid, usb.pid, serial, usb.interface)),
            likely: usb.vid == ESPRESSIF,
        })
    }
}

#[derive(Default, Serialize, Deserialize)]
struct Preferences {
    enabled: bool,
    device: Option<UsbId>,
}

impl Preferences {
    fn load(dir: &Path) -> io::Result<Self> {
        let file = match File::open(dir.join(FILE)) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(error) => return Err(error),
        };
        let mut bytes = Vec::new();
        file.take(4097).read_to_end(&mut bytes)?;
        if bytes.len() > 4096 {
            return Err(io::Error::other("Settings exceed 4 KiB."));
        }
        let preferences: Self = serde_json::from_slice(&bytes)?;
        if (preferences.enabled && preferences.device.is_none())
            || preferences
                .device
                .as_ref()
                .is_some_and(|id| id.2.trim().is_empty())
        {
            return Err(io::Error::other(
                "A saved display needs a USB serial number.",
            ));
        }
        Ok(preferences)
    }

    fn save(&self, dir: &Path) -> io::Result<()> {
        write_atomic(dir, FILE, &serde_json::to_vec_pretty(self)?)
    }
}

#[derive(Clone, Copy)]
pub struct Offer {
    pub attendance: Attendance,
    pub revision: u64,
    pub demo: bool,
}

impl Offer {
    fn matches(self, other: Self) -> bool {
        self.revision == other.revision
            && self.demo == other.demo
            && self.attendance.same_shift(&other.attendance)
    }
}

struct Prompt {
    offer: Offer,
    id: u32,
    expires: Instant,
}

#[derive(Default)]
struct Interaction {
    prompt: Option<Prompt>,
    next_prompt: u32,
    in_use_since: Option<Instant>,
}

impl Interaction {
    fn press(
        &mut self,
        presses: Vec<Press>,
        offer: Option<Offer>,
        sent: u32,
        now: Instant,
    ) -> Option<Offer> {
        let Some(offer) = offer else {
            self.prompt = None;
            return None;
        };
        if self
            .prompt
            .as_ref()
            .is_some_and(|prompt| !prompt.offer.matches(offer) || now >= prompt.expires)
        {
            self.prompt = None;
        }
        for press in presses {
            match press {
                Press::Arm if self.prompt.is_none() => {
                    self.next_prompt = self.next_prompt.wrapping_add(1).max(1);
                    self.prompt = Some(Prompt {
                        offer,
                        id: self.next_prompt,
                        expires: now + PROMPT_TIMEOUT,
                    });
                }
                Press::Confirm(id)
                    if sent == id && self.prompt.as_ref().is_some_and(|prompt| prompt.id == id) =>
                {
                    return self.prompt.take().map(|prompt| prompt.offer);
                }
                Press::Cancel(id) if self.prompt.as_ref().is_some_and(|prompt| prompt.id == id) => {
                    self.prompt = None;
                }
                _ => {}
            }
        }
        None
    }

    fn alarm(&mut self, in_use: bool, now: Instant) -> bool {
        if !in_use {
            self.in_use_since = None;
            return false;
        }
        now.duration_since(*self.in_use_since.get_or_insert(now)) >= ALARM_AFTER
    }
}

#[derive(Default)]
enum Firmware {
    #[default]
    WaitingForFrame,
    WaitingForReport(Instant),
    Silent,
    Version(u32),
}

impl Firmware {
    fn outdated(&self) -> bool {
        matches!(self, Self::Silent)
            || matches!(self, Self::Version(version) if *version < FIRMWARE_VERSION)
    }
}

struct Link {
    port: String,
    worker: Worker,
    session: Option<u64>,
    closing: bool,
    lock_check: Option<(Instant, bool)>,
    buttons: ButtonInput,
    sending: Option<Snapshot>,
    sent: Option<(Snapshot, Instant)>,
    firmware: Firmware,
}

impl Link {
    fn poll_presses(
        &mut self,
        session: u64,
        now: Instant,
        windows_unlocked: impl FnOnce() -> bool,
    ) -> (bool, Option<Vec<Press>>) {
        let input = self.worker.take_input();
        let presses = if input.overflow {
            None
        } else {
            self.buttons.read(&input.bytes, session)
        };
        if let Some(version) = self.buttons.firmware.take() {
            self.firmware = Firmware::Version(version);
        } else if matches!(self.firmware, Firmware::WaitingForReport(at) if now.duration_since(at) >= FIRMWARE_WAIT)
        {
            self.firmware = Firmware::Silent;
        }
        let was_locked = self.lock_check.is_some_and(|(_, locked)| locked);
        if self
            .lock_check
            .is_none_or(|(at, _)| now.duration_since(at) >= LOCK_CHECK_INTERVAL)
            || presses.as_ref().is_some_and(|presses| !presses.is_empty())
        {
            self.lock_check = Some((now, !windows_unlocked()));
        }
        let locked = self.lock_check.is_some_and(|(_, locked)| locked);
        if locked || was_locked {
            self.buttons = ButtonInput::default();
            return (locked, None);
        }
        if presses.is_none() {
            self.buttons.discard_through_newline();
        }
        (locked, presses)
    }

    fn send(&mut self, snapshot: Snapshot, session: u64, now: Instant) {
        if self.sending.is_some()
            || self
                .sent
                .is_some_and(|(sent, at)| sent == snapshot && now.duration_since(at) < HEARTBEAT)
        {
            return;
        }
        let mut bytes = snapshot.encode(session);
        if self.sent.is_none() {
            // End any partial frame the firmware was reading before this connection.
            bytes.insert(0, b'\n');
        }
        if self.worker.send(bytes) {
            self.sending = Some(snapshot);
        }
    }
}

type ScanResult = Result<Vec<Board>, String>;

#[derive(Default)]
pub struct Display {
    prefs: Preferences,
    boards: Vec<Board>,
    scan: Option<Receiver<ScanResult>>,
    scan_started: Option<Instant>,
    scan_error: Option<String>,
    quick_connect: Option<Instant>,
    link: Option<Link>,
    retry_at: Option<Instant>,
    interaction: Interaction,
    port_message: Option<String>,
    settings_message: Option<String>,
    save_blocked: bool,
}

#[derive(Default)]
pub struct Update {
    pub open_settings: bool,
    pub confirmed: Option<(Offer, u64)>,
}

impl Display {
    pub fn load() -> Self {
        let mut display = Self::default();
        match local_data()
            .ok_or_else(|| io::Error::other("Windows application data is unavailable."))
            .and_then(|dir| Preferences::load(&dir))
        {
            Ok(prefs) => display.prefs = prefs,
            Err(error) => {
                display.save_blocked = true;
                display.settings_message = Some(format!(
                    "Could not load display settings: {error} Changes apply for this session."
                ));
            }
        }
        display
    }

    pub fn enabled(&self) -> bool {
        self.prefs.enabled
    }

    pub fn remembered(&self) -> bool {
        self.prefs.device.is_some()
    }

    pub fn needs_poll(&self, watching: bool) -> bool {
        watching
            || self.enabled()
            || self.quick_connect.is_some()
            || self.link.is_some()
            || self.scan.is_some()
    }

    pub fn boards(&self) -> &[Board] {
        &self.boards
    }

    pub fn assigned(&self, board: &Board) -> bool {
        board.id.is_some() && board.id == self.prefs.device
    }

    pub fn board_problem(&self, board: &Board) -> Option<&'static str> {
        if self.scan_error.is_some() {
            return Some("USB scan unavailable");
        }
        let Some(id) = &board.id else {
            return Some("USB serial number missing");
        };
        self.unique_port(id)
            .is_none()
            .then_some("Duplicate USB identity")
    }

    fn unique_port(&self, id: &UsbId) -> Option<&str> {
        let mut matches = self
            .boards
            .iter()
            .filter(|board| board.id.as_ref() == Some(id));
        matches
            .next()
            .filter(|_| matches.next().is_none())
            .map(|board| board.port.as_str())
    }

    pub fn status(&self) -> String {
        if let Some(link) = &self.link {
            if link.closing {
                return format!("Releasing {}…", link.port);
            }
            if link.session.is_some() {
                if link.firmware.outdated() {
                    return format!("Connected · {} · old firmware", link.port);
                }
                return format!("Connected · {}", link.port);
            }
            return format!("Connecting to {}…", link.port);
        }
        if self.quick_connect.is_some() {
            return "Looking for displays…".into();
        }
        let Some(id) = self.prefs.device.as_ref().filter(|_| self.enabled()) else {
            return "Not connected".into();
        };
        if let Some(port) = self.unique_port(id) {
            format!("Retrying {port}…")
        } else if self
            .boards
            .iter()
            .any(|board| board.id.as_ref() == Some(id))
        {
            "Two boards share one USB identity".into()
        } else {
            "Waiting for your board".into()
        }
    }

    pub fn messages(&self) -> impl Iterator<Item = String> + '_ {
        [
            self.port_message.as_deref(),
            self.scan_error.as_deref(),
            self.settings_message.as_deref(),
        ]
        .into_iter()
        .flatten()
        .map(str::to_owned)
        .chain(self.link.as_ref().filter(|link| {
            !link.closing && link.firmware.outdated()
        }).map(|link| format!(
            "Disconnect, then run task odoo-display-flash PORT={} from your wOdoo checkout.",
            link.port
        )))
    }

    pub fn toggle(&mut self, now: Instant) {
        if self.enabled() {
            self.disconnect();
        } else if self.quick_connect.is_none() {
            self.quick_connect = Some(now);
        }
    }

    pub fn connect(&mut self, board: &Board) {
        let Some(id) = &board.id else { return };
        if self.scan_error.is_some() || self.unique_port(id) != Some(board.port.as_str()) {
            return;
        }
        if !self.enabled() || !self.assigned(board) {
            self.release();
            self.prefs.device = Some(id.clone());
            self.prefs.enabled = true;
            self.save();
        }
    }

    pub fn disconnect(&mut self) {
        self.release();
        self.prefs.enabled = false;
        self.save();
    }

    pub fn forget(&mut self) {
        self.release();
        self.prefs = Preferences::default();
        self.save();
    }

    fn save(&mut self) {
        if self.save_blocked {
            return;
        }
        self.settings_message = local_data()
            .ok_or_else(|| io::Error::other("Windows application data is unavailable."))
            .and_then(|dir| self.prefs.save(&dir))
            .err()
            .map(|error| {
                format!("Could not save display settings: {error} Changes apply for this session.")
            });
    }

    fn release(&mut self) {
        self.quick_connect = None;
        self.retry_at = None;
        self.port_message = None;
        self.stop_link();
    }

    fn stop_link(&mut self) {
        self.interaction = Interaction::default();
        if let Some(link) = self.link.as_mut() {
            link.closing = true;
            link.worker.stop();
        }
    }

    pub fn cancel_prompt(&mut self) {
        self.interaction.prompt = None;
    }

    pub fn prompting(&self) -> bool {
        self.interaction.prompt.is_some()
    }

    pub fn session_current(&self, session: u64) -> bool {
        self.link.as_ref().is_some_and(|link| {
            !link.closing
                && link.session == Some(session)
                && link.lock_check.is_some_and(|(_, locked)| !locked)
        })
    }

    pub fn can_confirm(&self, session: u64) -> bool {
        self.session_current(session) && windows_session_unlocked()
    }

    pub fn poll(
        &mut self,
        reading: Reading,
        offer: Option<Offer>,
        watching: bool,
        now: Instant,
    ) -> Update {
        let open_settings = self.poll_scan(watching, now);
        self.poll_link(now, Worker::open);
        let Some(link) = self.link.as_mut().filter(|link| !link.closing) else {
            return Update {
                open_settings,
                confirmed: None,
            };
        };
        let Some(session) = link.session else {
            return Update {
                open_settings,
                confirmed: None,
            };
        };

        let (locked, presses) = link.poll_presses(session, now, windows_session_unlocked);
        if presses.is_none() {
            self.interaction.prompt = None;
        }
        let confirmed = if let Some(presses) = presses {
            let sent_prompt = link.sent.map_or(0, |(snapshot, _)| snapshot.prompt);
            self.interaction.press(
                presses,
                offer.filter(|_| link.sent.is_some()),
                sent_prompt,
                now,
            )
        } else {
            None
        };
        let alarm = self.interaction.alarm(
            reading.fresh
                && !locked
                && reading.pc_in_use == Some(true)
                && reading
                    .attendance
                    .is_some_and(|reading| reading.state == AttendanceState::CheckedOut),
            now,
        );
        let snapshot = Snapshot::new(
            reading,
            alarm,
            locked,
            offer.is_some() && confirmed.is_none(),
            self.interaction
                .prompt
                .as_ref()
                .map(|prompt| (prompt.offer.attendance.state, prompt.id)),
        );
        link.send(snapshot, session, now);
        Update {
            open_settings,
            confirmed: confirmed.map(|offer| (offer, session)),
        }
    }

    fn poll_scan(&mut self, watching: bool, now: Instant) -> bool {
        if let Some(scan) = &self.scan {
            let result = match scan.try_recv() {
                Ok(result) => Some(result),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => {
                    Some(Err("Could not scan for USB displays.".into()))
                }
            };
            if let Some(result) = result {
                self.scan = None;
                match result {
                    Ok(boards) => {
                        self.boards = boards;
                        self.scan_error = None;
                    }
                    Err(error) => self.scan_error = Some(error),
                }
                if self.quick_connect.is_some_and(|requested| {
                    self.scan_started
                        .is_some_and(|started| started >= requested)
                }) {
                    self.quick_connect = None;
                    if let Some(board) = self.quick_board().cloned() {
                        self.connect(&board);
                    } else {
                        return true;
                    }
                }
            }
        }
        let quick = self
            .quick_connect
            .is_some_and(|requested| self.scan_started.is_none_or(|started| started < requested));
        if self.scan.is_none()
            && (quick
                || ((watching || self.enabled())
                    && self
                        .scan_started
                        .is_none_or(|at| now.duration_since(at) >= SCAN_INTERVAL)))
        {
            self.scan_started = Some(now);
            let (send, receive) = mpsc::channel();
            match thread::Builder::new()
                .name("odoo-display-scan".into())
                .spawn(move || {
                    let result = serialport::available_ports()
                        .map(|ports| {
                            let mut boards: Vec<_> =
                                ports.into_iter().filter_map(Board::from_port).collect();
                            boards.sort_by(|left, right| {
                                right
                                    .likely
                                    .cmp(&left.likely)
                                    .then_with(|| left.port.cmp(&right.port))
                            });
                            boards
                        })
                        .map_err(|error| format!("Could not scan for USB displays: {error}"));
                    let _ = send.send(result);
                }) {
                Ok(_) => self.scan = Some(receive),
                Err(error) => {
                    self.scan_error = Some(format!("Could not start the USB scan: {error}"));
                    return self.quick_connect.take().is_some();
                }
            }
        }
        false
    }

    fn quick_board(&self) -> Option<&Board> {
        if self.scan_error.is_some() {
            return None;
        }
        let mut boards = self.boards.iter().filter(|board| {
            if self.remembered() {
                self.assigned(board)
            } else {
                board.likely
            }
        });
        let board = boards.next().filter(|_| boards.next().is_none())?;
        self.board_problem(board).is_none().then_some(board)
    }

    fn poll_link(&mut self, now: Instant, open: impl FnOnce(&str) -> io::Result<Worker>) {
        while let Some(event) = self.link.as_ref().and_then(|link| link.worker.event()) {
            let link = self.link.as_mut().unwrap();
            match event {
                Event::Opened(warning) if !link.closing => {
                    link.session = Some(RandomState::new().hash_one(now));
                    self.port_message = warning;
                }
                Event::Sent => {
                    link.sent = link.sending.take().map(|sent| (sent, now));
                    if link.sent.is_some() && matches!(link.firmware, Firmware::WaitingForFrame) {
                        link.firmware = Firmware::WaitingForReport(now);
                    }
                }
                Event::Closed(result) => {
                    if !link.closing {
                        self.retry_at = Some(now + RETRY_INTERVAL);
                        self.port_message = result.err();
                    }
                    self.link = None;
                    self.interaction = Interaction::default();
                }
                _ => {}
            }
        }
        let matched = self
            .prefs
            .device
            .as_ref()
            .filter(|_| self.enabled())
            .and_then(|id| self.unique_port(id));
        if let Some(link) = &self.link {
            if matched != Some(link.port.as_str()) {
                self.stop_link();
            }
        } else if self.scan_error.is_none()
            && self.retry_at.is_none_or(|at| now >= at)
            && let Some(port) = matched
        {
            match open(port) {
                Ok(worker) => {
                    self.link = Some(Link {
                        port: port.to_owned(),
                        worker,
                        session: None,
                        closing: false,
                        lock_check: None,
                        buttons: ButtonInput::default(),
                        sending: None,
                        sent: None,
                        firmware: Firmware::default(),
                    });
                }
                Err(error) => {
                    self.port_message =
                        Some(format!("Could not start the display connection: {error}"));
                    self.retry_at = Some(now + RETRY_INTERVAL);
                }
            }
        }
    }
}

fn windows_session_unlocked() -> bool {
    use std::ptr::null_mut;
    use windows_sys::Win32::System::RemoteDesktop::{
        WTS_CURRENT_SESSION, WTS_SESSIONSTATE_UNLOCK, WTSActive, WTSFreeMemory, WTSINFOEXW,
        WTSQuerySessionInformationW, WTSSessionInfoEx,
    };

    let mut buffer = null_mut();
    let mut bytes = 0;
    // The WTS buffer is valid until WTSFreeMemory and may be empty on failure.
    unsafe {
        if WTSQuerySessionInformationW(
            null_mut(),
            WTS_CURRENT_SESSION,
            WTSSessionInfoEx,
            &mut buffer,
            &mut bytes,
        ) == 0
        {
            return false;
        }
        let mut unlocked = false;
        if !buffer.is_null() && bytes as usize >= size_of::<WTSINFOEXW>() {
            let info = &*buffer.cast::<WTSINFOEXW>();
            if info.Level == 1 {
                let session = &info.Data.WTSInfoExLevel1;
                unlocked = session.SessionState == WTSActive
                    && session.SessionFlags == WTS_SESSIONSTATE_UNLOCK as i32;
            }
        }
        WTSFreeMemory(buffer.cast());
        unlocked
    }
}

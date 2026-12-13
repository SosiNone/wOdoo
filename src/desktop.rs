mod url_field;

use self::url_field::UrlField;
use chrono::{DateTime, Local, Utc};
use gpui::{
    App, Bounds, Context, Div, Entity, FocusHandle, KeyBinding, QuitMode, Render, Role,
    TitlebarOptions, Window, WindowBounds, WindowOptions, actions, div, prelude::*, px, rgb, size,
};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use wodoo::{
    Attendance, AttendanceState, ConnectionTarget, Failure, Identity, Punch, SavedServer, Session,
};

actions!(
    wodoo_desktop,
    [
        Refresh,
        AttendanceAction,
        Connect,
        Cancel,
        FocusNext,
        FocusPrevious
    ]
);

const REFRESH_INTERVAL: Duration = Duration::from_secs(30);
const STALE_AFTER: Duration = Duration::from_secs(65);

const BACKGROUND: u32 = 0x101b21;
const PANEL: u32 = 0x18272e;
const LINE: u32 = 0x30434b;
const TEXT: u32 = 0xedf4f4;
const MUTED: u32 = 0xa7bac0;
const ACCENT: u32 = 0x83e6bc;
const AMBER: u32 = 0xf4c27e;
const INK: u32 = 0x10251f;

pub fn run() {
    let staging = match staging_argument() {
        Ok(target) => target,
        Err(message) => {
            eprintln!("{message}");
            std::process::exit(2);
        }
    };
    gpui_platform::application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(move |cx: &mut App| {
            let bounds = Bounds::centered(None, size(px(620.), px(590.)), cx);
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    window_min_size: Some(size(px(490.), px(490.))),
                    titlebar: Some(TitlebarOptions {
                        title: Some("wOdoo Attendance".into()),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                move |window, cx| cx.new(|cx| Desktop::new(staging, window, cx)),
            )
            .detach_and_log_err(cx);
            cx.activate(true);
        });
}

fn staging_argument() -> Result<Option<ConnectionTarget>, &'static str> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        return Ok(None);
    }
    #[cfg(feature = "staging-punches")]
    if let [flag, url] = args.as_slice()
        && flag == "--staging"
    {
        return ConnectionTarget::staging(url)
            .map(Some)
            .map_err(|error| error.message);
    }
    Err("Usage: wodoo, or build with staging-punches and run wodoo --staging <HTTPS URL>.")
}

struct Reading<T> {
    value: T,
    as_of: Instant,
    stale: bool,
}

impl<T> Reading<T> {
    fn new(value: T) -> Self {
        Self {
            value,
            as_of: Instant::now(),
            stale: false,
        }
    }

    fn fresh(&self) -> bool {
        !self.stale && self.as_of.elapsed() < STALE_AFTER
    }
}

#[derive(Default)]
struct Live {
    session: Option<Session>,
    identity: Option<Identity>,
    attendance: Option<Reading<Attendance>>,
    balance: Option<Reading<f64>>,
    login: Option<Arc<AtomicBool>>,
    notice: Option<Notice>,
    revision: u64,
    reading_attendance: bool,
    reading_balance: bool,
    balance_again: bool,
    recording: bool,
    last_refresh: Option<Instant>,
}

impl Live {
    fn reset(&mut self) {
        if let Some(cancel) = self.login.take() {
            cancel.store(true, Ordering::Relaxed);
        }
        *self = Self {
            revision: self.revision.wrapping_add(1),
            ..Self::default()
        };
    }

    fn employee_id(&self) -> Option<u64> {
        self.attendance
            .as_ref()
            .map(|reading| reading.value.employee_id)
    }

    fn set_attendance(&mut self, attendance: Attendance) -> bool {
        let changed_employee = self.employee_id() != Some(attendance.employee_id);
        if changed_employee {
            self.balance = None;
        }
        self.attendance = Some(Reading::new(attendance));
        changed_employee
    }

    fn fail_attendance(&mut self, error: Failure) {
        if error.expired {
            self.reset();
        }
        if let Some(reading) = self.attendance.as_mut() {
            reading.stale = true;
        }
        self.notice = Some(Notice::warning(error.message));
    }
}

#[derive(Clone, Copy)]
struct Notice {
    text: &'static str,
    warning: bool,
}

impl Notice {
    fn info(text: &'static str) -> Self {
        Self {
            text,
            warning: false,
        }
    }
    fn warning(text: &'static str) -> Self {
        Self {
            text,
            warning: true,
        }
    }
}

struct Demo {
    worked_before_shift: f64,
    since: Option<DateTime<Utc>>,
}

impl Demo {
    fn record(&mut self, before: AttendanceState, now: DateTime<Utc>) {
        self.worked_before_shift = self.worked(now);
        self.since = (before == AttendanceState::CheckedOut).then_some(now);
    }

    fn worked(&self, now: DateTime<Utc>) -> f64 {
        self.worked_before_shift
            + self.since.map_or(0., |since| {
                (now - since).num_seconds().max(0) as f64 / 3600.
            })
    }

    fn attendance(&self, now: DateTime<Utc>) -> Attendance {
        Attendance {
            employee_id: 1,
            state: self
                .since
                .map_or(AttendanceState::CheckedOut, |_| AttendanceState::CheckedIn),
            hours_today: self.worked(now),
            last_check_in: self.since,
            display_systray: true,
            device_tracking_enabled: false,
        }
    }
}

#[derive(Clone, Copy)]
struct Confirmation {
    attendance: Attendance,
    without_gps: bool,
}

#[derive(Clone, Copy)]
enum Command {
    Mode(bool),
    SignIn,
    Disconnect,
    Refresh,
    RequestPunch,
    Confirm,
    Cancel,
}

struct Desktop {
    demo_mode: bool,
    demo: Demo,
    demo_notice: Option<Notice>,
    live: Live,
    staging: Option<ConnectionTarget>,
    url: Entity<UrlField>,
    confirmation: Option<Confirmation>,
    confirm_focus: FocusHandle,
    switch_focus: FocusHandle,
}

impl Drop for Desktop {
    fn drop(&mut self) {
        if let Some(cancel) = &self.live.login {
            cancel.store(true, Ordering::Relaxed);
        }
    }
}

impl Desktop {
    fn new(staging: Option<ConnectionTarget>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (saved, notice) = if staging.is_some() {
            (None, None)
        } else {
            match SavedServer::load() {
                Ok(saved) => (saved, None),
                Err(error) => (None, Some(Notice::warning(error.message))),
            }
        };
        let demo_mode = staging.is_none() && saved.is_none() && notice.is_none();
        let url_text = saved
            .as_ref()
            .map_or_else(String::new, |target| target.url().to_owned());
        let now = Utc::now();
        let view = Self {
            demo_mode,
            demo: Demo {
                worked_before_shift: 4.4,
                since: Some(now - chrono::Duration::hours(2)),
            },
            demo_notice: None,
            live: Live {
                notice,
                ..Live::default()
            },
            staging,
            url: cx.new(|cx| UrlField::new(url_text, cx)),
            confirmation: None,
            confirm_focus: cx.focus_handle(),
            switch_focus: cx.focus_handle(),
        };
        cx.bind_keys([
            KeyBinding::new("tab", FocusNext, Some("Attendance")),
            KeyBinding::new("shift-tab", FocusPrevious, Some("Attendance")),
            KeyBinding::new("ctrl-r", Refresh, Some("Attendance")),
            KeyBinding::new("ctrl-b", AttendanceAction, Some("Attendance")),
            KeyBinding::new("escape", Cancel, Some("Attendance")),
            KeyBinding::new("enter", Connect, Some("OdooUrl")),
        ]);
        view.switch_focus.focus(window, cx);
        let timer = cx.background_executor().clone();
        cx.spawn_in(window, async move |this, cx| {
            loop {
                timer.timer(Duration::from_secs(1)).await;
                let updated = cx.update(|window, cx| {
                    if let Some(this) = this.upgrade()
                        && window.is_visible()
                    {
                        this.update(cx, |view, cx| view.tick(cx));
                    }
                });
                if updated.is_err() || this.upgrade().is_none() {
                    break;
                }
            }
        })
        .detach();
        view
    }

    fn live_punches_enabled(&self) -> bool {
        self.staging
            .as_ref()
            .is_some_and(ConnectionTarget::allows_punches)
    }

    fn fail_live(&mut self, error: Failure) {
        if error.expired {
            self.confirmation = None;
        }
        self.live.fail_attendance(error);
    }

    fn tick(&mut self, cx: &mut Context<Self>) {
        if self.demo_mode {
            cx.notify();
        } else if self.live.session.is_some() {
            if self
                .live
                .last_refresh
                .is_none_or(|at| at.elapsed() >= REFRESH_INTERVAL)
            {
                self.refresh(cx);
            }
            cx.notify();
        }
    }

    fn sign_in(&mut self, cx: &mut Context<Self>) {
        if self.demo_mode || self.live.login.is_some() || self.live.session.is_some() {
            return;
        }
        let target = if let Some(staging) = &self.staging {
            staging.clone()
        } else {
            match ConnectionTarget::work(&self.url.read(cx).value) {
                Ok(target) => target,
                Err(error) => {
                    self.live.notice = Some(Notice::warning(error.message));
                    return;
                }
            }
        };
        self.live.reset();
        let revision = self.live.revision;
        let cancel = Arc::new(AtomicBool::new(false));
        self.live.login = Some(cancel.clone());
        let save = self.staging.is_none();
        let task = cx.background_executor().spawn(async move {
            let warning = save
                .then(|| SavedServer::save(&target))
                .and_then(Result::err);
            (wodoo::login(&target, &cancel), warning)
        });
        cx.spawn(async move |this, cx| {
            let (result, warning) = task.await;
            let _ = this.update(cx, |view, cx| {
                if view.live.revision != revision {
                    return;
                }
                view.live.login = None;
                match result {
                    Ok((session, identity)) => {
                        view.live.session = Some(session);
                        view.live.identity = Some(identity);
                        view.refresh(cx);
                        if let Some(error) = warning {
                            view.live.notice = Some(Notice::warning(error.message));
                        }
                    }
                    Err(error) => view.fail_live(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.demo_mode
            || self.live.recording
            || self.live.reading_attendance
            || self.confirmation.is_some()
        {
            return;
        }
        let Some(session) = self.live.session.clone() else {
            return;
        };
        self.live.last_refresh = Some(Instant::now());
        self.live.reading_attendance = true;
        self.read_balance(false, cx);
        let revision = self.live.revision;
        let task = cx
            .background_executor()
            .spawn(async move { session.refresh() });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |view, cx| {
                if view.live.revision != revision {
                    return;
                }
                view.live.reading_attendance = false;
                match result {
                    Ok(attendance) => {
                        if view.live.notice.is_some_and(|notice| notice.warning) {
                            view.live.notice = None;
                        }
                        if view.live.set_attendance(attendance) {
                            view.read_balance(true, cx);
                        }
                    }
                    Err(error) => view.fail_live(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn read_balance(&mut self, again: bool, cx: &mut Context<Self>) {
        let (Some(session), Some(employee_id)) =
            (self.live.session.clone(), self.live.employee_id())
        else {
            return;
        };
        if self.live.reading_balance {
            self.live.balance_again |= again;
            return;
        }
        if self.demo_mode {
            return;
        }
        self.live.reading_balance = true;
        let revision = self.live.revision;
        let task = cx
            .background_executor()
            .spawn(async move { session.remaining_balance(employee_id) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |view, cx| {
                if view.live.revision != revision {
                    return;
                }
                view.live.reading_balance = false;
                if view.live.employee_id() == Some(employee_id) {
                    match result {
                        Ok(hours) => {
                            view.live.balance = Some(Reading::new(hours));
                        }
                        Err(error) if error.expired => {
                            view.fail_live(error);
                        }
                        Err(_) => {
                            if let Some(reading) = view.live.balance.as_mut() {
                                reading.stale = true;
                            }
                        }
                    }
                }
                if std::mem::take(&mut view.live.balance_again) {
                    view.read_balance(false, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn punch_candidate(&self) -> Option<Attendance> {
        if self.demo_mode {
            return Some(self.demo.attendance(Utc::now()));
        }
        if !self.live_punches_enabled() || self.live.recording || self.live.reading_attendance {
            return None;
        }
        self.live
            .attendance
            .as_ref()
            .filter(|reading| reading.fresh() && reading.value.display_systray)
            .map(|reading| reading.value)
    }

    fn request_punch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(attendance) = self.punch_candidate()
            && self.confirmation.is_none()
        {
            self.confirmation = Some(Confirmation {
                attendance,
                without_gps: attendance.device_tracking_enabled,
            });
            self.confirm_focus.focus(window, cx);
        }
    }

    fn confirm(&mut self, cx: &mut Context<Self>) {
        let Some(confirmed) = self.confirmation.take() else {
            return;
        };
        if self.demo_mode {
            self.demo.record(confirmed.attendance.state, Utc::now());
            self.demo_notice = Some(Notice::info(if self.demo.since.is_some() {
                "Demo check-in recorded."
            } else {
                "Demo check-out recorded."
            }));
            return;
        }
        if !self.live_punches_enabled() || self.live.recording {
            return;
        }
        let Some(session) = self.live.session.clone() else {
            return;
        };
        self.live.recording = true;
        self.live.notice = None;
        let revision = self.live.revision;
        let task = cx
            .background_executor()
            .spawn(async move { session.punch(confirmed.attendance, confirmed.without_gps) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |view, cx| {
                if view.live.revision != revision {
                    return;
                }
                view.live.recording = false;
                match result {
                    Ok(Punch::Recorded(attendance)) => {
                        view.live.set_attendance(attendance);
                        view.live.notice = Some(Notice::info(
                            if attendance.state == AttendanceState::CheckedIn {
                                "Check-in recorded in Odoo."
                            } else {
                                "Check-out recorded in Odoo."
                            },
                        ));
                        view.live.last_refresh = Some(Instant::now());
                        view.read_balance(true, cx);
                    }
                    Ok(Punch::ChangedElsewhere(attendance)) | Ok(Punch::Disabled(attendance)) => {
                        let warning = if attendance.display_systray {
                            "Attendance changed elsewhere. Review the updated status."
                        } else {
                            "Odoo has disabled attendance from the web client."
                        };
                        if view.live.set_attendance(attendance) {
                            view.read_balance(true, cx);
                        }
                        view.live.notice = Some(Notice::warning(warning));
                    }
                    Ok(Punch::ConfirmWithoutGps(attendance)) => {
                        view.live.set_attendance(attendance);
                        view.confirmation = Some(Confirmation {
                            attendance,
                            without_gps: true,
                        });
                    }
                    Err(error) => view.fail_live(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn command(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        match command {
            Command::Mode(demo) if self.demo_mode != demo && !self.live.recording => {
                self.confirmation = None;
                if self.live.login.is_some() {
                    self.live.reset();
                }
                self.demo_mode = demo;
                if !demo {
                    if self.staging.is_none() && self.live.session.is_none() {
                        let focus = self.url.read(cx).focus.clone();
                        focus.focus(window, cx);
                    }
                    self.refresh(cx);
                }
            }
            Command::SignIn => self.sign_in(cx),
            Command::Disconnect if !self.live.recording => {
                self.confirmation = None;
                self.live.reset();
                let focus = if self.staging.is_some() {
                    self.switch_focus.clone()
                } else {
                    self.url.read(cx).focus.clone()
                };
                focus.focus(window, cx);
            }
            Command::Refresh if self.demo_mode => {
                self.demo_notice = Some(Notice::info("Demo readings refreshed."));
            }
            Command::Refresh => self.refresh(cx),
            Command::RequestPunch => self.request_punch(window, cx),
            Command::Confirm => {
                self.confirm(cx);
                self.switch_focus.focus(window, cx);
            }
            Command::Cancel => {
                if self.confirmation.take().is_some() {
                    self.switch_focus.focus(window, cx);
                } else if !self.demo_mode && self.live.login.is_some() {
                    self.live.reset();
                    self.live.notice = Some(Notice::info("Sign-in cancelled."));
                }
            }
            _ => {}
        }
        cx.notify();
    }

    fn dashboard(&self, cx: &mut Context<Self>) -> Div {
        let now = Utc::now();
        let (reading, stale) = if self.demo_mode {
            (Some(self.demo.attendance(now)), false)
        } else {
            self.live
                .attendance
                .as_ref()
                .map_or((None, false), |reading| {
                    (Some(reading.value), !reading.fresh())
                })
        };
        let (label, color) = match reading.map(|value| value.state) {
            Some(AttendanceState::CheckedIn) => ("Checked in", ACCENT),
            Some(AttendanceState::CheckedOut) => ("Checked out", AMBER),
            None if self.live.reading_attendance => ("Loading attendance…", MUTED),
            None => ("Attendance unavailable", MUTED),
        };
        let since = reading
            .as_ref()
            .filter(|reading| reading.state == AttendanceState::CheckedIn)
            .and_then(|reading| reading.last_check_in)
            .map(|time| {
                format!(
                    "Since {} local time",
                    time.with_timezone(&Local).format("%H:%M")
                )
            });
        let (balance, balance_detail) = if self.demo_mode {
            ("+12:30".into(), "Through yesterday")
        } else if let Some(reading) = self.live.balance.as_ref() {
            (
                duration_text(reading.value, true),
                if reading.fresh() {
                    "Through yesterday"
                } else {
                    "Stale · through yesterday"
                },
            )
        } else {
            (
                "—".into(),
                if self.live.reading_balance {
                    "Loading…"
                } else {
                    "Unavailable"
                },
            )
        };
        let attendance_detail = if stale {
            "Stale · last confirmed status"
        } else {
            "Attendance status"
        };
        let employer = if self.demo_mode {
            "Fictional employee · Demo company".to_owned()
        } else {
            self.live
                .identity
                .as_ref()
                .map_or_else(String::new, |identity| {
                    format!("{} · {}", identity.name, identity.company)
                })
        };
        let status = panel()
            .p_5()
            .flex()
            .items_center()
            .gap_4()
            .child(
                div()
                    .size(px(43.))
                    .rounded_full()
                    .border_1()
                    .border_color(rgb(LINE))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(div().size(px(12.)).rounded_full().bg(rgb(if stale {
                        MUTED
                    } else {
                        color
                    }))),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(label_text(attendance_detail))
                    .child(
                        div()
                            .text_2xl()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(label),
                    )
                    .children(since.map(label_text)),
            );
        let refresh_label = if self.live.reading_attendance && !self.demo_mode {
            "Refreshing…"
        } else {
            "Refresh"
        };
        let action = reading.map_or("Check in", |reading| reading.state.action_label());
        let show_punch = self.demo_mode || self.live_punches_enabled();
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(label_text(employer))
            .child(status)
            .child(
                div()
                    .flex()
                    .gap_3()
                    .child(metric(
                        "Worked today",
                        reading.map_or("—".into(), |reading| {
                            duration_text(reading.hours_today, false)
                        }),
                        if stale {
                            "Stale"
                        } else if reading.is_some() {
                            "Attendance total"
                        } else {
                            "Awaiting status"
                        },
                    ))
                    .child(metric("Extra-hours balance", balance, balance_detail)),
            )
            .child(if let Some(confirmation) = self.confirmation {
                self.confirmation_panel(confirmation, cx)
            } else {
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(button(
                        "refresh",
                        refresh_label,
                        Command::Refresh,
                        false,
                        self.live.recording || (!self.demo_mode && self.live.reading_attendance),
                        cx,
                    ))
                    .when(show_punch, |row| {
                        row.child(button(
                            "punch",
                            if self.live.recording {
                                "Recording…"
                            } else {
                                action
                            },
                            Command::RequestPunch,
                            true,
                            self.punch_candidate().is_none(),
                            cx,
                        ))
                    })
            })
    }

    fn confirmation_panel(&self, confirmation: Confirmation, cx: &mut Context<Self>) -> Div {
        let (label, location) = if confirmation.without_gps {
            (
                "Continue without GPS",
                Some("Odoo may log your IP address and its approximate location."),
            )
        } else {
            ("Confirm", None)
        };
        panel()
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(format!("{}?", confirmation.attendance.state.action_label())),
            )
            .children(location.map(label_text))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        button("confirm", label, Command::Confirm, true, false, cx)
                            .track_focus(&self.confirm_focus),
                    )
                    .child(button(
                        "cancel-punch",
                        "Cancel",
                        Command::Cancel,
                        false,
                        false,
                        cx,
                    )),
            )
    }

    fn sign_in_panel(&self, cx: &mut Context<Self>) -> Div {
        let pending = self.live.login.is_some();
        panel()
            .flex()
            .flex_col()
            .p_5()
            .gap_4()
            .child(
                div()
                    .text_xl()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child("Connect to Odoo"),
            )
            .child(label_text(if pending {
                "Complete sign-in in the dedicated Microsoft Edge window."
            } else {
                "Use your usual work sign-in in Microsoft Edge."
            }))
            .when(!pending && self.staging.is_none(), |panel| {
                panel.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(label_text("Odoo server URL"))
                        .child(self.url.clone()),
                )
            })
            .when_some(self.staging.as_ref(), |panel, target| {
                panel.child(label_text(target.url().to_owned()))
            })
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(button(
                        "sign-in",
                        if pending {
                            "Waiting for Edge…"
                        } else {
                            "Sign in with Edge"
                        },
                        Command::SignIn,
                        true,
                        pending,
                        cx,
                    ))
                    .when(pending, |row| {
                        row.child(button(
                            "cancel-sign-in",
                            "Cancel",
                            Command::Cancel,
                            false,
                            false,
                            cx,
                        ))
                    }),
            )
    }
}

impl Render for Desktop {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (mode_text, mode_color) = if self.demo_mode {
            ("Demo", ACCENT)
        } else if self.live_punches_enabled() {
            ("Staging", AMBER)
        } else {
            ("Work · read-only", MUTED)
        };
        let notice = if self.demo_mode {
            self.demo_notice
        } else {
            self.live.notice
        };
        let dashboard = self.demo_mode || self.live.session.is_some();
        let switch_focus = self.switch_focus.clone();
        let outer = div()
            .id("attendance")
            .key_context("Attendance")
            .size_full()
            .overflow_y_scroll()
            .bg(rgb(BACKGROUND))
            .text_color(rgb(TEXT))
            .on_action(cx.listener(|_, _: &FocusNext, window, cx| window.focus_next(cx)))
            .on_action(cx.listener(|_, _: &FocusPrevious, window, cx| window.focus_prev(cx)))
            .on_action(cx.listener(|view, _: &Refresh, window, cx| {
                view.command(Command::Refresh, window, cx)
            }))
            .on_action(cx.listener(|view, _: &AttendanceAction, window, cx| {
                view.command(Command::RequestPunch, window, cx)
            }))
            .on_action(cx.listener(|view, _: &Connect, window, cx| {
                view.command(Command::SignIn, window, cx)
            }))
            .on_action(cx.listener(|view, _: &Cancel, window, cx| {
                view.command(Command::Cancel, window, cx)
            }));
        outer.child(
            div()
                .mx_auto()
                .max_w(px(650.))
                .p_6()
                .flex()
                .flex_col()
                .gap_5()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(div().text_color(rgb(mode_color)).text_sm().child(mode_text))
                                .child(
                                    div()
                                        .text_3xl()
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .child("Attendance"),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .gap_2()
                                .when(!self.demo_mode && self.live.session.is_some(), |row| {
                                    row.child(button(
                                        "disconnect",
                                        "Disconnect",
                                        Command::Disconnect,
                                        false,
                                        self.live.recording,
                                        cx,
                                    ))
                                })
                                .child(
                                    button(
                                        "mode",
                                        if self.demo_mode {
                                            if self.staging.is_some() {
                                                "Open staging"
                                            } else {
                                                "Connect to work"
                                            }
                                        } else {
                                            "Open demo"
                                        },
                                        Command::Mode(!self.demo_mode),
                                        false,
                                        self.live.recording,
                                        cx,
                                    )
                                    .track_focus(&switch_focus),
                                ),
                        ),
                )
                .child(if dashboard {
                    self.dashboard(cx)
                } else {
                    self.sign_in_panel(cx)
                })
                .when_some(notice, |body, notice| {
                    body.child(
                        div()
                            .id("notice")
                            .text_sm()
                            .role(Role::Status)
                            .text_color(rgb(if notice.warning { AMBER } else { ACCENT }))
                            .child(notice.text),
                    )
                }),
        )
    }
}

fn panel() -> Div {
    div()
        .bg(rgb(PANEL))
        .border_1()
        .border_color(rgb(LINE))
        .rounded_lg()
}

fn label_text(text: impl Into<gpui::SharedString>) -> Div {
    div().text_sm().text_color(rgb(MUTED)).child(text.into())
}

fn metric(label: &'static str, value: String, detail: &'static str) -> Div {
    panel()
        .flex_1()
        .min_w(px(0.))
        .p_4()
        .flex()
        .flex_col()
        .gap_2()
        .child(label_text(label))
        .child(
            div()
                .text_2xl()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .child(value),
        )
        .child(label_text(detail))
}

fn button(
    id: &'static str,
    label: &'static str,
    command: Command,
    primary: bool,
    disabled: bool,
    cx: &mut Context<Desktop>,
) -> gpui::Stateful<Div> {
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(label)
        .tab_stop(!disabled)
        .px_3()
        .py_2()
        .rounded_md()
        .border_1()
        .border_color(rgb(if primary && !disabled { ACCENT } else { LINE }))
        .bg(rgb(if primary && !disabled { ACCENT } else { PANEL }))
        .text_color(rgb(if disabled {
            MUTED
        } else if primary {
            INK
        } else {
            TEXT
        }))
        .text_sm()
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .child(label)
        .when(!disabled, |button| {
            button
                .cursor_pointer()
                .hover(|style| style.bg(rgb(if primary { 0xa3f2d1 } else { 0x263942 })))
                .focus(|style| style.border_color(rgb(if primary { TEXT } else { ACCENT })))
                .on_click(cx.listener(move |view, _, window, cx| view.command(command, window, cx)))
        })
}

fn duration_text(hours: f64, signed: bool) -> String {
    let minutes = (hours.abs() * 60.).round() as u64;
    let sign = if !signed || minutes == 0 {
        ""
    } else if hours.is_sign_negative() {
        "−"
    } else {
        "+"
    };
    format!("{sign}{:02}:{:02}", minutes / 60, minutes % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn demo_accumulates_time_only_during_a_shift() {
        let start: DateTime<Utc> = "2026-06-05T07:00:00Z".parse().unwrap();
        let mut demo = Demo {
            worked_before_shift: 4.,
            since: None,
        };
        demo.record(demo.attendance(start).state, start);
        assert_eq!(demo.attendance(start).last_check_in, Some(start));
        let finish = start + chrono::Duration::hours(2);
        demo.record(demo.attendance(finish).state, finish);
        let paused = demo.attendance(finish + chrono::Duration::hours(1));
        assert_eq!(paused.state, AttendanceState::CheckedOut);
        assert_eq!(paused.hours_today, 6.);
        assert_eq!(paused.last_check_in, None);
    }

    #[test]
    fn balance_display_keeps_the_sign_and_carries_hours_past_one_day() {
        assert_eq!(duration_text(-25.5, true), "−25:30");
        assert_eq!(duration_text(12.5, true), "+12:30");
        assert_eq!(duration_text(0., true), "00:00");
    }
}

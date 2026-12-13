mod activity;
mod text_field;
mod theme;
mod update;

use self::{
    activity::{PcActivity, Status},
    text_field::{FieldSpec, TextField},
    theme::{ICON_FONT, MONO_FONT, Theme, Tone, UI_FONT, icon},
    update::UpdateState,
};
use chrono::{DateTime, Local, TimeDelta, TimeZone, Utc};
use gpui::{
    App, Bounds, Context, Div, Entity, FocusHandle, FontWeight, Hsla, KeyBinding, QuitMode, Render,
    Rgba, Role, ScrollAnchor, ScrollHandle, SharedString, Stateful, Subscription, TitlebarOptions,
    Window, WindowBounds, WindowControlArea, WindowOptions, actions, div, prelude::*, px, relative,
    rgb, size,
};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use wodoo::{
    Attendance, AttendanceState, ConnectionTarget, Failure, Identity, Preferences, Punch,
    SavedServer, Session,
    display::{Board, Display, Feedback, Offer, Reading as DisplayReading},
    parse_daily_target,
};

actions!(
    wodoo_desktop,
    [
        Refresh,
        AttendanceAction,
        Connect,
        Cancel,
        FocusNext,
        FocusPrevious,
        ToggleSettings,
        TogglePcActivity,
        ToggleDisplay,
        SaveTarget
    ]
);

const REFRESH_INTERVAL: Duration = Duration::from_secs(30);
const STALE_AFTER: Duration = Duration::from_secs(65);
const TITLE_BAR_HEIGHT: f32 = 34.;
const DISPLAY_BAR_HEIGHT: f32 = 42.;
const STATUS_BAR_HEIGHT: f32 = 26.;
const PC_ACTIVITY_SAVE_FAILED: &str = "Could not save PC activity on this PC.";
const DISPLAY_POLL_INTERVAL: Duration = Duration::from_millis(50);
const DISPLAY_RESULT_TIME: Duration = Duration::from_secs(5);
const DISCLAIMER: &str = "wOdoo is an independent project, not affiliated with or endorsed by Odoo S.A. Odoo is a trademark of Odoo S.A.";

pub fn run() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let staging = match staging_argument(&args) {
        Ok(target) => target,
        Err(message) => {
            eprintln!("{message}");
            std::process::exit(2);
        }
    };
    gpui_platform::application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(move |cx: &mut App| {
            theme::load_fonts(cx);
            cx.set_global(Theme::for_appearance(cx.window_appearance()));
            let bounds = Bounds::centered(None, size(px(560.), px(580.)), cx);
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    window_min_size: Some(size(px(480.), px(460.))),
                    titlebar: Some(TitlebarOptions {
                        title: Some("wOdoo Attendance".into()),
                        appears_transparent: true,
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

fn staging_argument(args: &[String]) -> Result<Option<ConnectionTarget>, &'static str> {
    // Velopack starts wodoo.exe with `--veloapp-<hook> <version>` to install,
    // update or uninstall. VelopackApp handles those and exits before this runs.
    if args
        .first()
        .is_none_or(|first| first.starts_with("--veloapp-"))
    {
        return Ok(None);
    }
    #[cfg(feature = "staging-punches")]
    if let [flag, url] = args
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
    check_in_reminder: bool,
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
        self.check_in_reminder &= !changed_employee && self.verified_checked_out();
        if changed_employee {
            self.balance = None;
        }
        self.attendance = Some(Reading::new(attendance));
        self.check_in_reminder &= self.verified_checked_out();
        changed_employee
    }

    fn verified_checked_out(&self) -> bool {
        self.attendance.as_ref().is_some_and(|reading| {
            reading.fresh()
                && reading.value.state == AttendanceState::CheckedOut
                && reading.value.display_systray
        })
    }

    fn fail_attendance(&mut self, error: Failure) {
        if error.expired {
            self.reset();
        }
        self.check_in_reminder = false;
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
    board_session: Option<u64>,
}

#[derive(Clone)]
enum Command {
    Mode(bool),
    SignIn,
    Disconnect,
    Refresh,
    RequestPunch,
    Confirm,
    Cancel,
    Settings(bool),
    TogglePcActivity,
    ToggleDisplay,
    ConnectDisplay(Board),
    DisconnectDisplay,
    ForgetDisplay,
    SaveTarget,
    CheckForUpdates,
    RestartToUpdate,
    OpenBundled(&'static str),
}

struct Desktop {
    demo_mode: bool,
    demo: Demo,
    demo_notice: Option<Notice>,
    live: Live,
    staging: Option<ConnectionTarget>,
    url: Entity<TextField>,
    target: Entity<TextField>,
    preferences: Preferences,
    activity: PcActivity,
    display: Display,
    display_result: Option<(Feedback, Instant)>,
    target_error: Option<&'static str>,
    settings_open: bool,
    settings_scroll: ScrollHandle,
    display_settings_anchor: ScrollAnchor,
    reveal_display_settings: bool,
    confirmation: Option<Confirmation>,
    confirm_focus: FocusHandle,
    display_focus: FocusHandle,
    switch_focus: FocusHandle,
    updates: Option<velopack::UpdateManager>,
    update_state: UpdateState,
    last_update_check: Option<Instant>,
    _appearance: Subscription,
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
        let (preferences, preferences_notice) = match Preferences::load() {
            Ok(preferences) => (preferences, None),
            Err(error) => (Preferences::default(), Some(Notice::warning(error.message))),
        };
        let url_text = saved
            .as_ref()
            .map_or_else(String::new, |target| target.url().to_owned());
        let now = Utc::now();
        let appearance = cx.observe_window_appearance(window, |_, window, cx| {
            cx.set_global(Theme::for_appearance(window.appearance()));
            window.refresh();
        });
        let settings_scroll = ScrollHandle::new();
        let (updates, update_state) = match update::manager() {
            Ok(manager) => {
                let state = update::pending(&manager);
                (Some(manager), state)
            }
            Err(state) => (None, state),
        };
        let mut view = Self {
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
            url: cx.new(|cx| {
                TextField::new(
                    url_text,
                    FieldSpec {
                        id: "odoo-url",
                        context: "OdooUrl",
                        label: "Odoo server URL",
                        placeholder: "https://odoo.example.com",
                    },
                    cx,
                )
            }),
            target: cx.new(|cx| {
                TextField::new(
                    String::new(),
                    FieldSpec {
                        id: "daily-target",
                        context: "DailyTarget",
                        label: "Daily target, hours and minutes",
                        placeholder: "8:30",
                    },
                    cx,
                )
            }),
            preferences,
            activity: PcActivity::default(),
            display: Display::load(),
            display_result: None,
            target_error: None,
            settings_open: false,
            display_settings_anchor: ScrollAnchor::for_handle(settings_scroll.clone()),
            settings_scroll,
            reveal_display_settings: false,
            confirmation: None,
            confirm_focus: cx.focus_handle(),
            display_focus: cx.focus_handle(),
            switch_focus: cx.focus_handle(),
            updates,
            update_state,
            last_update_check: None,
            _appearance: appearance,
        };
        view.check_for_updates(cx);
        if preferences_notice.is_some() {
            view.set_notice(preferences_notice);
        }
        view.sample_pc_activity();
        cx.bind_keys([
            KeyBinding::new("tab", FocusNext, Some("Attendance")),
            KeyBinding::new("shift-tab", FocusPrevious, Some("Attendance")),
            KeyBinding::new("ctrl-r", Refresh, Some("Attendance")),
            KeyBinding::new("ctrl-b", AttendanceAction, Some("Attendance")),
            KeyBinding::new("ctrl-,", ToggleSettings, Some("Attendance")),
            KeyBinding::new("alt-a", TogglePcActivity, Some("Attendance")),
            KeyBinding::new("ctrl-d", ToggleDisplay, Some("Attendance")),
            KeyBinding::new("escape", Cancel, Some("Attendance")),
            KeyBinding::new("enter", Connect, Some("OdooUrl")),
            KeyBinding::new("enter", SaveTarget, Some("DailyTarget")),
        ]);
        view.switch_focus.focus(window, cx);
        let timer = cx.background_executor().clone();
        cx.spawn_in(window, async move |this, cx| {
            let mut last_tick = Instant::now();
            loop {
                timer.timer(DISPLAY_POLL_INTERVAL).await;
                let updated = cx.update(|window, cx| {
                    if let Some(this) = this.upgrade() {
                        this.update(cx, |view, cx| {
                            let now = Instant::now();
                            if now.duration_since(last_tick) >= Duration::from_secs(1)
                                && (window.is_visible() || view.display.enabled())
                            {
                                last_tick = now;
                                view.tick(cx);
                            }
                            if view.display.needs_poll(view.settings_open) {
                                view.poll_display(now, window, cx);
                            }
                        });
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

    fn notice(&self) -> Option<Notice> {
        if self.demo_mode {
            self.demo_notice
        } else {
            self.live.notice
        }
    }

    fn set_notice(&mut self, notice: Option<Notice>) {
        if self.demo_mode {
            self.demo_notice = notice;
        } else {
            self.live.notice = notice;
        }
    }

    fn open_settings(&mut self, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.settings_open = open;
        self.target_error = None;
        let focus = if open {
            self.confirmation = None;
            self.settings_scroll.set_offset(Default::default());
            let text = target_field_text(self.preferences.daily_target_minutes);
            self.target.update(cx, |field, _| field.set_value(text));
            self.target.read(cx).focus.clone()
        } else {
            self.switch_focus.clone()
        };
        focus.focus(window, cx);
    }

    fn save_target(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let minutes = match parse_daily_target(&self.target.read(cx).value) {
            Ok(minutes) => minutes,
            Err(error) => {
                self.target_error = Some(error.message);
                return;
            }
        };
        let preferences = Preferences {
            daily_target_minutes: minutes,
            ..self.preferences
        };
        match preferences.save() {
            Ok(()) => {
                self.preferences = preferences;
                self.open_settings(false, window, cx);
                self.set_notice(Some(Notice::info("Daily target saved.")));
            }
            Err(error) => self.target_error = Some(error.message),
        }
    }

    fn toggle_pc_activity(&mut self) {
        let preferences = Preferences {
            pc_activity: !self.preferences.pc_activity,
            ..self.preferences
        };
        if preferences.save().is_err() {
            self.set_notice(Some(Notice::warning(PC_ACTIVITY_SAVE_FAILED)));
            return;
        }
        if self
            .notice()
            .is_some_and(|notice| notice.text == PC_ACTIVITY_SAVE_FAILED)
        {
            self.set_notice(None);
        }
        self.preferences = preferences;
        self.activity = PcActivity::default();
        self.live.check_in_reminder = false;
        self.sample_pc_activity();
    }

    /// Looks for a newer release in the background and downloads it, so it
    /// installs on the next start.
    fn check_for_updates(&mut self, cx: &mut Context<Self>) {
        let Some(manager) = self.updates.clone() else {
            return;
        };
        if !self.update_state.can_check() {
            return;
        }
        self.update_state = UpdateState::Checking;
        self.last_update_check = Some(Instant::now());
        let task = cx.background_executor().spawn(async move {
            let update = update::check(&manager)?;
            Ok::<_, &'static str>(update.map(|update| (manager, update)))
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |view, cx| {
                match result {
                    Ok(Some((manager, update))) => {
                        view.update_state =
                            UpdateState::Downloading(update.TargetFullRelease.Version.clone());
                        view.download_update(manager, update, cx);
                    }
                    Ok(None) => view.update_state = UpdateState::UpToDate,
                    Err(message) => view.update_state = UpdateState::Failed(message),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn download_update(
        &mut self,
        manager: velopack::UpdateManager,
        update: velopack::UpdateInfo,
        cx: &mut Context<Self>,
    ) {
        let task = cx
            .background_executor()
            .spawn(async move { update::download(&manager, &update) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |view, cx| {
                view.update_state = match result {
                    Ok(asset) => UpdateState::Ready(Box::new(asset)),
                    Err(message) => UpdateState::Failed(message),
                };
                cx.notify();
            });
        })
        .detach();
    }

    /// Restarting mid-punch could lose Odoo's answer, so it waits until no
    /// check-in or check-out is open or in flight.
    fn can_restart_to_update(&self) -> bool {
        self.confirmation.is_none() && !self.live.recording && !self.display.prompting()
    }

    fn restart_to_update(&mut self) {
        let (Some(manager), UpdateState::Ready(asset)) = (&self.updates, &self.update_state) else {
            return;
        };
        if !self.can_restart_to_update() {
            return;
        }
        // On success this exits wOdoo, and Velopack starts the new version.
        if let Err(message) = update::restart(manager, asset) {
            self.set_notice(Some(Notice::warning(message)));
        }
    }

    fn open_bundled(&mut self, name: &'static str, cx: &mut Context<Self>) {
        match update::bundled_file(name) {
            Some(path) => cx.open_with_system(&path),
            None => self.set_notice(Some(Notice::warning(
                "That file is missing. Reinstall wOdoo to restore it.",
            ))),
        }
    }

    fn reminder_eligible(&self) -> bool {
        self.preferences.pc_activity
            && !self.demo_mode
            && self.live.session.is_some()
            && self.confirmation.is_none()
            && !self.live.recording
            && self.live.verified_checked_out()
    }

    fn sample_pc_activity(&mut self) {
        if self.preferences.pc_activity {
            let eligible = self.reminder_eligible();
            self.live.check_in_reminder = self.activity.sample(
                Instant::now(),
                activity::read_idle_duration(),
                eligible,
                self.live.check_in_reminder,
            );
        }
    }

    fn show_check_in_reminder(&self) -> bool {
        self.live.check_in_reminder
            && self.reminder_eligible()
            && self.activity.reminder_current(Instant::now())
    }

    fn fail_live(&mut self, error: Failure) {
        if error.expired {
            self.confirmation = None;
        }
        self.live.fail_attendance(error);
    }

    fn tick(&mut self, cx: &mut Context<Self>) {
        self.sample_pc_activity();
        let connected = !self.demo_mode && self.live.session.is_some();
        if connected
            && !self.display.prompting()
            && self
                .live
                .last_refresh
                .is_none_or(|at| at.elapsed() >= REFRESH_INTERVAL)
        {
            self.refresh(cx);
        }
        if self
            .last_update_check
            .is_some_and(|at| at.elapsed() >= update::CHECK_INTERVAL)
        {
            self.check_for_updates(cx);
        }
        if self.preferences.pc_activity || self.demo_mode || connected {
            cx.notify();
        }
    }

    fn poll_display(&mut self, now: Instant, window: &mut Window, cx: &mut Context<Self>) {
        let (attendance, fresh) = if self.demo_mode {
            (Some(self.demo.attendance(Utc::now())), true)
        } else {
            self.live
                .attendance
                .as_ref()
                .map_or((None, false), |reading| {
                    (
                        Some(reading.value),
                        reading.fresh() && !self.live.reading_attendance && !self.live.recording,
                    )
                })
        };
        let feedback = if self.live.recording {
            Some(Feedback::Saving)
        } else if self
            .confirmation
            .is_some_and(|confirmation| confirmation.without_gps)
        {
            Some(Feedback::Gps)
        } else if self.confirmation.is_some() {
            None
        } else {
            self.display_result
                .filter(|(_, at)| now.duration_since(*at) < DISPLAY_RESULT_TIME)
                .map(|(feedback, _)| feedback)
        };
        let offer = if self.confirmation.is_none() {
            self.punch_candidate().map(|attendance| Offer {
                attendance,
                revision: self.live.revision,
                demo: self.demo_mode,
            })
        } else {
            None
        };
        let previous_status = self.display.status();
        let previous_details = self.settings_open.then(|| display_details(&self.display));
        let update = self.display.poll(
            DisplayReading {
                demo: self.demo_mode,
                attendance,
                fresh,
                pc_in_use: self
                    .activity
                    .input_in_last_second(self.preferences.pc_activity),
                feedback,
            },
            offer,
            self.settings_open,
            now,
        );
        if self.confirmation.is_some_and(|confirmation| {
            confirmation
                .board_session
                .is_some_and(|session| !self.display.session_current(session))
        }) {
            self.confirmation = None;
            self.switch_focus.focus(window, cx);
            cx.notify();
        }
        if update.open_settings {
            if !self.settings_open {
                self.open_settings(true, window, cx);
            }
            self.reveal_display_settings = true;
            self.display_focus.focus(window, cx);
            cx.notify();
        }
        if let Some((offer, session)) = update.confirmed {
            self.record(
                Confirmation {
                    attendance: offer.attendance,
                    without_gps: false,
                    board_session: Some(session),
                },
                window,
                cx,
            );
            cx.notify();
        }
        if previous_status != self.display.status()
            || previous_details.is_some_and(|details| details != display_details(&self.display))
        {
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
        self.display.cancel_prompt();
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
        if self.live.session.is_none() || self.live.recording || self.live.reading_attendance {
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
            && !self.settings_open
        {
            self.live.check_in_reminder = false;
            self.display.cancel_prompt();
            self.confirmation = Some(Confirmation {
                attendance,
                without_gps: attendance.device_tracking_enabled,
                board_session: None,
            });
            self.confirm_focus.focus(window, cx);
        }
    }

    fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(confirmed) = self.confirmation.take() else {
            return;
        };
        self.record(confirmed, window, cx);
    }

    fn record(&mut self, confirmed: Confirmation, window: &mut Window, cx: &mut Context<Self>) {
        if confirmed
            .board_session
            .is_some_and(|session| !self.display.can_confirm(session))
        {
            return;
        }
        if self
            .punch_candidate()
            .is_none_or(|current| !current.same_shift(&confirmed.attendance))
        {
            self.set_notice(Some(Notice::warning(
                "Refresh to verify attendance before trying again.",
            )));
            return;
        }
        self.live.check_in_reminder = false;
        self.display_result = None;
        if self.demo_mode {
            self.demo.record(confirmed.attendance.state, Utc::now());
            self.display_result = Some((
                Feedback::Done(self.demo.attendance(Utc::now()).state),
                Instant::now(),
            ));
            self.demo_notice = Some(Notice::info(if self.demo.since.is_some() {
                "Demo check-in recorded."
            } else {
                "Demo check-out recorded."
            }));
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
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = cx.update(|window, cx| {
                let Some(this) = this.upgrade() else { return };
                this.update(cx, |view, cx| {
                    if view.live.revision != revision {
                        return;
                    }
                    view.live.recording = false;
                    match result {
                        Ok(Punch::Recorded(attendance)) => {
                            view.live.set_attendance(attendance);
                            view.display_result =
                                Some((Feedback::Done(attendance.state), Instant::now()));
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
                        Ok(Punch::ChangedElsewhere(attendance))
                        | Ok(Punch::Disabled(attendance)) => {
                            let warning = if attendance.display_systray {
                                view.display_result = Some((Feedback::Changed, Instant::now()));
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
                            if confirmed
                                .board_session
                                .is_none_or(|session| view.display.can_confirm(session))
                            {
                                view.settings_open = false;
                                view.confirmation = Some(Confirmation {
                                    attendance,
                                    without_gps: true,
                                    board_session: confirmed.board_session,
                                });
                                view.confirm_focus.focus(window, cx);
                            }
                        }
                        Err(error) => {
                            view.display_result = Some((Feedback::Unverified, Instant::now()));
                            view.fail_live(error);
                        }
                    }
                    cx.notify();
                });
            });
        })
        .detach();
    }

    fn command(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        match command {
            Command::Mode(demo) if self.demo_mode != demo && !self.live.recording => {
                self.display.cancel_prompt();
                self.display_result = None;
                self.confirmation = None;
                self.settings_open = false;
                self.live.check_in_reminder = false;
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
                self.display.cancel_prompt();
                self.display_result = None;
                self.confirmation = None;
                self.settings_open = false;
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
                self.confirm(window, cx);
                self.switch_focus.focus(window, cx);
            }
            Command::Cancel => {
                if self.confirmation.take().is_some() {
                    self.switch_focus.focus(window, cx);
                } else if self.settings_open {
                    self.open_settings(false, window, cx);
                } else if !self.demo_mode && self.live.login.is_some() {
                    self.live.reset();
                    self.live.notice = Some(Notice::info("Sign-in cancelled."));
                }
            }
            Command::Settings(open) => self.open_settings(open, window, cx),
            Command::TogglePcActivity => self.toggle_pc_activity(),
            Command::ToggleDisplay => {
                self.display.toggle(Instant::now());
                if !self.display.enabled() {
                    self.clear_board_confirmation(window, cx);
                }
            }
            Command::ConnectDisplay(board) => {
                self.display.connect(&board);
                self.clear_board_confirmation(window, cx);
            }
            Command::DisconnectDisplay => {
                self.display.disconnect();
                self.clear_board_confirmation(window, cx);
            }
            Command::ForgetDisplay => {
                self.display.forget();
                self.clear_board_confirmation(window, cx);
            }
            Command::SaveTarget => self.save_target(window, cx),
            Command::CheckForUpdates => self.check_for_updates(cx),
            Command::RestartToUpdate => self.restart_to_update(),
            Command::OpenBundled(name) => self.open_bundled(name, cx),
            _ => {}
        }
        cx.notify();
    }

    fn clear_board_confirmation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .confirmation
            .is_some_and(|confirmation| confirmation.board_session.is_some())
        {
            self.confirmation = None;
            self.switch_focus.focus(window, cx);
        }
    }

    fn mode(&self, theme: &Theme) -> (&'static str, Tone) {
        if self.demo_mode {
            ("Demo", theme.info)
        } else if self.staging.is_some() {
            ("Staging", theme.warning)
        } else {
            (
                "Work",
                Tone {
                    fg: theme.text_muted,
                    bg: theme.element,
                    border: theme.border,
                },
            )
        }
    }

    fn title_bar(&self, window: &Window, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let (mode, tone) = self.mode(theme);
        let switch_label = if !self.demo_mode {
            "Open demo"
        } else if self.staging.is_some() {
            "Open staging"
        } else {
            "Connect to work"
        };
        div()
            .flex_none()
            .h(px(TITLE_BAR_HEIGHT))
            .flex()
            .items_center()
            .bg(theme.chrome)
            .border_b_1()
            .border_color(theme.border_variant)
            .child(
                // Only this region drags the window, so the buttons beside it still take clicks.
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .h_full()
                    .pl_3()
                    .flex()
                    .items_center()
                    .gap_2()
                    .window_control_area(WindowControlArea::Drag)
                    .child(logo(theme))
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("wOdoo"),
                    )
                    .child(chip(mode, tone)),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap_1()
                    .px_1()
                    .child(
                        Btn::new("mode", switch_label, Command::Mode(!self.demo_mode))
                            .kind(Kind::Ghost)
                            .disabled(self.live.recording)
                            .render(theme, cx)
                            .track_focus(&self.switch_focus),
                    )
                    .child(
                        Btn::new(
                            "settings",
                            "Settings",
                            Command::Settings(!self.settings_open),
                        )
                        .kind(Kind::Ghost)
                        .icon(icon::SETTINGS)
                        .icon_only()
                        .selected(self.settings_open)
                        .render(theme, cx),
                    ),
            )
            .child(caption_buttons(window.is_maximized(), theme))
    }

    fn display_bar(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        div()
            .flex_none()
            .h(px(DISPLAY_BAR_HEIGHT))
            .px_3()
            .flex()
            .items_center()
            .gap_3()
            .bg(theme.chrome)
            .border_t_1()
            .border_color(theme.border_variant)
            .text_size(px(13.))
            .child(
                div()
                    .flex_none()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Odoo display"),
            )
            .child(
                div()
                    .id("main-display-status")
                    .role(Role::Status)
                    .flex_1()
                    .min_w(px(0.))
                    .text_color(theme.text_muted)
                    .truncate()
                    .child(self.display.status()),
            )
            .child(self.display_toggle("main-display-toggle", theme, cx))
    }

    fn display_toggle(
        &self,
        id: &'static str,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let (label, command, name) = if self.display.enabled() {
            (
                "Disconnect",
                Command::DisconnectDisplay,
                "Disconnect Odoo display",
            )
        } else {
            ("Connect", Command::ToggleDisplay, "Connect Odoo display")
        };
        Btn::new(id, label, command)
            .hint("Ctrl+D")
            .render(theme, cx)
            .aria_label(name)
    }

    fn status_bar(&self, theme: &Theme) -> Div {
        let activity = self.activity.status(self.preferences.pc_activity);
        let activity_color = match activity {
            Status::Active => theme.info.fg,
            _ => theme.text_muted,
        };
        let (text, color, dot): (SharedString, Rgba, Option<Rgba>) = match self.notice() {
            Some(notice) if notice.warning => {
                (notice.text.into(), theme.warning.fg, Some(theme.warning.fg))
            }
            Some(notice) => (notice.text.into(), theme.text_muted, Some(theme.info.fg)),
            None => {
                let text = if self.demo_mode {
                    "Demo · fictional data"
                } else if self.live.session.is_some() {
                    if self.staging.is_some() {
                        "Connected to staging"
                    } else {
                        "Connected to work"
                    }
                } else if self.live.login.is_some() {
                    "Waiting for sign-in in Edge…"
                } else {
                    "Not connected"
                };
                (text.into(), theme.text_muted, None)
            }
        };
        let freshness = (!self.demo_mode && self.live.session.is_some())
            .then(|| {
                if self.live.reading_attendance {
                    Some("Refreshing…".to_owned())
                } else {
                    self.live
                        .attendance
                        .as_ref()
                        .map(|reading| updated_text(reading.as_of.elapsed()))
                }
            })
            .flatten();
        div()
            .flex_none()
            .h(px(STATUS_BAR_HEIGHT))
            .px_3()
            .flex()
            .items_center()
            .gap_3()
            .bg(theme.chrome)
            .border_t_1()
            .border_color(theme.border_variant)
            .text_size(px(12.))
            .text_color(theme.text_muted)
            .child(
                div()
                    .id("notice")
                    .role(Role::Status)
                    .flex_1()
                    .min_w(px(0.))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .when_some(dot, |row, color| {
                        row.child(div().flex_none().size(px(6.)).rounded_full().bg(color))
                    })
                    .child(div().truncate().text_color(color).child(text)),
            )
            .children(self.update_state.ready_version().map(|version| {
                div()
                    .id("update-ready")
                    .role(Role::Status)
                    .flex_none()
                    .text_color(theme.info.fg)
                    .child(format!("Update {version} ready"))
            }))
            .child(
                div()
                    .flex_none()
                    .text_color(activity_color)
                    .child(activity.label()),
            )
            .children(freshness.map(|text| {
                div()
                    .flex_none()
                    .text_color(theme.text_placeholder)
                    .child(text)
            }))
    }

    fn dashboard(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let now = Local::now();
        let (reading, stale) = if self.demo_mode {
            (Some(self.demo.attendance(now.to_utc())), false)
        } else {
            self.live
                .attendance
                .as_ref()
                .map_or((None, false), |reading| {
                    let age = TimeDelta::from_std(reading.as_of.elapsed()).unwrap_or_default();
                    let stale = !reading.fresh() || (now - age).date_naive() != now.date_naive();
                    let mut attendance = reading.value;
                    if !stale && attendance.state == AttendanceState::CheckedIn {
                        // Count time since the poll so the estimate holds between refreshes.
                        attendance.hours_today += age.as_seconds_f64() / 3600.;
                    }
                    (Some(attendance), stale)
                })
        };
        let (label, dot) = match reading.map(|value| value.state) {
            Some(AttendanceState::CheckedIn) => ("Checked in", theme.success.fg),
            Some(AttendanceState::CheckedOut) => ("Checked out", theme.text_placeholder),
            None if self.live.reading_attendance => ("Loading attendance…", theme.text_placeholder),
            None => ("Attendance unavailable", theme.text_placeholder),
        };
        let since = reading
            .as_ref()
            .filter(|reading| reading.state == AttendanceState::CheckedIn)
            .and_then(|reading| reading.last_check_in)
            .map(|time| format!("since {}", time.with_timezone(&Local).format("%H:%M")));
        let (balance, balance_detail, balance_current) = if self.demo_mode {
            ("+12:30".into(), "Through yesterday", true)
        } else if let Some(reading) = self.live.balance.as_ref() {
            (
                duration_text(reading.value, true),
                if reading.fresh() {
                    "Through yesterday"
                } else {
                    "Stale · through yesterday"
                },
                reading.fresh(),
            )
        } else {
            (
                "—".into(),
                if self.live.reading_balance {
                    "Loading…"
                } else {
                    "Unavailable"
                },
                false,
            )
        };
        let (name, company) = if self.demo_mode {
            ("Fictional employee".to_owned(), "Demo company".to_owned())
        } else {
            self.live
                .identity
                .as_ref()
                .map_or_else(Default::default, |identity| {
                    (identity.name.clone(), identity.company.clone())
                })
        };

        let target = f64::from(self.preferences.daily_target_minutes) / 60.;
        let (leave, leave_detail) = leave_at(now, reading.filter(|_| !stale), target);
        let leave_unavailable = leave.is_none();
        let worked = reading.map(|reading| reading.hours_today);
        let reached = worked.is_some_and(|hours| hours >= target);
        let fraction = worked.map_or(0., |hours| (hours / target).clamp(0., 1.)) as f32;
        let (progress_note, percent) = match worked {
            None => ("Awaiting status".to_owned(), None),
            Some(hours) if reached => (
                format!(
                    "Target reached · {} over",
                    duration_text(hours - target, false)
                ),
                Some(hours / target),
            ),
            Some(hours) => (
                format!("{} left", duration_text(target - hours, false)),
                Some(hours / target),
            ),
        };
        let fill = if stale {
            theme.text_placeholder
        } else if reached {
            theme.success.fg
        } else {
            theme.accent
        };

        let hero = card(theme)
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_none().size(px(8.)).rounded_full().bg(if stale {
                        theme.text_placeholder
                    } else {
                        dot
                    }))
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(label))
                    .children(since.map(|since| muted(theme, since)))
                    .when(stale, |row| {
                        row.child(div().ml_auto().child(chip("Stale", theme.warning)))
                    })
                    .when(self.show_check_in_reminder(), |row| {
                        row.child(
                            div()
                                .id("check-in-reminder")
                                .role(Role::Status)
                                .ml_auto()
                                .child(chip("Remember to check in", theme.warning)),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_end()
                    .gap_2()
                    .child(
                        div()
                            .text_size(px(40.))
                            .line_height(px(44.))
                            .text_color(if stale { theme.text_muted } else { theme.text })
                            .child(worked.map_or("—".into(), |hours| duration_text(hours, false))),
                    )
                    .child(
                        div()
                            .pb(px(6.))
                            .text_size(px(13.))
                            .text_color(theme.text_muted)
                            .child(format!("of {} today", duration_text(target, false))),
                    )
                    .child(
                        div().ml_auto().flex_none().pb(px(2.)).child(
                            Btn::new("change-target", "Change target", Command::Settings(true))
                                .kind(Kind::Ghost)
                                .render(theme, cx),
                        ),
                    ),
            )
            .child(
                div()
                    .h(px(6.))
                    .w_full()
                    .rounded_full()
                    .bg(theme.track)
                    .child(div().h_full().w(relative(fraction)).rounded_full().bg(fill)),
            )
            .child(
                div()
                    .flex()
                    .justify_between()
                    .text_size(px(12.5))
                    .text_color(theme.text_muted)
                    .child(progress_note)
                    .children(
                        percent.map(|share| div().child(format!("{}%", (share * 100.).floor()))),
                    ),
            );

        let details = card(theme)
            .flex()
            .flex_col()
            .child(detail_row(
                theme,
                "Leave at",
                leave_detail,
                leave.unwrap_or_else(|| "—".into()),
                leave_unavailable,
            ))
            .child(div().h(px(1.)).bg(theme.border_variant))
            .child(detail_row(
                theme,
                "Total overtime",
                balance_detail,
                balance,
                !balance_current,
            ));

        let refreshing = self.live.reading_attendance && !self.demo_mode;
        let action = reading.map_or("Check in", |reading| reading.state.action_label());
        let show_punch = self.demo_mode || self.live.session.is_some();
        let actions = if let Some(confirmation) = self.confirmation {
            self.confirmation_panel(confirmation, theme, cx)
        } else {
            div()
                .flex()
                .gap_2()
                .when(show_punch, |row| {
                    row.child(
                        Btn::new(
                            "punch",
                            if self.live.recording {
                                "Recording…"
                            } else {
                                action
                            },
                            Command::RequestPunch,
                        )
                        .kind(Kind::Primary)
                        .hint("Ctrl+B")
                        .grow()
                        .disabled(self.punch_candidate().is_none())
                        .render(theme, cx),
                    )
                })
                .child(
                    Btn::new(
                        "refresh",
                        if refreshing {
                            "Refreshing…"
                        } else {
                            "Refresh"
                        },
                        Command::Refresh,
                    )
                    .icon(icon::REFRESH)
                    .hint("Ctrl+R")
                    .disabled(self.live.recording || refreshing)
                    .render(theme, cx),
                )
        };

        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_end()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .text_size(px(16.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .truncate()
                            .child(name),
                    )
                    .child(muted(theme, company).truncate()),
            )
            .child(hero)
            .child(details)
            .child(actions)
    }

    fn confirmation_panel(
        &self,
        confirmation: Confirmation,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let (label, location) = if confirmation.without_gps {
            (
                "Continue without GPS",
                Some("Odoo may log your IP address and its approximate location."),
            )
        } else {
            ("Confirm", None)
        };
        div()
            .p_3()
            .rounded(px(6.))
            .border_1()
            .border_color(theme.info.border)
            .bg(theme.info.bg)
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(format!("{}?", confirmation.attendance.state.action_label())),
            )
            .children(location.map(|text| muted(theme, text)))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        Btn::new("confirm", label, Command::Confirm)
                            .kind(Kind::Primary)
                            .render(theme, cx)
                            .track_focus(&self.confirm_focus),
                    )
                    .child(
                        Btn::new("cancel-punch", "Cancel", Command::Cancel)
                            .hint("Esc")
                            .render(theme, cx),
                    ),
            )
    }

    fn sign_in_panel(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let pending = self.live.login.is_some();
        card(theme)
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .text_size(px(16.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Connect to Odoo"),
            )
            .child(muted(
                theme,
                if pending {
                    "Complete sign-in in the dedicated Microsoft Edge window."
                } else {
                    "Use your usual work sign-in in Microsoft Edge."
                },
            ))
            .when(!pending && self.staging.is_none(), |panel| {
                panel.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .child(field_label(theme, "Odoo server URL"))
                        .child(self.url.clone()),
                )
            })
            .when_some(self.staging.as_ref(), |panel, target| {
                panel.child(
                    div()
                        .font_family(MONO_FONT)
                        .text_size(px(12.5))
                        .text_color(theme.text_muted)
                        .child(target.url().to_owned()),
                )
            })
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        Btn::new(
                            "sign-in",
                            if pending {
                                "Waiting for Edge…"
                            } else {
                                "Sign in with Edge"
                            },
                            Command::SignIn,
                        )
                        .kind(Kind::Primary)
                        .disabled(pending)
                        .render(theme, cx),
                    )
                    .when(pending, |row| {
                        row.child(
                            Btn::new("cancel-sign-in", "Cancel", Command::Cancel)
                                .hint("Esc")
                                .render(theme, cx),
                        )
                    }),
            )
    }

    fn settings_panel(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let server = self
            .staging
            .as_ref()
            .map(|target| target.url().to_owned())
            .or_else(|| {
                let value = self.url.read(cx).value.trim().to_owned();
                (!value.is_empty()).then_some(value)
            });
        let connected = !self.demo_mode && self.live.session.is_some();
        let activity_enabled = self.preferences.pc_activity;
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        Btn::new("settings-back", "Back", Command::Settings(false))
                            .kind(Kind::Ghost)
                            .icon(icon::BACK)
                            .icon_only()
                            .render(theme, cx),
                    )
                    .child(
                        div()
                            .text_size(px(16.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Settings"),
                    )
                    .child(
                        div()
                            .ml_auto()
                            .text_size(px(12.))
                            .text_color(theme.text_placeholder)
                            .child("Esc to close"),
                    ),
            )
            .child(section_label(theme, "Attendance"))
            .child(
                card(theme)
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.))
                                    .child("Daily target")
                                    .child(muted(
                                        theme,
                                        "Hours and minutes, such as 8:30. Today's progress is measured against it.",
                                    )),
                            )
                            .child(div().w(px(84.)).flex_none().child(self.target.clone()))
                            .child(
                                Btn::new("save-target", "Save", Command::SaveTarget)
                                    .kind(Kind::Primary)
                                    .render(theme, cx),
                            ),
                    )
                    .when_some(self.target_error, |panel, error| {
                        panel.child(
                            div()
                                .id("target-error")
                                .role(Role::Status)
                                .text_size(px(12.5))
                                .text_color(theme.error.fg)
                                .child(error),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .border_t_1()
                            .border_color(theme.border_variant)
                            .pt_2()
                            .child("PC activity")
                            .child(
                                Btn::new(
                                    "pc-activity-toggle",
                                    if activity_enabled { "Turn off" } else { "Turn on" },
                                    Command::TogglePcActivity,
                                )
                                .hint("Alt+A")
                                .render(theme, cx)
                                .aria_label(if activity_enabled {
                                    "Turn PC activity off"
                                } else {
                                    "Turn PC activity on"
                                }),
                            ),
                    ),
            )
            .child(section_label(theme, "Connection"))
            .child(
                card(theme).child(
                    div()
                        .px_4()
                        .py_3()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .flex()
                                .flex_col()
                                .gap(px(2.))
                                .child("Odoo server")
                                .child(
                                    div()
                                        .font_family(MONO_FONT)
                                        .text_size(px(12.5))
                                        .text_color(theme.text_muted)
                                        .truncate()
                                        .child(server.unwrap_or_else(|| "Not set".to_owned())),
                                ),
                        )
                        .when(connected, |row| {
                            row.child(
                                Btn::new("disconnect", "Disconnect", Command::Disconnect)
                                    .disabled(self.live.recording)
                                    .render(theme, cx),
                            )
                        }),
                ),
            )
            .child(
                section_label(theme, "Odoo display")
                    .id("display-settings-heading")
                    .anchor_scroll(Some(self.display_settings_anchor.clone())),
            )
            .child(self.display_panel(theme, cx))
            .child(section_label(theme, "About"))
            .child(self.about_panel(theme, cx))
            .child(
                div()
                    .px_1()
                    .text_size(px(12.))
                    .text_color(theme.text_placeholder)
                    .child("Colours follow the Windows light or dark app setting."),
            )
    }

    fn about_panel(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let ready = matches!(self.update_state, UpdateState::Ready(_));
        card(theme)
            .p_4()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(concat!("wOdoo ", env!("CARGO_PKG_VERSION")))
                            .child(
                                muted(theme, self.update_state.text())
                                    .id("update-status")
                                    .role(Role::Status),
                            ),
                    )
                    .when(ready, |row| {
                        row.child(
                            Btn::new(
                                "restart-update",
                                "Restart to update",
                                Command::RestartToUpdate,
                            )
                            .kind(Kind::Primary)
                            .disabled(!self.can_restart_to_update())
                            .render(theme, cx),
                        )
                    })
                    .when(self.updates.is_some() && !ready, |row| {
                        row.child(
                            Btn::new("check-updates", "Check now", Command::CheckForUpdates)
                                .disabled(!self.update_state.can_check())
                                .render(theme, cx),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .border_t_1()
                    .border_color(theme.border_variant)
                    .pt_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(160.))
                            .text_size(px(12.5))
                            .text_color(theme.text_muted)
                            .child("MIT License. Open-source components keep their own licenses."),
                    )
                    .child(
                        Btn::new(
                            "open-license",
                            "License",
                            Command::OpenBundled("LICENSE.txt"),
                        )
                        .kind(Kind::Ghost)
                        .render(theme, cx),
                    )
                    .child(
                        Btn::new(
                            "open-notices",
                            "Third-party notices",
                            Command::OpenBundled("THIRD-PARTY-NOTICES.html"),
                        )
                        .kind(Kind::Ghost)
                        .render(theme, cx),
                    ),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(theme.text_placeholder)
                    .child(DISCLAIMER),
            )
    }

    fn display_panel(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let display = &self.display;
        let enabled = display.enabled();
        let saved_present = display.boards().iter().any(|board| display.assigned(board));
        card(theme)
            .p_4()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .id("display-status")
                            .role(Role::Status)
                            .flex_1()
                            .child(display.status()),
                    )
                    .child(
                        self.display_toggle("display-toggle", theme, cx)
                            .track_focus(&self.display_focus),
                    ),
            )
            .children(
                display
                    .messages()
                    .map(|message| muted(theme, message).text_color(theme.warning.fg)),
            )
            .when(
                display.boards().is_empty() && !display.remembered(),
                |card| {
                    card.child(muted(
                        theme,
                        "Plug in the Doodoo display with a USB data cable.",
                    ))
                },
            )
            .children(display.boards().iter().map(|board| {
                let assigned = display.assigned(board);
                let problem = display.board_problem(board);
                let action = if enabled && !assigned {
                    "Switch"
                } else {
                    "Connect"
                };
                let name = board.product.as_deref().unwrap_or("USB serial device");
                div()
                    .id(SharedString::from(format!("display-port-{}", board.port)))
                    .flex()
                    .items_center()
                    .gap_2()
                    .border_t_1()
                    .border_color(theme.border_variant)
                    .pt_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .child(div().truncate().child(format!("{} · {name}", board.port)))
                            .children(problem.map(|message| muted(theme, message)))
                            .when(assigned && problem.is_none(), |row| {
                                row.child(muted(theme, "Remembered"))
                            }),
                    )
                    .when(!(assigned && enabled), |row| {
                        row.child(
                            Btn::new(
                                "select-board",
                                action,
                                Command::ConnectDisplay(board.clone()),
                            )
                            .disabled(problem.is_some())
                            .render(theme, cx),
                        )
                    })
            }))
            .when(display.remembered(), |card| {
                card.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .border_t_1()
                        .border_color(theme.border_variant)
                        .pt_2()
                        .child(muted(
                            theme,
                            if saved_present {
                                "Saved USB display"
                            } else {
                                "Saved board is unplugged"
                            },
                        ))
                        .child(
                            Btn::new("forget-display", "Forget", Command::ForgetDisplay)
                                .render(theme, cx),
                        ),
                )
            })
    }
}

fn display_details(display: &Display) -> (Vec<String>, Vec<Board>) {
    (display.messages().collect(), display.boards().to_vec())
}

impl Render for Desktop {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if std::mem::take(&mut self.reveal_display_settings) && self.settings_open {
            self.display_settings_anchor.scroll_to(window, cx);
            window.on_next_frame(|window, _| window.refresh());
        }
        let theme = *cx.global::<Theme>();
        let body = if self.settings_open {
            self.settings_panel(&theme, cx)
        } else if self.demo_mode || self.live.session.is_some() {
            self.dashboard(&theme, cx)
        } else {
            self.sign_in_panel(&theme, cx)
        };
        div()
            .id("attendance")
            .key_context("Attendance")
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.canvas)
            .text_color(theme.text)
            .font_family(UI_FONT)
            .text_size(px(14.))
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
            .on_action(
                cx.listener(|view, _: &Cancel, window, cx| {
                    view.command(Command::Cancel, window, cx)
                }),
            )
            .on_action(cx.listener(|view, _: &ToggleSettings, window, cx| {
                view.command(Command::Settings(!view.settings_open), window, cx)
            }))
            .on_action(cx.listener(|view, _: &TogglePcActivity, window, cx| {
                view.command(Command::TogglePcActivity, window, cx)
            }))
            .on_action(cx.listener(|view, _: &ToggleDisplay, window, cx| {
                view.command(Command::ToggleDisplay, window, cx)
            }))
            .on_action(cx.listener(|view, _: &SaveTarget, window, cx| {
                view.command(Command::SaveTarget, window, cx)
            }))
            .child(self.title_bar(window, &theme, cx))
            .child(
                div()
                    .id(if self.settings_open {
                        "settings-content"
                    } else {
                        "content"
                    })
                    .flex_1()
                    .min_h(px(0.))
                    .overflow_y_scroll()
                    .when(self.settings_open, |content| {
                        content.track_scroll(&self.settings_scroll)
                    })
                    .child(
                        div()
                            .w_full()
                            .max_w(px(640.))
                            .mx_auto()
                            .px_5()
                            .py_4()
                            .child(body),
                    ),
            )
            .when(!self.settings_open, |window| {
                window.child(self.display_bar(&theme, cx))
            })
            .child(self.status_bar(&theme))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// The one action a view is for, on an accent fill.
    Primary,
    Filled,
    /// No fill until hovered, for toolbars and secondary actions.
    Ghost,
}

/// A button. `label` is also its accessible name when only the icon shows.
struct Btn {
    id: &'static str,
    label: &'static str,
    command: Command,
    kind: Kind,
    icon: Option<&'static str>,
    hint: Option<&'static str>,
    icon_only: bool,
    disabled: bool,
    selected: bool,
    grow: bool,
}

impl Btn {
    fn new(id: &'static str, label: &'static str, command: Command) -> Self {
        Self {
            id,
            label,
            command,
            kind: Kind::Filled,
            icon: None,
            hint: None,
            icon_only: false,
            disabled: false,
            selected: false,
            grow: false,
        }
    }

    fn kind(self, kind: Kind) -> Self {
        Self { kind, ..self }
    }

    fn icon(self, glyph: &'static str) -> Self {
        Self {
            icon: Some(glyph),
            ..self
        }
    }

    /// A keyboard shortcut shown after the label.
    fn hint(self, hint: &'static str) -> Self {
        Self {
            hint: Some(hint),
            ..self
        }
    }

    fn icon_only(self) -> Self {
        Self {
            icon_only: true,
            ..self
        }
    }

    fn disabled(self, disabled: bool) -> Self {
        Self { disabled, ..self }
    }

    fn selected(self, selected: bool) -> Self {
        Self { selected, ..self }
    }

    fn grow(self) -> Self {
        Self { grow: true, ..self }
    }

    fn render(self, theme: &Theme, cx: &mut Context<Desktop>) -> Stateful<Div> {
        let clear = gpui::transparent_black();
        let ghost = self.kind == Kind::Ghost;
        let primary = self.kind == Kind::Primary && !self.disabled;
        let (bg, border, text, hover): (Hsla, Hsla, Hsla, Hsla) = match self.kind {
            _ if self.disabled => (
                if ghost { clear } else { theme.element.into() },
                if ghost {
                    clear
                } else {
                    theme.border_variant.into()
                },
                theme.text_placeholder.into(),
                clear,
            ),
            Kind::Primary => (
                theme.accent.into(),
                theme.accent.into(),
                theme.on_accent.into(),
                theme.accent_hover.into(),
            ),
            Kind::Filled => (
                theme.element.into(),
                theme.border.into(),
                theme.text.into(),
                theme.element_hover.into(),
            ),
            Kind::Ghost => (
                if self.selected {
                    theme.element_active.into()
                } else {
                    clear
                },
                clear,
                theme.text.into(),
                theme.ghost_hover.into(),
            ),
        };
        let focus_border: Hsla = if primary {
            theme.text.into()
        } else {
            theme.border_focused.into()
        };
        let command = self.command;
        div()
            .id(self.id)
            .role(Role::Button)
            .aria_label(self.label)
            .tab_stop(!self.disabled)
            .flex()
            .flex_none()
            .when(self.grow, |button| button.flex_1())
            .items_center()
            .justify_center()
            .gap(px(6.))
            .h(px(if ghost { 26. } else { 32. }))
            .when(self.icon_only, |button| button.w(px(28.)))
            .when(!self.icon_only, |button| {
                button.px(px(if ghost { 8. } else { 12. }))
            })
            .rounded(px(4.))
            .border_1()
            .border_color(border)
            .bg(bg)
            .text_color(text)
            .text_size(px(13.))
            .when(primary, |button| button.font_weight(FontWeight::SEMIBOLD))
            .when_some(self.icon, |button, glyph| {
                button.child(div().font_family(ICON_FONT).text_size(px(12.)).child(glyph))
            })
            .when(!self.icon_only, |button| button.child(self.label))
            .when_some(self.hint, |button, hint| {
                button.child(
                    div()
                        .text_size(px(11.5))
                        .font_weight(FontWeight::NORMAL)
                        .opacity(0.6)
                        .child(hint),
                )
            })
            .when(!self.disabled, |button| {
                button
                    .cursor_pointer()
                    .hover(move |style| style.bg(hover))
                    .focus_visible(move |style| style.border_color(focus_border))
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.command(command.clone(), window, cx)
                    }))
            })
    }
}

fn caption_buttons(maximized: bool, theme: &Theme) -> Div {
    div()
        .flex()
        .flex_none()
        .h_full()
        .child(caption(
            "minimize",
            icon::MINIMIZE,
            WindowControlArea::Min,
            false,
            theme,
        ))
        .child(caption(
            "maximize",
            if maximized {
                icon::RESTORE
            } else {
                icon::MAXIMIZE
            },
            WindowControlArea::Max,
            false,
            theme,
        ))
        .child(caption(
            "close",
            icon::CLOSE,
            WindowControlArea::Close,
            true,
            theme,
        ))
}

/// A Windows caption button. Windows handles the click through the control area.
fn caption(
    id: &'static str,
    glyph: &'static str,
    area: WindowControlArea,
    close: bool,
    theme: &Theme,
) -> Stateful<Div> {
    let hover = if close {
        theme.close_hover
    } else {
        theme.ghost_hover
    };
    div()
        .id(id)
        .w(px(46.))
        .h_full()
        .flex()
        .items_center()
        .justify_center()
        .font_family(ICON_FONT)
        .text_size(px(10.))
        .text_color(theme.text)
        .window_control_area(area)
        .hover(move |style| {
            let style = style.bg(hover);
            if close {
                style.text_color(rgb(0xffffff))
            } else {
                style
            }
        })
        .child(glyph)
}

/// The app icon (`assets/icon/wodoo.svg`) in the theme's colours: the w inside a ring.
fn logo(theme: &Theme) -> Div {
    div()
        .flex_none()
        .size(px(18.))
        .rounded_full()
        .border_2()
        .border_color(theme.accent)
        .bg(theme.card)
        .flex()
        .items_center()
        .justify_center()
        // Lifts the x-height glyph onto the ring's centre.
        .pb(px(2.))
        .text_color(theme.text)
        .text_size(px(10.))
        .line_height(px(14.))
        .font_weight(FontWeight::SEMIBOLD)
        .child("w")
}

fn chip(text: &'static str, tone: Tone) -> Div {
    div()
        .flex_none()
        .px(px(6.))
        .rounded(px(4.))
        .border_1()
        .border_color(tone.border)
        .bg(tone.bg)
        .text_color(tone.fg)
        .text_size(px(11.5))
        .font_weight(FontWeight::SEMIBOLD)
        .child(text)
}

fn card(theme: &Theme) -> Div {
    div()
        .bg(theme.card)
        .border_1()
        .border_color(theme.border)
        .rounded(px(6.))
}

fn muted(theme: &Theme, text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(12.5))
        .text_color(theme.text_muted)
        .child(text.into())
}

fn field_label(theme: &Theme, text: &'static str) -> Div {
    div()
        .text_size(px(12.5))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme.text_muted)
        .child(text)
}

fn section_label(theme: &Theme, text: &'static str) -> Div {
    div()
        .px_1()
        .pt_1()
        .text_size(px(12.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme.text_muted)
        .child(text)
}

fn detail_row(
    theme: &Theme,
    label: &'static str,
    detail: &'static str,
    value: String,
    dim: bool,
) -> Div {
    div()
        .px_4()
        .py_2()
        .flex()
        .items_center()
        .gap_3()
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(label)
                .child(muted(theme, detail)),
        )
        .child(
            div()
                .text_size(px(17.))
                .text_color(if dim {
                    theme.text_placeholder
                } else {
                    theme.text
                })
                .child(value),
        )
}

fn updated_text(elapsed: Duration) -> String {
    match elapsed.as_secs() {
        0..5 => "Updated just now".to_owned(),
        seconds @ 5..60 => format!("Updated {seconds}s ago"),
        seconds => format!("Updated {} min ago", seconds / 60),
    }
}

fn target_field_text(minutes: u32) -> String {
    format!("{}:{:02}", minutes / 60, minutes % 60)
}

fn leave_at<Tz: TimeZone>(
    now: DateTime<Tz>,
    attendance: Option<Attendance>,
    target_hours: f64,
) -> (Option<String>, &'static str) {
    let Some(attendance) = attendance else {
        return (None, "Awaiting current attendance");
    };
    let checked_in = attendance.state == AttendanceState::CheckedIn;
    let remaining = target_hours - attendance.hours_today;
    if remaining <= 0. {
        let value = if checked_in { "Now" } else { "Done" };
        return (Some(value.into()), "Target reached");
    }

    let today = now.date_naive();
    let finish = now + TimeDelta::seconds((remaining * 3600.).round() as i64);
    if finish.date_naive() != today {
        return (None, "Target would be reached after midnight");
    }
    let detail = if checked_in {
        "If you stay checked in"
    } else {
        "If you check in now"
    };
    (Some(finish.time().format("%H:%M").to_string()), detail)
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
    fn velopack_hook_arguments_start_the_normal_app() {
        let args = |list: &[&str]| list.iter().map(|arg| arg.to_string()).collect::<Vec<_>>();
        assert!(matches!(staging_argument(&args(&[])), Ok(None)));
        assert!(matches!(
            staging_argument(&args(&["--veloapp-install", "0.6.0"])),
            Ok(None)
        ));
        assert!(staging_argument(&args(&["--unknown"])).is_err());
    }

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
    fn reminder_survives_refresh_only_for_the_same_verified_checked_out_employee() {
        let checked_out = Demo {
            worked_before_shift: 4.,
            since: None,
        }
        .attendance(Utc::now());
        let live_with_reminder = || Live {
            attendance: Some(Reading::new(checked_out)),
            check_in_reminder: true,
            ..Live::default()
        };

        let mut live = live_with_reminder();
        live.reading_attendance = true;
        assert!(live.verified_checked_out());
        live.set_attendance(checked_out);
        assert!(live.check_in_reminder);

        for changed in [
            Attendance {
                employee_id: checked_out.employee_id + 1,
                ..checked_out
            },
            Attendance {
                state: AttendanceState::CheckedIn,
                ..checked_out
            },
            Attendance {
                display_systray: false,
                ..checked_out
            },
        ] {
            let mut live = live_with_reminder();
            live.set_attendance(changed);
            assert!(!live.check_in_reminder);
        }

        let mut live = live_with_reminder();
        live.attendance.as_mut().unwrap().as_of -= STALE_AFTER;
        assert!(!live.verified_checked_out());
        live.set_attendance(checked_out);
        assert!(!live.check_in_reminder);

        let mut live = live_with_reminder();
        live.fail_attendance(Failure::new("Refresh failed."));
        assert!(!live.verified_checked_out());
        assert!(!live.check_in_reminder);

        let mut live = live_with_reminder();
        live.reset();
        assert!(!live.check_in_reminder);
    }

    #[test]
    fn balance_display_keeps_the_sign_and_carries_hours_past_one_day() {
        assert_eq!(duration_text(-25.5, true), "−25:30");
        assert_eq!(duration_text(12.5, true), "+12:30");
        assert_eq!(duration_text(0., true), "00:00");
    }

    #[test]
    fn leave_time_projects_current_and_future_shifts_against_the_daily_target() {
        let now = DateTime::parse_from_rfc3339("2026-06-05T14:42:00+02:00").unwrap();
        let mut attendance = Demo {
            worked_before_shift: 6.4,
            since: None,
        }
        .attendance(now.to_utc());
        assert_eq!(
            leave_at(now, Some(attendance), 8.5),
            (Some("16:48".into()), "If you check in now")
        );
        assert_eq!(
            leave_at(now, Some(attendance), 6.0),
            (Some("Done".into()), "Target reached")
        );

        attendance.state = AttendanceState::CheckedIn;
        assert_eq!(
            leave_at(now, Some(attendance), 8.0),
            (Some("16:18".into()), "If you stay checked in")
        );
        assert_eq!(
            leave_at(now, Some(attendance), 6.4),
            (Some("Now".into()), "Target reached")
        );
        assert_eq!(
            leave_at(now, None, 8.5),
            (None, "Awaiting current attendance")
        );

        let night = DateTime::parse_from_rfc3339("2026-06-05T21:54:00+02:00").unwrap();
        assert_eq!(
            leave_at(night, Some(attendance), 8.5),
            (None, "Target would be reached after midnight")
        );
    }
}

mod activity;
mod controls;
mod dashboard;
mod text_field;
mod theme;
mod update;
mod window_restore;

use self::{
    activity::{PcActivity, Status},
    controls::*,
    text_field::{FieldSpec, TextField},
    theme::{MONO_FONT, Theme, Tone, UI_FONT, icon},
    update::{Bundled, UpdateState},
};
use chrono::{DateTime, Local, TimeDelta, TimeZone, Utc};
use gpui::{
    App, Bounds, Context, Div, Entity, FocusHandle, FontWeight, KeyBinding, QuitMode, Render, Role,
    ScrollAnchor, ScrollHandle, SharedString, Stateful, Subscription, TitlebarOptions, Window,
    WindowBounds, WindowControlArea, WindowOptions, actions, div, prelude::*, px, size,
};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use wodoo::{
    Appearance, Attendance, AttendanceState, ConnectionTarget, Failure, Identity, Preferences,
    Punch, SavedServer, Session,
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
const TITLE_BAR_HEIGHT: f32 = 38.;
const DISPLAY_BAR_HEIGHT: f32 = 54.;
const STATUS_BAR_HEIGHT: f32 = 28.;
const ATTENDANCE_CHANGED: &str = "Attendance changed elsewhere. Review the updated status.";
const WEB_DISABLED: &str = "Odoo has disabled web attendance.";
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
                move |window, cx| {
                    window_restore::install(window);
                    cx.new(|cx| Desktop::new(staging, window, cx))
                },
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
enum Balance {
    #[default]
    Pending,
    Unavailable,
    Known(Reading<f64>),
}

impl Balance {
    fn mark_failed(&mut self) {
        match self {
            Self::Known(reading) => reading.stale = true,
            _ => *self = Self::Unavailable,
        }
    }
}

#[derive(Default)]
struct Live {
    session: Option<Session>,
    identity: Option<Identity>,
    attendance: Option<Reading<Attendance>>,
    balance: Balance,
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
    // A fresh reading can still open the confirmation during a poll. Only a
    // completed poll can authorize the write or offer a punch on the board.
    fn punch_preview(&self) -> Option<Attendance> {
        self.attendance
            .as_ref()
            .filter(|reading| !self.recording && reading.fresh() && reading.value.display_systray)
            .map(|reading| reading.value)
    }

    fn freshness(&self) -> Option<String> {
        // A fast poll should update the age without flashing a loading label.
        if self.reading_attendance
            && self
                .last_refresh
                .is_some_and(|at| at.elapsed() >= Duration::from_secs(1))
        {
            return Some("Refreshing…".to_owned());
        }
        self.attendance
            .as_ref()
            .map(|reading| updated_text(reading.as_of.elapsed()))
    }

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
            self.balance = Balance::Pending;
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
        } else {
            self.balance = Balance::Unavailable;
        }
        self.notice = Some(Notice::warning(error.message));
    }
}

#[derive(Clone, Copy)]
struct Notice {
    text: &'static str,
    warning: bool,
    created: Instant,
}

impl Notice {
    fn info(text: &'static str) -> Self {
        Self {
            text,
            created: Instant::now(),
            warning: false,
        }
    }
    fn warning(text: &'static str) -> Self {
        Self {
            text,
            created: Instant::now(),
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

impl Confirmation {
    fn matches_refresh(self, current: Attendance) -> bool {
        current.display_systray
            && current.same_shift(&self.attendance)
            && current.device_tracking_enabled == self.without_gps
    }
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
    SetAppearance(Appearance),
    TogglePcActivity,
    ToggleDisplay,
    ConnectDisplay(Board),
    DisconnectDisplay,
    ForgetDisplay,
    SaveTarget,
    About(bool),
    CheckForUpdates,
    RestartToUpdate,
    OpenBundled(Bundled),
    OpenLatestRelease,
}

struct Desktop {
    icons: AppIcons,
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
    about_open: bool,
    about_focus: FocusHandle,
    settings_scroll: ScrollHandle,
    display_settings_anchor: ScrollAnchor,
    reveal_display_settings: bool,
    confirmation: Option<Confirmation>,
    confirm_focus: FocusHandle,
    display_focus: FocusHandle,
    punch_focus: FocusHandle,
    login_focus: FocusHandle,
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
        cx.set_global(Theme::resolve(preferences.appearance, window.appearance()));
        let appearance = cx.observe_window_appearance(window, |view, window, cx| {
            cx.set_global(Theme::resolve(
                view.preferences.appearance,
                window.appearance(),
            ));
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
            icons: AppIcons::new(&cx.svg_renderer(), window.scale_factor()),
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
            about_open: false,
            about_focus: cx.focus_handle().tab_stop(true),
            display_settings_anchor: ScrollAnchor::for_handle(settings_scroll.clone()),
            settings_scroll,
            reveal_display_settings: false,
            confirmation: None,
            confirm_focus: cx.focus_handle().tab_stop(true),
            display_focus: cx.focus_handle().tab_stop(true),
            punch_focus: cx.focus_handle().tab_stop(true),
            login_focus: cx.focus_handle().tab_stop(true),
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
        view.focus_main(window, cx);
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

    fn focus_main(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.demo_mode || self.live.session.is_some() {
            self.punch_focus.focus(window, cx);
        } else if self.staging.is_none() && self.live.login.is_none() {
            self.url.read(cx).focus.clone().focus(window, cx);
        } else {
            self.login_focus.focus(window, cx);
        }
    }

    fn move_focus(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        if forward {
            window.focus_next(cx);
        } else {
            window.focus_prev(cx);
        }
        // The display and target can sit outside the viewport in short windows.
        if self.settings_open {
            if self.display_focus.is_focused(window) {
                self.reveal_display_settings = true;
            } else if self.target.read(cx).focus.is_focused(window) {
                self.settings_scroll.set_offset(Default::default());
            }
            cx.notify();
        }
    }

    fn open_settings(&mut self, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.settings_open = open;
        self.about_open = false;
        self.target_error = None;
        if open {
            self.confirmation = None;
            self.settings_scroll.set_offset(Default::default());
            let text = target_field_text(self.preferences.daily_target_minutes);
            self.target.update(cx, |field, _| field.set_value(text));
            self.target.read(cx).focus.clone().focus(window, cx);
        } else {
            self.focus_main(window, cx);
        }
    }

    fn save_target(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let minutes = match parse_daily_target(&self.target.read(cx).value) {
            Ok(minutes) => minutes,
            Err(error) => {
                self.target_error = Some(error.message);
                self.target.read(cx).focus.clone().focus(window, cx);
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

    fn open_bundled(&mut self, file: Bundled, cx: &mut Context<Self>) {
        match update::bundled_file(file) {
            Ok(path) => cx.open_with_system(&path),
            Err(_) => self.set_notice(Some(Notice::warning(
                "wOdoo could not save that file to your temp folder to open it.",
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
        if !self.demo_mode {
            self.confirmation = None;
        }
        self.live.fail_attendance(error);
    }

    fn tick(&mut self, cx: &mut Context<Self>) {
        if self
            .notice()
            .is_some_and(|n| !n.warning && n.created.elapsed() >= Duration::from_secs(5))
        {
            self.set_notice(None);
            cx.notify();
        }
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
            self.focus_main(window, cx);
            cx.notify();
        }
        if update.open_settings {
            self.about_open = false;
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

    fn sign_in(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
                    self.focus_main(window, cx);
                    return;
                }
            }
        };
        self.live.reset();
        let revision = self.live.revision;
        let cancel = Arc::new(AtomicBool::new(false));
        self.live.login = Some(cancel.clone());
        let save = self.staging.is_none();
        if save {
            self.url
                .update(cx, |field, _| field.set_value(target.url().to_owned()));
        }
        self.focus_main(window, cx);
        let task = cx.background_executor().spawn(async move {
            let warning = save
                .then(|| SavedServer::save(&target))
                .and_then(Result::err);
            (wodoo::login(&target, &cancel), warning)
        });
        cx.spawn_in(window, async move |this, cx| {
            let (result, warning) = task.await;
            let _ = cx.update(|window, cx| {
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
                    if !view.settings_open {
                        view.focus_main(window, cx);
                    }
                    cx.notify();
                });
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
                        if !view.demo_mode
                            && view
                                .confirmation
                                .is_some_and(|prompt| !prompt.matches_refresh(attendance))
                        {
                            view.confirmation = None;
                            view.live.notice =
                                Some(Notice::warning(if attendance.display_systray {
                                    ATTENDANCE_CHANGED
                                } else {
                                    WEB_DISABLED
                                }));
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
                            view.live.balance = Balance::Known(Reading::new(hours));
                        }
                        Err(error) if error.expired => {
                            view.fail_live(error);
                        }
                        Err(_) => view.live.balance.mark_failed(),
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

    fn punch_preview(&self) -> Option<Attendance> {
        if self.demo_mode {
            return Some(self.demo.attendance(Utc::now()));
        }
        self.live.session.as_ref()?;
        self.live.punch_preview()
    }

    fn punch_candidate(&self) -> Option<Attendance> {
        self.punch_preview()
            .filter(|_| self.demo_mode || !self.live.reading_attendance)
    }

    fn request_punch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(attendance) = self.punch_preview()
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
                                ATTENDANCE_CHANGED
                            } else {
                                WEB_DISABLED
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
                self.focus_main(window, cx);
                if !demo {
                    self.refresh(cx);
                }
            }
            Command::SignIn => self.sign_in(window, cx),
            Command::Disconnect if !self.live.recording => {
                self.display.cancel_prompt();
                self.display_result = None;
                self.confirmation = None;
                self.settings_open = false;
                self.live.reset();
                self.focus_main(window, cx);
            }
            Command::Refresh if self.demo_mode => {
                self.demo_notice = Some(Notice::info("Demo readings refreshed."));
            }
            Command::Refresh => self.refresh(cx),
            Command::RequestPunch => self.request_punch(window, cx),
            Command::Confirm => {
                self.confirm(window, cx);
                self.focus_main(window, cx);
            }
            Command::Cancel => {
                if self.confirmation.take().is_some() {
                    self.focus_main(window, cx);
                } else if self.settings_open && self.about_open {
                    self.show_about(false, window, cx);
                } else if self.settings_open {
                    self.open_settings(false, window, cx);
                } else if !self.demo_mode && self.live.login.is_some() {
                    self.live.reset();
                    self.live.notice = Some(Notice::info("Sign-in cancelled."));
                    self.focus_main(window, cx);
                }
            }
            Command::Settings(open) => self.open_settings(open, window, cx),
            Command::SetAppearance(appearance) => {
                let preferences = Preferences {
                    appearance,
                    ..self.preferences
                };
                match preferences.save() {
                    Ok(()) => {
                        self.preferences = preferences;
                        cx.set_global(Theme::resolve(appearance, window.appearance()));
                        window.refresh();
                    }
                    Err(error) => self.set_notice(Some(Notice::warning(error.message))),
                }
            }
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
            Command::About(open) => self.show_about(open, window, cx),
            Command::CheckForUpdates => self.check_for_updates(cx),
            Command::RestartToUpdate => self.restart_to_update(),
            Command::OpenBundled(file) => self.open_bundled(file, cx),
            Command::OpenLatestRelease => cx.open_url(update::LATEST_RELEASE_PAGE),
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
            self.focus_main(window, cx);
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

    fn switch_label(&self) -> &'static str {
        match (
            self.demo_mode,
            self.staging.is_some(),
            self.live.session.is_some(),
        ) {
            (false, _, _) => "Open demo",
            (true, true, true) => "Return to staging",
            (true, true, false) => "Open staging",
            (true, false, true) => "Return to work",
            (true, false, false) => "Connect to work",
        }
    }

    fn title_bar(&self, window: &Window, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let (mode, tone) = self.mode(theme);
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
                    .child(self.icons.title())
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
                    .when(self.demo_mode, |bar| {
                        bar.child(
                            Btn::new("mode", self.switch_label(), Command::Mode(false))
                                .kind(Kind::Ghost)
                                .render(theme, cx),
                        )
                    })
                    .child(
                        Btn::new(
                            "settings",
                            "Settings",
                            Command::Settings(!self.settings_open),
                        )
                        .kind(Kind::Ghost)
                        .icon(icon::SETTINGS)
                        .hint("Ctrl+,")
                        .icon_only()
                        .selected(self.settings_open)
                        .render(theme, cx),
                    ),
            )
            .child(div().mx_1().w(px(1.)).h(px(18.)).bg(theme.border))
            .child(caption_buttons(window.is_maximized(), theme))
    }

    fn display_bar(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        row()
            .flex_none()
            .h(px(DISPLAY_BAR_HEIGHT))
            .px_5()
            .gap_3()
            .bg(theme.chrome)
            .border_t_1()
            .border_color(theme.border)
            .child(glyph(icon::USB, 16.).text_color(theme.text_muted))
            .child(
                div()
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Odoo display"),
            )
            .child(
                muted(theme, self.display.status())
                    .id("main-display-status")
                    .role(Role::Status)
                    .flex_1()
                    .min_w(px(0.))
                    .truncate(),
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
        let connected = !self.demo_mode && self.live.session.is_some();
        let status = if self.demo_mode {
            "Demo · fictional data"
        } else if connected {
            if self.staging.is_some() {
                "Connected to staging"
            } else {
                "Connected to work"
            }
        } else if self.live.login.is_some() {
            "Waiting for Edge…"
        } else {
            "Signed out"
        };
        let warning = if self.settings_open || (!connected && !self.demo_mode) {
            None
        } else if self.notice().is_some() {
            self.warning()
        } else if self.show_check_in_reminder() {
            Some("Remember to check in.")
        } else if connected
            && self
                .live
                .attendance
                .as_ref()
                .is_some_and(|a| !a.value.display_systray)
        {
            Some(WEB_DISABLED)
        } else {
            None
        };
        let freshness = if connected && warning.is_none() {
            self.live.freshness()
        } else {
            None
        };
        row()
            .flex_none()
            .h(px(STATUS_BAR_HEIGHT))
            .px_4()
            .gap_3()
            .bg(theme.chrome)
            .border_t_1()
            .border_color(theme.border_variant)
            .text_size(px(12.))
            .text_color(theme.text_muted)
            .child(
                row()
                    .id("notice")
                    .role(Role::Status)
                    .flex_1()
                    .min_w(px(0.))
                    .gap_2()
                    .map(|row| {
                        if let Some(text) = warning {
                            row.text_color(theme.warning.fg)
                                .aria_label(text)
                                .tooltip(move |_, cx| cx.new(|_| Tooltip(text.into())).into())
                                .child(glyph(icon::WARNING, 12.))
                                .child(div().min_w(px(0.)).truncate().child(text))
                        } else if let Some(notice) = self.notice().filter(|n| !n.warning) {
                            row.child(glyph(icon::CHECK, 12.).text_color(theme.success.fg))
                                .child(div().truncate().child(notice.text))
                        } else {
                            row.child(div().size(px(6.)).rounded_full().bg(if connected {
                                theme.success.fg
                            } else {
                                theme.text_placeholder
                            }))
                            .child(div().truncate().child(status))
                        }
                    }),
            )
            .children(
                self.update_state
                    .ready_version()
                    .filter(|_| warning.is_none())
                    .map(|version| {
                        div()
                            .id("update-ready")
                            .role(Role::Status)
                            .flex_none()
                            .text_color(theme.info.fg)
                            .child(format!("Update {version} ready"))
                    }),
            )
            .children(freshness.map(|text| div().flex_none().child(text)))
            .child(
                row()
                    .gap(px(6.))
                    .text_color(activity_color)
                    .child(glyph(icon::PC, 12.))
                    .child(activity.label()),
            )
    }

    fn warning(&self) -> Option<&'static str> {
        self.notice()
            .filter(|notice| notice.warning)
            .map(|notice| notice.text)
    }

    fn sign_in_panel(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let pending = self.live.login.is_some();
        let staging = self.staging.is_some();
        let heading = if pending {
            "Finish signing in"
        } else if staging {
            "Connect to staging"
        } else {
            "Connect to Odoo"
        };
        let instructions = if pending {
            "Complete sign-in in Microsoft Edge, then return here."
        } else if staging {
            "Sign in to this staging server with Microsoft Edge."
        } else {
            "Use your work account to sign in with Microsoft Edge."
        };
        column()
            .w_full()
            .max_w(px(424.))
            .mx_auto()
            .gap_4()
            .child(
                column()
                    .items_center()
                    .gap_2()
                    .child(self.icons.large())
                    .child(
                        div()
                            .text_size(px(23.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(heading),
                    )
                    .child(muted(theme, instructions)),
            )
            .child(
                card(theme)
                    .p_5()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .when(!pending && !staging, |form| {
                        form.child(
                            column()
                                .gap(px(6.))
                                .child(
                                    div()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child("Odoo server URL"),
                                )
                                .child(self.url.clone()),
                        )
                    })
                    .when(pending || staging, |form| {
                        let url = self
                            .staging
                            .as_ref()
                            .map(|server| server.url().to_owned())
                            .unwrap_or_else(|| self.url.read(cx).value.clone());
                        form.child(muted(theme, url).font_family(MONO_FONT).truncate())
                    })
                    .when_some(self.warning(), |form, text| {
                        form.child(message(theme.warning, text))
                    })
                    .map(|form| {
                        if pending {
                            form.child(
                                Btn::new("cancel-sign-in", "Cancel sign-in", Command::Cancel)
                                    .hint("Esc")
                                    .large()
                                    .render(theme, cx)
                                    .track_focus(&self.login_focus),
                            )
                        } else {
                            form.child(
                                Btn::new("sign-in", "Sign in with Edge", Command::SignIn)
                                    .icon(icon::OPEN)
                                    .kind(Kind::Primary)
                                    .large()
                                    .render(theme, cx)
                                    .track_focus(&self.login_focus),
                            )
                        }
                    }),
            )
    }

    fn show_about(&mut self, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.about_open = open;
        self.settings_scroll.set_offset(Default::default());
        self.about_focus.focus(window, cx);
    }

    fn settings_panel(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        if self.about_open {
            return self.about_panel(theme, cx);
        }
        let server = self
            .staging
            .as_ref()
            .map(|target| target.url().to_owned())
            .or_else(|| {
                let value = self.url.read(cx).value.trim().to_owned();
                ConnectionTarget::work(&value)
                    .ok()
                    .map(|server| server.url().to_owned())
            });
        let connected = !self.demo_mode && self.live.session.is_some();
        let enabled = self.preferences.pc_activity;
        let activity = Btn::new(
            "pc-activity-toggle",
            if enabled { "On" } else { "Off" },
            Command::TogglePcActivity,
        )
        .hint("Alt+A")
        .render(theme, cx)
        .role(Role::Switch)
        .aria_toggled(if enabled {
            gpui::Toggled::True
        } else {
            gpui::Toggled::False
        })
        .aria_label("PC activity")
        .child(
            row()
                .rounded_full()
                .w(px(28.))
                .h(px(16.))
                .px(px(2.))
                .bg(if enabled { theme.accent } else { theme.track })
                .when(enabled, |track| track.justify_end())
                .child(div().rounded_full().size(px(12.)).bg(if enabled {
                    theme.on_accent
                } else {
                    theme.text
                })),
        );
        let themes = [
            (Appearance::System, "System"),
            (Appearance::Light, "Light"),
            (Appearance::Dark, "Dark"),
        ];
        let picker = row()
            .p(px(2.))
            .rounded(px(7.))
            .border_1()
            .border_color(theme.border)
            .bg(theme.canvas)
            .children(themes.into_iter().map(|(appearance, label)| {
                let selected = self.preferences.appearance == appearance;
                Btn::new(label, label, Command::SetAppearance(appearance))
                    .kind(Kind::Ghost)
                    .selected(selected)
                    .render(theme, cx)
                    .aria_label(format!("{label} theme"))
                    .aria_selected(selected)
                    .text_color(if selected {
                        theme.text
                    } else {
                        theme.text_muted
                    })
            }));
        column()
            .gap_3()
            .child(
                row()
                    .gap_2()
                    .child(
                        Btn::new("settings-back", "Back", Command::Settings(false))
                            .kind(Kind::Ghost)
                            .icon(icon::BACK)
                            .icon_only()
                            .hint("Esc")
                            .render(theme, cx),
                    )
                    .child(
                        div()
                            .text_size(px(20.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Settings"),
                    )
                    .child(
                        Btn::new("about", "About", Command::About(true))
                            .kind(Kind::Ghost)
                            .icon(icon::INFO)
                            .render(theme, cx)
                            .track_focus(&self.about_focus)
                            .ml_auto(),
                    ),
            )
            .when_some(self.warning(), |panel, text| {
                panel.child(message(theme.warning, text))
            })
            .child(
                card(theme)
                    .px_4()
                    .child(
                        setting(
                            theme,
                            icon::CLOCK,
                            "Daily target",
                            "Hours and minutes, e.g. 8:30",
                        )
                        .child(div().w(px(78.)).flex_none().child(self.target.clone()))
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
                                .pb_2()
                                .text_size(px(13.))
                                .text_color(theme.error.fg)
                                .child(error),
                        )
                    })
                    .child(
                        setting(
                            theme,
                            icon::PC,
                            "PC activity",
                            "Idle time and check-in reminders",
                        )
                        .border_t_1()
                        .border_color(theme.border_variant)
                        .child(activity),
                    )
                    .child(
                        setting(
                            theme,
                            icon::APPEARANCE,
                            "Appearance",
                            "System follows Windows.",
                        )
                        .border_t_1()
                        .border_color(theme.border_variant)
                        .child(picker),
                    ),
            )
            .child(
                card(theme)
                    .px_4()
                    .child(
                        setting(
                            theme,
                            icon::CLOUD,
                            "Odoo server",
                            server.unwrap_or_else(|| "No server configured".into()),
                        )
                        .when(connected, |row| {
                            row.child(
                                Btn::new("disconnect", "Disconnect", Command::Disconnect)
                                    .disabled(self.live.recording)
                                    .render(theme, cx),
                            )
                        })
                        .when(self.demo_mode, |row| {
                            row.child(
                                Btn::new(
                                    "work-settings",
                                    self.switch_label(),
                                    Command::Mode(false),
                                )
                                .render(theme, cx),
                            )
                        }),
                    )
                    .when(!self.demo_mode, |card| {
                        card.child(
                            setting(
                                theme,
                                icon::INFO,
                                "Demo mode",
                                "Fictional data for development",
                            )
                            .border_t_1()
                            .border_color(theme.border_variant)
                            .child(
                                Btn::new("open-demo", self.switch_label(), Command::Mode(true))
                                    .disabled(self.live.recording)
                                    .render(theme, cx),
                            ),
                        )
                    }),
            )
            .child(
                self.display_panel(theme, cx)
                    .id("display-settings")
                    .anchor_scroll(Some(self.display_settings_anchor.clone())),
            )
    }

    fn about_panel(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let ready = matches!(self.update_state, UpdateState::Ready(_));
        let updates = row()
            .gap_3()
            .child(
                column()
                    .flex_1()
                    .min_w(px(0.))
                    .gap_1()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("Updates"))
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
            })
            .when(
                matches!(self.update_state, UpdateState::NotInstalled),
                |row| {
                    row.child(
                        Btn::new(
                            "latest-release",
                            "Latest version",
                            Command::OpenLatestRelease,
                        )
                        .kind(Kind::Ghost)
                        .icon(icon::OPEN)
                        .render(theme, cx),
                    )
                },
            );
        column()
            .gap_4()
            .child(
                row().gap_2().child(
                    Btn::new("about-back", "Back to settings", Command::About(false))
                        .kind(Kind::Ghost)
                        .icon(icon::BACK)
                        .hint("Esc")
                        .render(theme, cx)
                        .track_focus(&self.about_focus),
                ),
            )
            .child(
                row()
                    .gap_3()
                    .justify_center()
                    .py_2()
                    .child(self.icons.large())
                    .child(
                        column()
                            .child(
                                div()
                                    .text_size(px(20.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("About wOdoo"),
                            )
                            .child(muted(theme, concat!("Version ", env!("CARGO_PKG_VERSION")))),
                    ),
            )
            .when_some(self.warning(), |panel, text| {
                panel.child(message(theme.warning, text))
            })
            .child(
                card(theme)
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(updates)
                    .child(
                        row()
                            .pt_3()
                            .border_t_1()
                            .border_color(theme.border_variant)
                            .gap_2()
                            .child(muted(theme, "MIT License").flex_1())
                            .child(
                                Btn::new(
                                    "open-license",
                                    "License",
                                    Command::OpenBundled(Bundled::License),
                                )
                                .kind(Kind::Ghost)
                                .icon(icon::OPEN)
                                .render(theme, cx),
                            )
                            .child(
                                Btn::new(
                                    "open-notices",
                                    "Third-party notices",
                                    Command::OpenBundled(Bundled::Notices),
                                )
                                .kind(Kind::Ghost)
                                .icon(icon::OPEN)
                                .render(theme, cx),
                            ),
                    ),
            )
            .child(muted(theme, DISCLAIMER).text_size(px(12.)).px_1())
    }

    fn display_panel(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let display = &self.display;
        let enabled = display.enabled();
        let saved_present = display.boards().iter().any(|board| display.assigned(board));
        card(theme)
            .px_4()
            .pb_3()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                setting(theme, icon::USB, "Odoo display", display.status())
                    .id("display-status")
                    .role(Role::Status)
                    .pb_0()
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
                        "Use a USB data cable to connect a Doodoo display.",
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

fn setting(
    theme: &Theme,
    icon: &'static str,
    name: &'static str,
    detail: impl Into<SharedString>,
) -> Div {
    row()
        .py_3()
        .gap_3()
        .child(glyph(icon, 16.).text_color(theme.text_muted))
        .child(
            column()
                .flex_1()
                .min_w(px(0.))
                .child(div().font_weight(FontWeight::SEMIBOLD).child(name))
                .child(muted(theme, detail).truncate()),
        )
}

fn message(tone: Tone, text: &'static str) -> impl IntoElement {
    row()
        .flex_none()
        .id(text)
        .role(Role::Status)
        .gap_2()
        .px_3()
        .py_2()
        .rounded(px(6.))
        .bg(tone.bg)
        .border_1()
        .border_color(tone.border)
        .text_size(px(13.))
        .text_color(tone.fg)
        .child(glyph(icon::WARNING, 14.))
        .child(div().flex_1().child(text))
}

impl Render for Desktop {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.icons.scale != window.scale_factor() {
            self.icons = AppIcons::new(&cx.svg_renderer(), window.scale_factor());
        }
        if std::mem::take(&mut self.reveal_display_settings) && self.settings_open {
            self.display_settings_anchor.scroll_to(window, cx);
            window.on_next_frame(|window, _| window.refresh());
        }
        let theme = *cx.global::<Theme>();
        let body = if !self.settings_open && (self.demo_mode || self.live.session.is_some()) {
            self.dashboard(window.viewport_size().height, &theme, cx)
                .into_any_element()
        } else {
            let body = if self.settings_open {
                self.settings_panel(&theme, cx)
            } else {
                self.sign_in_panel(&theme, cx)
            };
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
                    column()
                        .w_full()
                        .min_h_full()
                        .max_w(px(640.))
                        .mx_auto()
                        .px_5()
                        .py_4()
                        .child(
                            div()
                                .flex_none()
                                .when(!self.settings_open, |body| body.my_auto())
                                .child(body),
                        ),
                )
                .into_any_element()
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
            .on_action(
                cx.listener(|view, _: &FocusNext, window, cx| view.move_focus(true, window, cx)),
            )
            .on_action(
                cx.listener(|view, _: &FocusPrevious, window, cx| {
                    view.move_focus(false, window, cx)
                }),
            )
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
            .child(body)
            .when(!self.settings_open, |window| {
                window.child(self.display_bar(&theme, cx))
            })
            .child(self.status_bar(&theme))
    }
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
    format!("{sign}{}", clock_text(minutes))
}

fn clock_text(minutes: u64) -> String {
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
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

    fn checked_out_attendance() -> Attendance {
        Demo {
            worked_before_shift: 4.,
            since: None,
        }
        .attendance(Utc::now())
    }

    #[test]
    fn quick_polls_keep_the_age_and_action_visible_until_the_reading_fails() {
        let mut live = Live::default();
        live.set_attendance(checked_out_attendance());
        let before = live.freshness();
        live.last_refresh = Some(Instant::now());
        live.reading_attendance = true;
        assert_eq!(live.freshness(), before);
        assert!(live.punch_preview().is_some());

        live.last_refresh = Some(Instant::now() - Duration::from_secs(2));
        assert_eq!(live.freshness().as_deref(), Some("Refreshing…"));
        live.reading_attendance = false;
        live.fail_attendance(Failure::new("Refresh failed."));
        assert!(live.punch_preview().is_none());
    }

    #[test]
    fn a_prompt_opened_during_refresh_requires_the_same_shift_and_consent() {
        let attendance = checked_out_attendance();
        let prompt = Confirmation {
            attendance,
            without_gps: false,
            board_session: None,
        };
        assert!(prompt.matches_refresh(attendance));
        assert!(!prompt.matches_refresh(Attendance {
            employee_id: 2,
            ..attendance
        }));
        assert!(!prompt.matches_refresh(Attendance {
            state: AttendanceState::CheckedIn,
            ..attendance
        }));
        assert!(!prompt.matches_refresh(Attendance {
            display_systray: false,
            ..attendance
        }));
        assert!(!prompt.matches_refresh(Attendance {
            device_tracking_enabled: true,
            ..attendance
        }));
    }

    #[test]
    fn balance_retries_preserve_unavailability_or_the_last_known_value() {
        let attendance = checked_out_attendance();
        let mut live = Live::default();
        live.set_attendance(attendance);
        live.balance.mark_failed();
        live.set_attendance(attendance);
        assert!(matches!(live.balance, Balance::Unavailable));

        live.balance = Balance::Known(Reading::new(1.5));
        live.balance.mark_failed();
        assert!(matches!(&live.balance, Balance::Known(r) if !r.fresh() && r.value == 1.5));
        live.set_attendance(Attendance {
            employee_id: 2,
            ..attendance
        });
        assert!(matches!(live.balance, Balance::Pending));
    }

    #[test]
    fn reminder_survives_refresh_only_for_the_same_verified_checked_out_employee() {
        let checked_out = checked_out_attendance();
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

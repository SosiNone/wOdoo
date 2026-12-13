//! Today's attendance, target and confirmation controls.
use super::*;
use gpui::{PathBuilder, Rgba, canvas, point};
use std::f32::consts::TAU;

impl Desktop {
    fn current_attendance(&self, now: DateTime<Local>) -> (Option<Attendance>, bool) {
        if self.demo_mode {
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
        }
    }

    fn shift_status(&self, reading: Option<Attendance>, stale: bool, theme: &Theme) -> Div {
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
        let color = if stale { theme.warning.fg } else { dot };
        row()
            .gap_2()
            .child(
                row()
                    .justify_center()
                    .rounded_full()
                    .size(px(16.))
                    .bg(color.opacity(0.14))
                    .child(div().size(px(8.)).rounded_full().bg(color)),
            )
            .child(div().font_weight(FontWeight::SEMIBOLD).child(label))
            .when(stale, |row| row.child(chip("Stale", theme.warning)))
            .children(since.filter(|_| !stale).map(|text| muted(theme, text)))
    }

    fn overtime(&self, theme: &Theme) -> Div {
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

        let color = if !balance_current {
            theme.text_muted
        } else if balance.starts_with('−') {
            theme.warning.fg
        } else if balance.starts_with('+') {
            theme.success.fg
        } else {
            theme.text
        };
        metric(
            theme,
            icon::HISTORY,
            "Total overtime",
            balance,
            balance_detail,
            color,
        )
    }

    fn employee(&self, now: DateTime<Local>, theme: &Theme) -> Div {
        let (name, company) = if self.demo_mode {
            ("Alex Morgan", "Demo company")
        } else {
            self.live
                .identity
                .as_ref()
                .map_or(("Employee", ""), |identity| {
                    (identity.name.as_str(), identity.company.as_str())
                })
        };
        row()
            .gap_3()
            .child(
                row()
                    .size(px(38.))
                    .flex_none()
                    .justify_center()
                    .rounded_full()
                    .bg(theme.info.bg)
                    .border_1()
                    .border_color(theme.info.border)
                    .text_color(theme.info.fg)
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(initials(name)),
            )
            .child(
                column()
                    .min_w(px(0.))
                    .flex_1()
                    .child(
                        div()
                            .text_size(px(16.))
                            .line_height(px(21.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .truncate()
                            .child(name.to_owned()),
                    )
                    .child(muted(theme, company.to_owned()).truncate()),
            )
            .child(
                row()
                    .gap_2()
                    .flex_none()
                    .text_color(theme.text_muted)
                    .text_size(px(13.))
                    .child(glyph(icon::CALENDAR, 14.))
                    .child(now.format("%a, %-d %b %Y").to_string()),
            )
    }

    pub(super) fn dashboard(
        &self,
        height: gpui::Pixels,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let now = Local::now();
        let (reading, stale) = self.current_attendance(now);
        let target = f64::from(self.preferences.daily_target_minutes) / 60.;
        let (leave, detail) = leave_at(now, reading.filter(|_| !stale), target);
        let reminder = if self.show_check_in_reminder() {
            Some("Your PC is active. Remember to check in.")
        } else if reading.is_some_and(|a| !a.display_systray) {
            Some("Odoo has disabled check-in and check-out from the web client.")
        } else {
            None
        };
        let warning = self.warning().or(reminder);
        // Let the summary breathe as the window grows. At the minimum height
        // the action row still fits, even if a long notice needs to wrap.
        let has_message = warning.is_some() || self.confirmation.is_some_and(|c| c.without_gps);
        let room = ((height - px(if has_message { 514. } else { 460. })) / px(120.)).clamp(0., 1.);
        let gap = px(8. + 8. * room);
        let progress = Progress::new(reading.map(|a| a.hours_today), target, stale);
        let fill = if stale {
            theme.text_placeholder
        } else if progress.reached {
            theme.success.fg
        } else {
            theme.accent
        };
        let summary = row()
            .py(px(7. + 14. * room))
            .child(row().flex_1().justify_center().child(progress_dial(
                theme,
                progress.percent,
                fill,
                114. + 36. * room,
            )))
            .child(
                column()
                    .w(gpui::relative(0.56))
                    .gap(px(4. + 5. * room))
                    .child(self.shift_status(reading, stale, theme))
                    .child(
                        row()
                            .gap_2()
                            .child(
                                div()
                                    .id("worked")
                                    .role(Role::Status)
                                    .aria_label("Worked today")
                                    .aria_value(progress.time.clone())
                                    .text_color(if stale { theme.text_muted } else { theme.text })
                                    .text_size(px(44.))
                                    .line_height(px(50.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(progress.time),
                            )
                            .child(
                                div()
                                    .mt_2()
                                    .text_size(px(18.))
                                    .text_color(theme.text_muted)
                                    .child(format!("/ {}", duration_text(target, false))),
                            )
                            .child(
                                Btn::new(
                                    "change-target",
                                    "Change daily target",
                                    Command::Settings(true),
                                )
                                .icon(icon::EDIT)
                                .icon_only()
                                .hint("Ctrl+,")
                                .kind(Kind::Ghost)
                                .render(theme, cx)
                                .text_color(theme.text_muted),
                            ),
                    )
                    .child(
                        div()
                            .text_color(if progress.reached && !stale {
                                theme.success.fg
                            } else {
                                theme.text_muted
                            })
                            .child(progress.note),
                    ),
            );

        let leave_color = if leave.is_some() {
            theme.text
        } else {
            theme.text_muted
        };
        let metrics = div()
            .flex()
            .border_t_1()
            .border_color(theme.border)
            .py(px(6. + 10. * room))
            .child(metric(
                theme,
                icon::CLOCK,
                "Leave at",
                leave.unwrap_or_else(|| "—".into()),
                detail,
                leave_color,
            ))
            .child(div().w(px(1.)).bg(theme.border))
            .child(self.overtime(theme));

        column()
            .flex_1()
            .min_h(px(0.))
            .w_full()
            .max_w(px(640.))
            .mx_auto()
            .px_5()
            .py(gap)
            .gap(gap)
            .justify_center()
            .child(
                div()
                    .id("summary")
                    .flex_initial()
                    .min_h(px(0.))
                    .overflow_y_scroll()
                    .child(
                        column()
                            .gap(gap)
                            .child(self.employee(now, theme))
                            .child(card(theme).child(summary).child(metrics)),
                    ),
            )
            .when_some(warning, |panel, text| {
                panel.child(message(theme.warning, text))
            })
            .child(self.attendance_controls(reading, theme, cx).flex_none())
    }

    fn attendance_controls(
        &self,
        reading: Option<Attendance>,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        if let Some(confirmation) = self.confirmation {
            let gps = confirmation.without_gps;
            let action = confirmation.attendance.state.action_label();
            let label = if gps {
                "Continue without GPS"
            } else {
                "Confirm"
            };
            return column()
                .gap_2()
                .when(gps, |panel| {
                    panel.child(message(
                        theme.warning,
                        "Odoo may log your IP address and its approximate location.",
                    ))
                })
                .child(
                    row()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_size(px(16.))
                                .child(format!("{action}?")),
                        )
                        .child(
                            Btn::new("cancel-punch", "Cancel", Command::Cancel)
                                .large()
                                .hint("Esc")
                                .render(theme, cx),
                        )
                        .child(
                            Btn::new("confirm", label, Command::Confirm)
                                .large()
                                .kind(Kind::Primary)
                                .icon(icon::CHECK)
                                .render(theme, cx)
                                .aria_label(format!("{action}? {label}"))
                                .track_focus(&self.confirm_focus),
                        ),
                );
        }
        let refreshing = self.live.reading_attendance && !self.demo_mode;
        let action = if self.live.recording {
            "Recording…"
        } else {
            reading.map_or("Check in", |reading| reading.state.action_label())
        };
        let icon = if reading.is_some_and(|a| a.state == AttendanceState::CheckedIn) {
            icon::SIGN_OUT
        } else {
            icon::START
        };
        let disabled = self.punch_candidate().is_none();
        row()
            .gap_3()
            .child(
                Btn::new("punch", action, Command::RequestPunch)
                    .kind(Kind::Primary)
                    .hint("Ctrl+B")
                    .icon(icon)
                    .large()
                    .grow()
                    .disabled(disabled)
                    .render(theme, cx)
                    .track_focus(&self.punch_focus.clone().tab_stop(!disabled)),
            )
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
                .large()
                .disabled(self.live.recording || refreshing)
                .render(theme, cx),
            )
    }
}

struct Progress {
    percent: Option<u32>,
    time: String,
    note: String,
    reached: bool,
}

impl Progress {
    fn new(hours: Option<f64>, target: f64, stale: bool) -> Self {
        let Some(hours) = hours else {
            return Self {
                percent: None,
                time: "—".into(),
                note: "Waiting for attendance".into(),
                reached: false,
            };
        };
        // Show completed minutes only. Rounding up would show the target
        // time and "00:00 left" while the employee still needs to work.
        // Round away sub-microsecond floating point noise at minute boundaries.
        let elapsed = Duration::from_secs_f64(hours * 3600.);
        let minutes = elapsed.as_secs() / 60;
        let target_minutes = (target * 60.).round() as u64;
        let reached = minutes >= target_minutes;
        let note = if stale {
            "Refresh to update today’s hours".into()
        } else if !reached {
            format!("{} left today", clock_text(target_minutes - minutes))
        } else if minutes == target_minutes {
            "Target reached".into()
        } else {
            format!("{} over target", clock_text(minutes - target_minutes))
        };
        Self {
            percent: Some((hours / target * 100.).floor() as u32),
            time: clock_text(minutes),
            note,
            reached,
        }
    }
}

fn initials(name: &str) -> String {
    let mut words = name.split_whitespace();
    let first = words.next().and_then(|word| word.chars().next());
    let last = words.next_back().and_then(|word| word.chars().next());
    first
        .into_iter()
        .chain(last)
        .flat_map(char::to_uppercase)
        .take(2)
        .collect()
}

fn metric(
    theme: &Theme,
    icon: &'static str,
    label: &'static str,
    value: String,
    detail: &'static str,
    color: Rgba,
) -> Div {
    column()
        .flex_1()
        .min_w(px(0.))
        .px(px(22.))
        .gap(px(2.))
        .child(
            row()
                .gap_2()
                .text_color(theme.text_muted)
                .text_size(px(13.))
                .child(glyph(icon, 14.))
                .child(label),
        )
        .child(
            div()
                .font_family(MONO_FONT)
                .text_size(px(25.))
                .line_height(px(32.))
                .text_color(color)
                .child(value),
        )
        .child(muted(theme, detail))
}

/// One mark per percentage point, starting at twelve o'clock. Batch all
/// marks of each colour into a single path at the actual display scale.
fn progress_dial(
    theme: &Theme,
    percent: Option<u32>,
    fill: Rgba,
    diameter: f32,
) -> impl IntoElement {
    let track = theme.track;
    let filled = percent.unwrap_or_default().min(100);
    let dial = canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let center = bounds.center();
            let radius = bounds.size.width / 2.;
            for (range, color) in [(0..filled, fill), (filled..100, track)] {
                if range.is_empty() {
                    continue;
                }
                let mut ticks = PathBuilder::stroke(radius * 0.037);
                for index in range {
                    let (sin, cos) = (TAU * index as f32 / 100.).sin_cos();
                    let at = |r| center + point(radius * sin * r, radius * -cos * r);
                    ticks.move_to(at(if index % 5 == 0 { 0.76 } else { 0.82 }));
                    ticks.line_to(at(1.));
                }
                if let Ok(path) = ticks.build() {
                    window.paint_path(path, color);
                }
            }
        },
    )
    .absolute()
    .size_full();
    let value = percent.map_or_else(|| "—".into(), |n| format!("{n}%"));
    column()
        .id("daily-progress")
        .role(Role::ProgressIndicator)
        .aria_label("Daily target")
        .aria_value(value.clone())
        .when_some(percent, |dial, _| {
            dial.aria_min_numeric_value(0.)
                .aria_max_numeric_value(100.)
                .aria_numeric_value(filled.into())
        })
        .relative()
        .size(px(diameter))
        .justify_center()
        .items_center()
        .child(dial)
        .child(
            div()
                .text_size(px(if value.len() > 4 {
                    18.
                } else {
                    diameter * 0.21
                }))
                .line_height(px(diameter * 0.25))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(fill)
                .child(value),
        )
        .child(muted(theme, "of target"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_uses_completed_minutes_and_keeps_time_over_target() {
        let before = Progress::new(Some(8.5 - 1. / 3600.), 8.5, false);
        assert_eq!(before.time, "08:29");
        assert_eq!(before.percent, Some(99));
        assert_eq!(before.note, "00:01 left today");
        assert!(!before.reached);

        let exact = Progress::new(Some(8.5), 8.5, false);
        assert_eq!(exact.percent, Some(100));
        assert_eq!(exact.note, "Target reached");
        assert!(exact.reached);

        let extra = Progress::new(Some(9.), 8., false);
        assert_eq!(extra.percent, Some(112));
        assert_eq!(extra.note, "01:00 over target");
    }

    #[test]
    fn unavailable_time_is_distinct_from_zero_and_stale_time_has_no_countdown() {
        let unknown = Progress::new(None, 8., false);
        assert_eq!(unknown.time, "—");
        assert_eq!(unknown.percent, None);
        let zero = Progress::new(Some(0.), 8., false);
        assert_eq!(zero.percent, Some(0));
        assert_eq!(zero.note, "08:00 left today");
        let stale = Progress::new(Some(7.), 8., true);
        assert_eq!(stale.time, "07:00");
        assert!(stale.note.contains("Refresh"));
    }

    #[test]
    fn avatar_uses_the_first_and_last_names() {
        assert_eq!(initials("   "), "");
        assert_eq!(initials("éva"), "É");
        assert_eq!(initials("Renée van Übel"), "RÜ");
    }
}

use super::*;
use serial::TestPort;
use std::sync::atomic::Ordering;

const TOKEN: u64 = 0x0123456789abcdef;
const ARM: &[u8] = b"WTERM_BTN\t3\t0123456789abcdef\tarm\n";
const CONFIRM: &[u8] = b"WTERM_BTN\t3\t0123456789abcdef\tconfirm\t1\n";

fn offer() -> Offer {
    Offer {
        attendance: Attendance {
            employee_id: 7,
            state: AttendanceState::CheckedOut,
            hours_today: 4.25,
            last_check_in: None,
            display_systray: true,
            device_tracking_enabled: false,
        },
        revision: 1,
        demo: false,
    }
}

fn board(port: &str, serial: &str) -> Board {
    Board {
        port: port.into(),
        product: None,
        id: Some(UsbId(ESPRESSIF, 123, serial.into(), Some(0))),
        likely: true,
    }
}

#[test]
fn frames_match_the_firmware_protocol() {
    let reading = || Reading {
        attendance: Some(offer().attendance),
        fresh: true,
        pc_in_use: Some(true),
        ..Reading::default()
    };
    assert_eq!(
        Snapshot::new(
            reading(),
            true,
            false,
            true,
            Some((AttendanceState::CheckedOut, 42))
        )
        .encode(TOKEN),
        b"WTERM_ODOO\t3\t0123456789abcdef\tlive\tok\tout\t255\t1\task-in\t42\tactive\n",
    );
    assert_eq!(
        Snapshot::new(
            reading(),
            true,
            true,
            true,
            Some((AttendanceState::CheckedOut, 42))
        )
        .encode(TOKEN),
        b"WTERM_ODOO\t3\t0123456789abcdef\tlive\tok\tout\t255\t0\tlocked\t0\tidle\n",
    );
    assert_eq!(
        Snapshot::new(Reading::default(), false, false, false, None).encode(TOKEN),
        b"WTERM_ODOO\t3\t0123456789abcdef\tlive\tunavailable\t-\t-\t0\tidle\t0\t-\n",
    );
    assert_eq!(
        Snapshot::new(
            Reading {
                demo: true,
                fresh: false,
                feedback: Some(Feedback::Unverified),
                ..reading()
            },
            false,
            false,
            true,
            None
        )
        .encode(TOKEN),
        b"WTERM_ODOO\t3\t0123456789abcdef\tmock\tstale\tout\t255\t0\tunverified\t0\tactive\n",
    );
}

#[test]
fn parser_bounds_button_frames_and_checks_the_session() {
    let mut input = ButtonInput::default();
    assert_eq!(input.read(&ARM[..14], TOKEN), Some(vec![]));
    assert_eq!(input.read(&ARM[14..], TOKEN), Some(vec![Press::Arm]));
    assert_eq!(input.read(CONFIRM, TOKEN + 1), Some(vec![]));
    let mut noise = vec![b'a'; 200];
    noise.push(b'\n');
    noise.extend_from_slice(b"WTERM_BTN\t3\t0123456789abcdef\tconfirm\t0\n");
    noise.extend_from_slice(b"WTERM_BTN\t3\t0123456789abcdef\tconfirm\t1\textra\n");
    noise.extend_from_slice(CONFIRM);
    assert_eq!(input.read(&noise, TOKEN), Some(vec![Press::Confirm(1)]));
    assert_eq!(input.read(&ARM.repeat(17), TOKEN), None);
    assert_eq!(input.read(ARM, TOKEN), Some(vec![]));
    assert_eq!(input.read(ARM, TOKEN), Some(vec![Press::Arm]));
}

#[test]
fn firmware_version_is_read_from_the_sketch_header() {
    assert_eq!(
        firmware_version("// FIRMWARE_VERSION\nstatic constexpr uint32_t FIRMWARE_VERSION = 42;\n"),
        42
    );
}

#[test]
fn firmware_reports_use_the_current_session_and_a_plain_version() {
    let mut input = ButtonInput::default();
    let first = b"WTERM_FW\t3\t0123456789abcdef\t";
    assert_eq!(input.read(first, TOKEN), Some(vec![]));
    assert_eq!(input.read(b"1\n", TOKEN), Some(vec![]));
    assert_eq!(input.firmware.take(), Some(1));
    for line in [
        "WTERM_FW\t3\t0123456789abcdef\t+1\n",
        "WTERM_FW\t3\t0123456789abcdef\t1\textra\n",
        "WTERM_FW\t3\t0123456789abcdef\t4294967296\n",
        "WTERM_FW\t3\t0123456789abcdee\t1\n",
        "WTERM_FW\t2\t0123456789abcdef\t1\n",
    ] {
        assert_eq!(input.read(line.as_bytes(), TOKEN), Some(vec![]));
        assert_eq!(input.firmware, None);
    }
}

#[test]
fn firmware_warning_uses_the_first_sent_frame_and_accepts_later_reports() {
    let now = Instant::now();
    let (mut display, port) = fake_display(now);
    let session = display.link.as_ref().unwrap().session.unwrap();
    let sent_at = now + FIRMWARE_WAIT;
    {
        let link = display.link.as_mut().unwrap();
        link.poll_presses(session, sent_at, || true);
        assert!(!link.firmware.outdated());
        link.send(
            Snapshot::new(Reading::default(), false, false, false, None),
            session,
            sent_at,
        );
    }
    port.events.send(Event::Sent).unwrap();
    display.poll_link(sent_at, |_| panic!("port already open"));
    display.link.as_mut().unwrap().poll_presses(
        session,
        sent_at + FIRMWARE_WAIT - Duration::from_millis(1),
        || true,
    );
    assert_eq!(display.status(), "Connected · COM4");
    display
        .link
        .as_mut()
        .unwrap()
        .poll_presses(session, sent_at + FIRMWARE_WAIT, || true);
    assert_eq!(display.status(), "Connected · COM4 · old firmware");
    assert!(display.messages().any(|message| message
        == "Disconnect, then run task odoo-display-flash PORT=COM4 from your wOdoo checkout."));
    for (version, outdated) in [
        (0, true),
        (FIRMWARE_VERSION, false),
        (FIRMWARE_VERSION + 1, false),
    ] {
        port.input.lock().unwrap().bytes =
            format!("WTERM_FW\t3\t{session:016x}\t{version}\n").into_bytes();
        display
            .link
            .as_mut()
            .unwrap()
            .poll_presses(session, sent_at + FIRMWARE_WAIT * 2, || false);
        assert_eq!(display.status().ends_with("old firmware"), outdated);
    }
}

#[test]
fn a_punch_requires_a_sent_prompt_and_consumes_it_once() {
    let now = Instant::now();
    let offer = Some(offer());
    let mut interaction = Interaction::default();
    let sent = 0;
    assert!(
        interaction
            .press(vec![Press::Arm, Press::Confirm(1)], offer, sent, now)
            .is_none()
    );
    assert_eq!(interaction.prompt.as_ref().unwrap().id, 1);
    assert!(
        interaction
            .press(
                vec![Press::Confirm(1), Press::Confirm(1), Press::Arm],
                offer,
                1,
                now
            )
            .is_some()
    );
    assert!(interaction.prompt.is_none());
    assert!(
        interaction
            .press(vec![Press::Confirm(1)], offer, 1, now)
            .is_none()
    );
}

#[test]
fn invalidated_prompts_cannot_be_confirmed() {
    let now = Instant::now();
    let current = offer();
    let changed_employee = Attendance {
        employee_id: 8,
        ..current.attendance
    };
    let changed_state = Attendance {
        state: AttendanceState::CheckedIn,
        ..current.attendance
    };
    let earlier_shift = Attendance {
        last_check_in: Some(chrono::Utc::now()),
        ..current.attendance
    };
    for (offer, at, press) in [
        (None, now, Press::Confirm(1)),
        (
            Some(Offer {
                revision: 2,
                ..current
            }),
            now,
            Press::Confirm(1),
        ),
        (
            Some(Offer {
                demo: true,
                ..current
            }),
            now,
            Press::Confirm(1),
        ),
        (
            Some(Offer {
                attendance: changed_employee,
                ..current
            }),
            now,
            Press::Confirm(1),
        ),
        (
            Some(Offer {
                attendance: changed_state,
                ..current
            }),
            now,
            Press::Confirm(1),
        ),
        (
            Some(Offer {
                attendance: earlier_shift,
                ..current
            }),
            now,
            Press::Confirm(1),
        ),
        (Some(current), now + PROMPT_TIMEOUT, Press::Confirm(1)),
        (Some(current), now, Press::Cancel(1)),
    ] {
        let mut interaction = Interaction::default();
        interaction.press(vec![Press::Arm], Some(current), 0, now);
        assert!(interaction.press(vec![press], offer, 1, at).is_none());
        assert!(interaction.prompt.is_none());
    }
}

fn fake_display(now: Instant) -> (Display, TestPort) {
    let first = board("COM4", "A");
    let mut display = Display {
        prefs: Preferences {
            enabled: true,
            device: first.id.clone(),
        },
        boards: vec![first],
        ..Display::default()
    };
    let (worker, port) = Worker::test_pair();
    display.poll_link(now, |_| Ok(worker));
    port.events.send(Event::Opened(None)).unwrap();
    display.poll_link(now, |_| panic!("port already open"));
    (display, port)
}

#[test]
fn lock_checks_discard_presses_and_partial_frames_until_unlock() {
    let now = Instant::now();
    let (mut display, port) = fake_display(now);
    let link = display.link.as_mut().unwrap();
    assert_eq!(
        link.poll_presses(TOKEN, now, || true),
        (false, Some(vec![]))
    );
    port.input.lock().unwrap().bytes.extend_from_slice(CONFIRM);
    assert_eq!(link.poll_presses(TOKEN, now, || false), (true, None));
    port.input
        .lock()
        .unwrap()
        .bytes
        .extend_from_slice(&ARM[..14]);
    assert_eq!(
        link.poll_presses(TOKEN, now + LOCK_CHECK_INTERVAL, || true),
        (false, None)
    );
    port.input
        .lock()
        .unwrap()
        .bytes
        .extend_from_slice(&ARM[14..]);
    assert_eq!(
        link.poll_presses(TOKEN, now + LOCK_CHECK_INTERVAL, || panic!()),
        (false, Some(vec![]))
    );
    port.input.lock().unwrap().bytes.extend_from_slice(ARM);
    assert_eq!(
        link.poll_presses(TOKEN, now + LOCK_CHECK_INTERVAL, || true),
        (false, Some(vec![Press::Arm]))
    );
}

#[test]
fn alarm_requires_five_seconds_and_resets_at_the_first_quiet_sample() {
    let now = Instant::now();
    let mut interaction = Interaction::default();
    assert!(!interaction.alarm(true, now));
    assert!(!interaction.alarm(true, now + Duration::from_secs(4)));
    assert!(interaction.alarm(true, now + Duration::from_secs(5)));
    assert!(!interaction.alarm(false, now + Duration::from_secs(6)));
    assert!(!interaction.alarm(true, now + Duration::from_secs(7)));
}

#[test]
fn writes_coalesce_and_heartbeat_without_replaying_old_readings() {
    let now = Instant::now();
    let (mut display, port) = fake_display(now);
    let idle = Snapshot::new(Reading::default(), false, false, false, None);
    let locked = Snapshot::new(Reading::default(), false, true, false, None);
    let link = display.link.as_mut().unwrap();
    link.send(idle, TOKEN, now);
    link.send(locked, TOKEN, now);
    assert_eq!(
        port.sent.try_recv().unwrap(),
        [&b"\n"[..], &idle.encode(TOKEN)].concat()
    );
    assert!(port.sent.try_recv().is_err());
    port.events.send(Event::Sent).unwrap();
    display.poll_link(now, |_| panic!("port already open"));
    let link = display.link.as_mut().unwrap();
    link.send(locked, TOKEN, now);
    assert_eq!(port.sent.try_recv().unwrap(), locked.encode(TOKEN));
    port.events.send(Event::Sent).unwrap();
    display.poll_link(now, |_| panic!("port already open"));
    let link = display.link.as_mut().unwrap();
    link.send(locked, TOKEN, now + HEARTBEAT - Duration::from_millis(1));
    assert!(port.sent.try_recv().is_err());
    link.send(locked, TOKEN, now + HEARTBEAT);
    assert_eq!(port.sent.try_recv().unwrap(), locked.encode(TOKEN));
}

#[test]
fn usb_identity_reconnects_on_a_new_port_after_the_old_handle_closes() {
    let now = Instant::now();
    let (mut display, old) = fake_display(now);
    let old_session = display.link.as_ref().unwrap().session;
    display.boards.push(board("COM8", "A"));
    display.poll_link(now, |_| panic!("duplicate IDs must not connect"));
    assert!(old.stop.load(Ordering::Acquire));
    assert!(display.status().starts_with("Releasing"));
    assert!(display.quick_board().is_none());
    display.boards.remove(0);
    display.poll_link(now, |_| panic!("the old worker has not closed"));
    old.events.send(Event::Closed(Ok(()))).unwrap();
    let (worker, port) = Worker::test_pair();
    display.poll_link(now, |name| {
        assert_eq!(name, "COM8");
        Ok(worker)
    });
    port.events.send(Event::Opened(None)).unwrap();
    display.poll_link(now, |_| panic!("port already open"));
    assert_ne!(display.link.as_ref().unwrap().session, old_session);
    assert_eq!(display.status(), "Connected · COM8");
    display.stop_link();
    assert!(port.stop.load(Ordering::Acquire));
}

#[test]
fn quick_connect_uses_the_remembered_board_or_the_only_esp_board() {
    let one = board("COM4", "A");
    let two = board("COM8", "B");
    let mut display = Display {
        boards: vec![one.clone(), two.clone()],
        ..Display::default()
    };
    assert!(display.quick_board().is_none());
    display.prefs.device = two.id;
    assert_eq!(display.quick_board().unwrap().port, "COM8");
    display.boards.pop();
    assert!(display.quick_board().is_none());
    display.prefs.device = None;
    assert_eq!(display.quick_board().unwrap().port, "COM4");
    display.boards[0].id = None;
    assert!(display.quick_board().is_none());
}

#[test]
fn preferences_keep_the_usb_identity_when_disabled() {
    let dir = tempfile::tempdir().unwrap();
    assert!(!Preferences::load(dir.path()).unwrap().enabled);
    let device = board("COM4", "A").id;
    for enabled in [true, false] {
        Preferences {
            enabled,
            device: device.clone(),
        }
        .save(dir.path())
        .unwrap();
        let loaded = Preferences::load(dir.path()).unwrap();
        assert_eq!(loaded.enabled, enabled);
        assert_eq!(loaded.device, device);
    }
    std::fs::write(dir.path().join(FILE), br#"{"enabled":true,"device":null}"#).unwrap();
    assert!(Preferences::load(dir.path()).is_err());
}

use super::*;
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver},
    },
    thread::{self, JoinHandle},
};

const ATTENDANCE: &str = "/hr_attendance/attendance_user_data";
const PUNCH: &str = "/hr_attendance/systray_check_in_out";
const DATASET: &str = "/web/dataset/call_kw";

enum Response {
    Json(Value),
    Lost,
    Wait(Receiver<()>, Value),
}

impl Response {
    fn result(result: Value) -> Self {
        Self::Json(json!({"jsonrpc": "2.0", "id": 1, "result": result}))
    }
}

struct Request {
    route: String,
    body: Value,
    cookies: String,
}

impl Request {
    fn parse(stream: &mut TcpStream) -> Self {
        let mut reader = BufReader::new(stream);
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        let route = line.split_whitespace().nth(1).unwrap().to_owned();
        let mut len = 0;
        let mut cookies = String::new();
        loop {
            line.clear();
            assert!(reader.read_line(&mut line).unwrap() > 0);
            if line == "\r\n" {
                break;
            }
            let (header, value) = line.split_once(':').unwrap();
            if header.eq_ignore_ascii_case("content-length") {
                len = value.trim().parse().unwrap();
            } else if header.eq_ignore_ascii_case("cookie") {
                cookies = value.trim().to_owned();
            }
        }
        let mut body = vec![0; len];
        reader.read_exact(&mut body).unwrap();
        Self {
            route,
            body: serde_json::from_slice(&body).unwrap(),
            cookies,
        }
    }
}

struct FakeOdoo {
    url: Url,
    requests: Receiver<Request>,
    stop: Arc<AtomicBool>,
    server: Option<JoinHandle<()>>,
}

impl FakeOdoo {
    fn new(responses: impl IntoIterator<Item = Response>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let url = Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_server = stop.clone();
        let (sender, requests) = mpsc::channel();
        let login = Response::result(json!({
            "uid": 3, "name": "Demo Employee", "user_context": {"tz": "Europe/Zurich"},
            "user_companies": {"current_company": 1, "allowed_companies": {"2": {"name": "Demo Company"}}}
        }));
        let mut responses: Vec<_> = std::iter::once(login).chain(responses).collect();
        responses.reverse();
        let server = thread::spawn(move || {
            while !stop_server.load(Ordering::Relaxed) {
                let (mut stream, _) = match listener.accept() {
                    Ok(connection) => connection,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(3));
                        continue;
                    }
                    Err(error) => panic!("Local fixture accept failed: {error}"),
                };
                stream.set_nonblocking(false).unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(3)))
                    .unwrap();
                sender.send(Request::parse(&mut stream)).unwrap();
                let body = match responses.pop() {
                    Some(Response::Json(value)) => value,
                    Some(Response::Wait(ready, value)) => {
                        ready.recv_timeout(Duration::from_secs(5)).unwrap();
                        value
                    }
                    Some(Response::Lost) => continue,
                    None => panic!("Unexpected Odoo request"),
                }
                .to_string();
                write!(stream, "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len()).unwrap();
            }
            assert!(responses.is_empty(), "Fixture responses were left unused");
        });
        Self {
            url,
            requests,
            stop,
            server: Some(server),
        }
    }

    fn session(&self) -> Session {
        let mut cookies: Vec<_> = [
            ("session_id", "fictional-session", "127.0.0.1"),
            ("cids", "2-1", "127.0.0.1"),
            ("session_id", "foreign-session", "example.invalid"),
            ("tracking", "unnecessary-cookie", "127.0.0.1"),
        ]
        .into_iter()
        .map(|(name, value, domain)| BrowserCookie {
            name: name.into(),
            value: value.into(),
            domain: domain.into(),
            path: "/".into(),
            secure: false,
            expires: -1.,
        })
        .collect();
        cookies.push(BrowserCookie {
            name: "session_id".into(),
            value: "path-session".into(),
            domain: "127.0.0.1".into(),
            path: "/other".into(),
            secure: false,
            expires: -1.,
        });
        let (session, identity) = Session::from_cookies(self.url.clone(), cookies).unwrap();
        let request = self.expect("/web/session/get_session_info");
        assert_eq!(identity.company, "Demo Company");
        assert!(request.cookies.contains("session_id=fictional-session"));
        assert!(!request.cookies.contains("foreign-session"));
        assert!(!request.cookies.contains("path-session"));
        assert!(!request.cookies.contains("tracking"));
        session
    }

    fn expect(&self, route: &str) -> Request {
        let request = self.requests.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(request.route, route);
        request
    }

    fn no_requests(&self) {
        assert!(self.requests.try_recv().is_err());
    }
}

impl Drop for FakeOdoo {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let result = self.server.take().unwrap().join();
        if !thread::panicking() {
            result.unwrap();
        }
    }
}

fn data(checked_in: bool) -> Value {
    json!({
        "id": 7,
        "attendance_state": if checked_in { "checked_in" } else { "checked_out" },
        "hours_today": 6.4,
        "last_check_in": "2026-06-05 07:00:00",
        "display_systray": true,
        "device_tracking_enabled": false,
    })
}

#[test]
fn check_in_and_check_out_each_send_one_toggle() {
    let server =
        FakeOdoo::new([false, false, true, true, false].map(|state| Response::result(data(state))));
    let session = server.session();
    let before = session.refresh().unwrap();
    server.expect(ATTENDANCE);
    let Punch::Recorded(clock_in) = session.punch(before, false).unwrap() else {
        panic!("Expected check-in")
    };
    assert_eq!(clock_in.state, AttendanceState::CheckedIn);
    server.expect(ATTENDANCE);
    assert_eq!(
        server.expect(PUNCH).body["params"],
        json!({"latitude": false, "longitude": false})
    );
    assert!(matches!(
        session.punch(clock_in, false).unwrap(),
        Punch::Recorded(Attendance {
            state: AttendanceState::CheckedOut,
            ..
        })
    ));
    server.expect(ATTENDANCE);
    server.expect(PUNCH);
    server.no_requests();
}

#[test]
fn changed_status_or_employee_cancels_confirmation() {
    let mut different_employee = data(false);
    different_employee["id"] = json!(8);
    let mut different_shift = data(false);
    different_shift["last_check_in"] = json!("2026-06-05 08:00:00");
    for changed in [data(true), different_employee, different_shift] {
        let server = FakeOdoo::new([Response::result(data(false)), Response::result(changed)]);
        let session = server.session();
        let expected = session.refresh().unwrap();
        assert!(matches!(
            session.punch(expected, false).unwrap(),
            Punch::ChangedElsewhere(_)
        ));
        server.expect(ATTENDANCE);
        server.expect(ATTENDANCE);
        server.no_requests();
    }
}

#[test]
fn gps_confirmation_and_odoo_web_attendance_setting_are_respected() {
    let mut tracking = data(false);
    tracking["device_tracking_enabled"] = json!(true);
    let mut disabled = tracking.clone();
    disabled["display_systray"] = json!(false);
    let server = FakeOdoo::new([
        Response::result(data(false)),
        Response::result(tracking),
        Response::result(disabled),
    ]);
    let session = server.session();
    let expected = session.refresh().unwrap();
    assert!(matches!(
        session.punch(expected, false).unwrap(),
        Punch::ConfirmWithoutGps(_)
    ));
    assert!(matches!(
        session.punch(expected, true).unwrap(),
        Punch::Disabled(_)
    ));
    for _ in 0..3 {
        server.expect(ATTENDANCE);
    }
    server.no_requests();
}

#[test]
fn a_board_punch_with_tracking_only_toggles_after_desktop_consent() {
    let mut tracking = data(false);
    tracking["device_tracking_enabled"] = json!(true);
    let server = FakeOdoo::new([
        Response::result(tracking.clone()),
        Response::result(tracking.clone()),
        Response::result(tracking),
        Response::result(data(true)),
    ]);
    let session = server.session();
    let expected = session.refresh().unwrap();
    server.expect(ATTENDANCE);
    let Punch::ConfirmWithoutGps(current) = session.punch(expected, false).unwrap() else {
        panic!("A board confirmation must not grant GPS consent");
    };
    server.expect(ATTENDANCE);
    server.no_requests();
    assert!(matches!(
        session.punch(current, true).unwrap(),
        Punch::Recorded(_)
    ));
    server.expect(ATTENDANCE);
    server.expect(PUNCH);
    server.no_requests();
}

#[test]
fn lost_punch_response_requires_a_successful_refresh() {
    let server = FakeOdoo::new([
        Response::result(data(false)),
        Response::result(data(false)),
        Response::Lost,
        Response::Lost,
        Response::result(data(true)),
    ]);
    let session = server.session();
    let before = session.refresh().unwrap();
    assert!(session.punch(before, false).is_err());
    assert!(
        session
            .punch(before, false)
            .is_err_and(|error| error.message.starts_with("Refresh"))
    );
    assert!(session.refresh().is_err());
    assert!(
        session
            .punch(before, false)
            .is_err_and(|error| error.message.starts_with("Refresh"))
    );
    assert_eq!(session.refresh().unwrap().state, AttendanceState::CheckedIn);
    for route in [ATTENDANCE, ATTENDANCE, PUNCH, ATTENDANCE, ATTENDANCE] {
        server.expect(route);
    }
    server.no_requests();
}

#[test]
fn simultaneous_punch_attempts_are_serialized_across_session_clones() {
    let (release, held) = mpsc::channel();
    let server = FakeOdoo::new([
        Response::result(data(false)),
        Response::result(data(false)),
        Response::Wait(held, json!({"result": data(true)})),
    ]);
    let session = server.session();
    let before = session.refresh().unwrap();
    server.expect(ATTENDANCE);
    let other = session.clone();
    let first = thread::spawn(move || other.punch(before, false));
    server.expect(ATTENDANCE);
    server.expect(PUNCH);
    let second = session.punch(before, false);
    release.send(()).unwrap();
    assert!(second.is_err_and(|error| error.message.contains("already in progress")));
    assert!(matches!(first.join().unwrap().unwrap(), Punch::Recorded(_)));
    server.no_requests();
}

#[test]
fn expired_session_and_invalid_attendance_have_distinct_errors() {
    let server = FakeOdoo::new([
        Response::Json(json!({"error": {"code": 100}})),
        Response::result(json!({})),
    ]);
    let session = server.session();
    assert!(session.refresh().is_err_and(|error| error.expired));
    assert!(
        session
            .refresh()
            .is_err_and(|error| !error.expired && error.message.contains("No employee"))
    );
    server.expect(ATTENDANCE);
    server.expect(ATTENDANCE);
}

#[test]
fn remaining_balance_uses_employee_midnight_and_signed_compensable_totals() {
    for (time, today, unfinished, expected) in [
        ("2026-06-05T21:59:59Z", "2026-06-05", -3.0, 1.0),
        ("2026-06-05T22:00:00Z", "2026-06-06", 1.5, -3.5),
    ] {
        let server = FakeOdoo::new([
            Response::result(json!({"7": {"unspent_compensable_overtime": -2.0}})),
            Response::result(json!([{"id": 7, "tz": "Europe/Zurich"}])),
            Response::result(json!([{"manual_duration": unfinished}])),
        ]);
        let session = server.session();
        let now = time.parse().unwrap();
        assert_eq!(session.balance_at(7, now).unwrap(), expected);
        let summary = server.expect(DATASET).body;
        assert_eq!(summary["params"]["method"], "get_overtime_data_by_employee");
        assert_eq!(summary["params"]["args"], json!([[7]]));
        assert_eq!(
            summary["params"]["kwargs"]["context"]["allowed_company_ids"],
            json!([2])
        );
        assert_eq!(
            server.expect(DATASET).body["params"]["model"],
            "hr.employee.public"
        );
        let lines = server.expect(DATASET).body;
        assert_eq!(
            lines["params"]["kwargs"]["domain"],
            json!([
                ["employee_id", "=", 7],
                ["date", ">=", today],
                ["compensable_as_leave", "=", true],
                ["status", "=", "approved"]
            ])
        );
    }
}

#[test]
fn missing_or_unreadable_balance_is_not_zero() {
    let server = FakeOdoo::new([
        Response::result(json!({"7": {"unspent_compensable_overtime": 0}})),
        Response::result(json!([{"id": 7, "tz": "Europe/Zurich"}])),
        Response::result(json!([{"manual_duration": false}])),
    ]);
    let session = server.session();
    assert!(session.remaining_balance(7).is_err());
    for _ in 0..3 {
        server.expect(DATASET);
    }
}

#[test]
fn accepts_root_hosted_https_only() {
    assert_eq!(
        server_url("  https://example.invalid/odoo?lang=en#tab ")
            .unwrap()
            .as_str(),
        "https://example.invalid/"
    );
    for input in [
        "http://example.invalid",
        "https://alice:pass@example.invalid",
        "https://example.invalid/subpath",
    ] {
        assert!(server_url(input).is_err());
    }
}

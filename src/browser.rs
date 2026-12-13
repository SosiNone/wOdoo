// The browser session belongs exclusively to wOdoo's dedicated Edge profile.
use crate::{
    ConnectionTarget, Identity,
    api::{BrowserCookie, Failure, Result, Session},
    settings::local_data,
};
use reqwest::{Url, blocking::Client};
use serde_json::{Value, json};
use std::{
    fs::{self, File, OpenOptions},
    net::{Ipv4Addr, SocketAddr, TcpStream},
    os::windows::{
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
        process::CommandExt,
    },
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};
use tungstenite::{Message, WebSocket};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_BASIC_ACCOUNTING_INFORMATION, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectBasicAccountingInformation, JobObjectExtendedLimitInformation,
    QueryInformationJobObject, SetInformationJobObject,
};
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

pub fn login(target: &ConnectionTarget, cancel: &AtomicBool) -> Result<(Session, Identity)> {
    if cancel.load(Ordering::Relaxed) {
        return Err(Failure::new("Odoo sign-in cancelled."));
    }
    let base = local_data().ok_or(Failure::new("Could not locate Windows application data."))?;
    let profile = base.join(if target.allow_punches {
        "staging-edge-profile"
    } else {
        "edge-profile"
    });
    login_with_profile(&target.url, &profile, cancel, false, target.allow_punches)
}
fn edge_path() -> Result<PathBuf> {
    for variable in ["ProgramFiles(x86)", "ProgramFiles", "LOCALAPPDATA"] {
        if let Some(base) = std::env::var_os(variable) {
            let candidate = PathBuf::from(base).join("Microsoft/Edge/Application/msedge.exe");
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }
    Err(Failure::new(
        "Microsoft Edge is required for Odoo sign-in. Install Edge, then try again.",
    ))
}

struct BrowserJob(OwnedHandle);

impl BrowserJob {
    fn attach(child: &Child) -> std::io::Result<Self> {
        // Edge may outlive its launcher. A private job tracks and closes the whole tree.
        let job = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        if job.is_null() {
            return Err(std::io::Error::last_os_error());
        }
        // SAFETY: CreateJobObjectW returned a new handle that this instance owns.
        let job = Self(unsafe { OwnedHandle::from_raw_handle(job) });
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: The job and process handles are live and the buffer matches the information class.
        let assigned = unsafe {
            SetInformationJobObject(
                job.0.as_raw_handle(),
                JobObjectExtendedLimitInformation,
                (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                size_of_val(&limits) as u32,
            ) != 0
                && AssignProcessToJobObject(job.0.as_raw_handle(), child.as_raw_handle()) != 0
        };
        if !assigned {
            return Err(std::io::Error::last_os_error());
        }
        Ok(job)
    }

    fn is_running(&mut self) -> bool {
        let mut info = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
        // SAFETY: The job owns a live handle and the output is a writable buffer of the expected size.
        let result = unsafe {
            QueryInformationJobObject(
                self.0.as_raw_handle(),
                JobObjectBasicAccountingInformation,
                (&mut info as *mut JOBOBJECT_BASIC_ACCOUNTING_INFORMATION).cast(),
                size_of_val(&info) as u32,
                std::ptr::null_mut(),
            )
        };
        result == 0 || info.ActiveProcesses != 0
    }
}

struct Browser {
    child: Child,
    tree: Option<BrowserJob>,
    port_file: PathBuf,
    _lock: File,
    socket: Option<WebSocket<TcpStream>>,
}

impl Drop for Browser {
    fn drop(&mut self) {
        // Cancellation may arrive as Edge starts, before the login loop attaches.
        let attach_until = Instant::now() + Duration::from_secs(2);
        while self.socket.is_none() && Instant::now() < attach_until {
            if let Some((port, path)) = debug_endpoint(&self.port_file) {
                self.socket = connect(&format!("ws://127.0.0.1:{port}{path}"), port).ok();
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        if let Some(socket) = &mut self.socket {
            let _ = socket.send(Message::Text(
                json!({"id":999999,"method":"Browser.close"})
                    .to_string()
                    .into(),
            ));
        }
        let until = Instant::now() + Duration::from_secs(2);
        while Instant::now() < until {
            let debugging_open = self
                .socket
                .as_mut()
                .is_some_and(|socket| match socket.read() {
                    Ok(Message::Close(_))
                    | Err(
                        tungstenite::Error::ConnectionClosed | tungstenite::Error::AlreadyClosed,
                    ) => false,
                    Err(tungstenite::Error::Io(error)) => matches!(
                        error.kind(),
                        std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
                    ),
                    Err(_) => false,
                    _ => true,
                });
            if !debugging_open && !self.tree.as_mut().is_some_and(|tree| tree.is_running()) {
                return;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        drop(self.tree.take());
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn login_with_profile(
    server: &Url,
    profile: &Path,
    cancel: &AtomicBool,
    headless: bool,
    allow_punches: bool,
) -> Result<(Session, Identity)> {
    let edge = edge_path()?;
    fs::create_dir_all(profile)
        .map_err(|_| Failure::new("Could not create the dedicated Odoo browser profile."))?;
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(profile.join("wodoo.lock"))
        .map_err(|_| Failure::new("Could not lock the Odoo browser profile."))?;
    lock.try_lock().map_err(|_| {
        Failure::new(
            "Another wOdoo window is using the Odoo sign-in profile. Close its login window first.",
        )
    })?;
    let port_file = profile.join("DevToolsActivePort");
    if port_file.exists() {
        fs::remove_file(&port_file)
            .map_err(|_| Failure::new("Could not reset the Odoo browser connection file."))?;
    }
    let mut launch = Command::new(edge);
    let mut profile_arg = std::ffi::OsString::from("--user-data-dir=");
    profile_arg.push(profile);
    launch.arg(profile_arg).creation_flags(CREATE_NO_WINDOW);
    if headless {
        launch.arg("--headless=new");
    }
    let child = launch
        .args([
            "--remote-debugging-port=0",
            "--remote-debugging-address=127.0.0.1",
            "--no-first-run",
            "--no-default-browser-check",
            "--disable-background-mode",
            "--new-window",
        ])
        .arg(server.join("/odoo").unwrap().as_str())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| Failure::new("Could not open Microsoft Edge for Odoo sign-in."))?;
    let mut browser = Browser {
        child,
        tree: None,
        port_file: port_file.clone(),
        _lock: lock,
        socket: None,
    };

    browser.tree = Some(BrowserJob::attach(&browser.child).map_err(|_| {
        Failure::new("Could not manage the dedicated Edge process. Sign-in stopped.")
    })?);
    let http = Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(1))
        .build()
        .map_err(|_| Failure::new("Could not initialize the local Edge connection."))?;
    let started = Instant::now();
    let mut port = None;
    let mut request_id = 0u64;
    while started.elapsed() < Duration::from_secs(300) {
        if cancel.load(Ordering::Relaxed) {
            return Err(Failure::new("Odoo sign-in cancelled."));
        }
        // Edge's launcher can exit successfully while its browser child remains.
        if !browser.tree.as_mut().is_some_and(|tree| tree.is_running())
            || browser
                .child
                .try_wait()
                .ok()
                .flatten()
                .is_some_and(|status| !status.success())
        {
            return Err(Failure::new(
                "Odoo sign-in window was closed. Try signing in again.",
            ));
        }
        if port.is_none() {
            port = fs::read_to_string(&port_file)
                .ok()
                .and_then(|value| value.lines().next()?.parse::<u16>().ok())
                .filter(|p| *p != 0);
            if port.is_none() && started.elapsed() > Duration::from_secs(20) {
                return Err(Failure::new(
                    "Edge's local connection is unavailable. Your organization may block remote debugging.",
                ));
            }
        }
        if let Some(port) = port {
            if browser.socket.is_none()
                && let Some((_, path)) = debug_endpoint(&port_file)
            {
                browser.socket = Some(connect(&format!("ws://127.0.0.1:{port}{path}"), port)?);
            }
            let targets = http
                .get(format!("http://127.0.0.1:{port}/json/list"))
                .send()
                .ok()
                .and_then(|response| response.json::<Value>().ok());
            let target = targets
                .as_ref()
                .and_then(Value::as_array)
                .and_then(|targets| {
                    targets.iter().find(|target| {
                        target.get("type").and_then(Value::as_str) == Some("page")
                            && target
                                .get("url")
                                .and_then(Value::as_str)
                                .and_then(|url| Url::parse(url).ok())
                                .is_some_and(|url| url.origin() == server.origin())
                    })
                });
            if let Some(target) = target
                && let Some(ws_url) = target.get("webSocketDebuggerUrl").and_then(Value::as_str)
            {
                let mut socket = connect(ws_url, port)?;
                request_id += 1;
                let result = command(
                    &mut socket,
                    request_id,
                    "Network.getCookies",
                    json!({"urls":[server.as_str()]}),
                    cancel,
                );
                if let Ok(result) = result {
                    let cookies: Vec<BrowserCookie> = serde_json::from_value(
                        result.get("cookies").cloned().unwrap_or(Value::Null),
                    )
                    .map_err(|_| Failure::new("Edge returned unsupported Odoo cookie data."))?;
                    match Session::from_cookies(server.clone(), cookies, allow_punches) {
                        Ok(session) => return Ok(session),
                        Err(error) if error.expired => {}
                        Err(error) => return Err(error),
                    }
                }
                // Reacquire the Odoo page target on each pass: OAuth may replace it.
            }
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    Err(Failure::new(
        "Odoo sign-in timed out. Try signing in again.",
    ))
}

fn debug_endpoint(path: &Path) -> Option<(u16, String)> {
    let text = fs::read_to_string(path).ok()?;
    let mut lines = text.lines();
    let port = lines
        .next()?
        .parse::<u16>()
        .ok()
        .filter(|port| *port != 0)?;
    let path = lines.next()?.to_owned();
    path.starts_with("/devtools/browser/")
        .then_some((port, path))
}

fn connect(ws_url: &str, port: u16) -> Result<WebSocket<TcpStream>> {
    let url = Url::parse(ws_url)
        .map_err(|_| Failure::new("Edge returned an invalid local connection URL."))?;
    if url.scheme() != "ws"
        || !matches!(url.host_str(), Some("127.0.0.1" | "localhost"))
        || url.port() != Some(port)
    {
        return Err(Failure::new(
            "Edge returned a non-local debugging connection. Sign-in stopped.",
        ));
    }
    let stream = TcpStream::connect_timeout(
        &SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
        Duration::from_secs(2),
    )
    .map_err(|_| Failure::new("Could not connect to the dedicated Edge sign-in window."))?;
    stream
        .set_read_timeout(Some(Duration::from_millis(500)))
        .map_err(|_| Failure::new("Could not set the Edge connection timeout."))?;
    stream
        .set_write_timeout(Some(Duration::from_secs(2)))
        .map_err(|_| Failure::new("Could not set the Edge connection timeout."))?;
    tungstenite::client(ws_url, stream)
        .map(|(socket, _)| socket)
        .map_err(|_| {
            Failure::new(
                "Edge refused the local connection. Check your organization's browser policy.",
            )
        })
}

fn command(
    socket: &mut WebSocket<TcpStream>,
    id: u64,
    method: &str,
    params: Value,
    cancel: &AtomicBool,
) -> Result<Value> {
    socket
        .send(Message::Text(
            json!({"id":id,"method":method,"params":params})
                .to_string()
                .into(),
        ))
        .map_err(|_| Failure::new("The Edge sign-in connection closed."))?;
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(3) && !cancel.load(Ordering::Relaxed) {
        match socket.read() {
            Ok(Message::Text(text)) => {
                let value: Value = serde_json::from_str(&text)
                    .map_err(|_| Failure::new("Edge returned an invalid protocol response."))?;
                if value.get("id").and_then(Value::as_u64) == Some(id) {
                    return value.get("result").cloned().ok_or(Failure::new(
                        "Edge denied access to the Odoo sign-in session.",
                    ));
                }
            }
            Ok(_) => {}
            Err(tungstenite::Error::Io(error))
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            Err(_) => return Err(Failure::new("The Edge sign-in connection closed.")),
        }
    }
    Err(Failure::new(
        "The Edge sign-in connection timed out or was cancelled.",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{Read, Write},
        net::TcpListener,
        sync::Arc,
        thread,
    };

    #[test]
    #[ignore = "uses isolated headless Edge and a fake local Odoo server; no work account"]
    fn windows_odoo_browser_handoff_and_remembered_session() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let server = Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        let remembered = Arc::new(AtomicBool::new(false));
        let observed = Arc::clone(&remembered);
        let authenticated = Arc::new(AtomicBool::new(true));
        let auth = Arc::clone(&authenticated);
        let http = thread::spawn(move || {
            while !stopped.load(Ordering::Relaxed) {
                let Ok((mut stream, _)) = listener.accept() else {
                    thread::sleep(Duration::from_millis(10));
                    continue;
                };
                stream.set_nonblocking(false).unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(2)))
                    .unwrap();
                let mut request = Vec::new();
                loop {
                    let mut bytes = [0; 2048];
                    match stream.read(&mut bytes) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => request.extend_from_slice(&bytes[..n]),
                    }
                    if request.windows(4).any(|bytes| bytes == b"\r\n\r\n") {
                        break;
                    }
                }
                let request = String::from_utf8_lossy(&request);
                if request.starts_with("GET /odoo")
                    && request.contains("session_id=wodoo-browser-test")
                {
                    observed.store(true, Ordering::Relaxed);
                }
                let (kind, body) = if request.starts_with("POST /web/session/get_session_info") {
                    assert!(request.contains("session_id=wodoo-browser-test"));
                    (
                        "application/json",
                        json!({"jsonrpc":"2.0","result":{"uid":if auth.load(Ordering::Relaxed) { json!(7) } else { json!(false) },"name":"Browser fixture"}})
                            .to_string(),
                    )
                } else {
                    (
                        "text/html",
                        "<!doctype html><title>Odoo test fixture</title>Local fake sign-in".into(),
                    )
                };
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nSet-Cookie: session_id=wodoo-browser-test; Path=/; Max-Age=3600; HttpOnly; SameSite=Lax\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        let fixture = tempfile::Builder::new()
            .prefix("wodoo-edge-")
            .tempdir()
            .unwrap();
        let profile = fixture.path();
        let cancel = AtomicBool::new(false);
        let check = || {
            let result = login_with_profile(&server, profile, &cancel, true, false);
            assert!(
                result.is_ok(),
                "{}",
                result.err().map_or("", |error| error.message)
            );
            let port: u16 = fs::read_to_string(profile.join("DevToolsActivePort"))
                .unwrap()
                .lines()
                .next()
                .unwrap()
                .parse()
                .unwrap();
            assert!(
                TcpStream::connect((Ipv4Addr::LOCALHOST, port)).is_err(),
                "Debugging endpoint must close after login"
            );
        };
        check();
        check();
        assert!(
            remembered.load(Ordering::Relaxed),
            "The dedicated browser profile must remember the fake session"
        );
        authenticated.store(false, Ordering::Relaxed);
        let cancel_profile = profile.join("cancel-fixture");
        let cancelled = Arc::new(AtomicBool::new(false));
        let trigger = Arc::clone(&cancelled);
        let port_file = cancel_profile.join("DevToolsActivePort");
        let canceller = thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(15);
            while !port_file.exists() && Instant::now() < deadline {
                thread::sleep(Duration::from_millis(20));
            }
            trigger.store(true, Ordering::Relaxed);
        });
        let result = login_with_profile(&server, &cancel_profile, &cancelled, true, false);
        assert!(result.is_err_and(|error| error.message.contains("cancelled")));
        canceller.join().unwrap();
        let port: u16 = fs::read_to_string(cancel_profile.join("DevToolsActivePort"))
            .unwrap()
            .lines()
            .next()
            .unwrap()
            .parse()
            .unwrap();
        assert!(
            TcpStream::connect((Ipv4Addr::LOCALHOST, port)).is_err(),
            "Cancelling login must close the debugging endpoint"
        );
        stop.store(true, Ordering::Relaxed);
        http.join().unwrap();
        fixture.close().unwrap();
    }
}

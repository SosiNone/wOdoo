use crate::{Attendance, AttendanceState, Identity, Punch};
use chrono::{DateTime, NaiveDateTime, Utc};
use chrono_tz::Tz;
use reqwest::{Url, blocking::Client, cookie::Jar};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};
#[derive(Clone, Copy, Debug)]
pub struct Failure {
    pub message: &'static str,
    pub expired: bool,
}

impl Failure {
    pub fn new(message: &'static str) -> Self {
        Self {
            message,
            expired: false,
        }
    }
    fn expired() -> Self {
        Self {
            message: "Odoo session expired. Sign in again.",
            expired: true,
        }
    }
}

pub(super) type Result<T> = std::result::Result<T, Failure>;

/// Gives a slow connection time to answer. Refreshes start 30 s apart and a reading
/// counts as current for 65 s, so a refresh that lands within this keeps it current.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
/// Covers the TCP and TLS handshakes, with room to resend a lost packet.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);

pub(super) fn server_url(input: &str) -> Result<Url> {
    let mut url =
        Url::parse(input.trim()).map_err(|_| Failure::new("Enter your Odoo HTTPS URL."))?;
    if url.scheme() != "https"
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(Failure::new(
            "Use an HTTPS URL without embedded credentials.",
        ));
    }
    // A pasted /odoo or /web screen URL identifies the same root-hosted instance.
    if !matches!(url.path(), "" | "/" | "/web" | "/web/" | "/odoo" | "/odoo/") {
        return Err(Failure::new(
            "Enter the Odoo server root URL, such as https://odoo.example.com.",
        ));
    }
    url.set_path("/");
    url.set_query(None);
    url.set_fragment(None);
    Ok(url)
}

#[derive(Deserialize)]
pub(super) struct BrowserCookie {
    pub name: String,
    pub value: String,
    pub domain: String,
    #[serde(default = "root_path")]
    pub path: String,
    #[serde(default)]
    pub secure: bool,
    #[serde(default)]
    pub expires: f64,
}
fn root_path() -> String {
    "/".into()
}

pub(super) fn cookie_applies(cookie: &BrowserCookie, server: &Url) -> bool {
    let Some(host) = server.host_str() else {
        return false;
    };
    let domain = cookie.domain.trim_start_matches('.');
    let domain_match = host.eq_ignore_ascii_case(domain)
        || (cookie.domain.starts_with('.')
            && host
                .to_ascii_lowercase()
                .ends_with(&format!(".{}", domain.to_ascii_lowercase())));
    domain_match
        && cookie.path == "/"
        && (!cookie.secure || server.scheme() == "https")
        && (cookie.expires <= 0.0 || cookie.expires > Utc::now().timestamp() as f64)
        && !cookie.name.is_empty()
        && cookie
            .name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
        && cookie
            .value
            .bytes()
            .all(|b| (0x21..=0x7e).contains(&b) && !b";\"\\,".contains(&b))
}

#[derive(Clone)]
pub struct Session {
    client: Client,
    server: Url,
    context: Value,
    allow_punches: bool,
    verified_attendance: Arc<Mutex<Option<Attendance>>>,
}

impl Session {
    pub(crate) fn from_cookies(
        server: Url,
        cookies: Vec<BrowserCookie>,
        allow_punches: bool,
    ) -> Result<(Self, Identity)> {
        let jar = Arc::new(Jar::default());
        let mut company_id = None;
        let mut has_session = false;
        for cookie in cookies
            .iter()
            .filter(|cookie| cookie_applies(cookie, &server))
        {
            if !matches!(cookie.name.as_str(), "session_id" | "cids" | "tz") {
                continue;
            }
            if cookie.name == "session_id" {
                has_session = true;
            }
            if cookie.name == "cids" {
                company_id = cookie
                    .value
                    .split('-')
                    .next()
                    .and_then(|id| id.parse::<u64>().ok());
            }
            // Host-only imports cannot leak Odoo cookies to another subdomain.
            jar.add_cookie_str(
                &format!(
                    "{}={}; Path=/; {}",
                    cookie.name,
                    cookie.value,
                    if cookie.secure { "Secure" } else { "" }
                ),
                &server,
            );
        }
        if !has_session {
            return Err(Failure::expired());
        }
        let client = Client::builder()
            .cookie_provider(jar)
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(REQUEST_TIMEOUT)
            .user_agent(concat!("wOdoo/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|_| Failure::new("Could not initialize Odoo HTTPS client."))?;
        let mut session = Self {
            client,
            server,
            context: json!({}),
            allow_punches,
            verified_attendance: Arc::new(Mutex::new(None)),
        };
        let info = session.rpc("/web/session/get_session_info", json!({}))?;
        let identity = identity(&info, company_id)?;
        session.context = info
            .get("user_context")
            .filter(|value| value.is_object())
            .cloned()
            .unwrap_or(json!({}));
        if let Some(company_id) = company_id.or_else(|| {
            info.pointer("/user_companies/current_company")
                .and_then(Value::as_u64)
        }) {
            session.context["allowed_company_ids"] = json!([company_id]);
        }
        Ok((session, identity))
    }

    fn rpc(&self, path: &str, params: Value) -> Result<Value> {
        let response = self.client.post(self.server.join(path).unwrap())
            .timeout(REQUEST_TIMEOUT)
            .json(&json!({"jsonrpc":"2.0", "method":"call", "id":1, "params":params}))
            .send().map_err(|_| Failure::new("Odoo request timed out or lost connection. Refresh to verify attendance before another action."))?;
        let status = response.status();
        match status.as_u16() {
            401 => return Err(Failure::expired()),
            403 => {
                return Err(Failure::new(
                    "Odoo denied access (403). Check your permissions or contact your Odoo administrator.",
                ));
            }
            404 => {
                return Err(Failure::new(
                    "The Odoo attendance endpoint is unavailable. wOdoo requires standard Odoo 19 Attendances.",
                ));
            }
            _ if status.is_redirection() => return Err(Failure::expired()),
            _ if !status.is_success() => {
                return Err(Failure::new(
                    "Odoo returned an HTTP error. Refresh before trying again.",
                ));
            }
            _ => {}
        }
        // Bound data before parsing; never surface raw authentication/error payloads.
        use std::io::Read;
        let mut body = Vec::new();
        response
            .take(1024 * 1024 + 1)
            .read_to_end(&mut body)
            .map_err(|_| {
                Failure::new("Odoo response was interrupted. Refresh to verify attendance.")
            })?;
        if body.len() > 1024 * 1024 {
            return Err(Failure::new(
                "Odoo returned an unexpectedly large response.",
            ));
        }
        let data: Value = serde_json::from_slice(&body).map_err(|_| {
            Failure::new("Odoo returned an invalid response. Sign in again if the session expired.")
        })?;
        rpc_result(data)
    }

    pub fn refresh(&self) -> Result<Attendance> {
        let mut verified = self
            .verified_attendance
            .lock()
            .map_err(|_| Failure::new("Reconnect to Odoo to verify attendance."))?;
        *verified = None;
        let current = self.read_attendance()?;
        *verified = Some(current);
        Ok(current)
    }

    fn read_attendance(&self) -> Result<Attendance> {
        attendance(self.rpc("/hr_attendance/attendance_user_data", json!({}))?)
    }

    pub fn punch(&self, expected: Attendance, allow_without_gps: bool) -> Result<Punch> {
        if !self.allow_punches {
            return Err(Failure::new("This connection is read-only."));
        }
        let mut verified = self
            .verified_attendance
            .try_lock()
            .map_err(|_| Failure::new("An attendance request is already in progress."))?;
        if verified.is_none() {
            return Err(Failure::new(
                "Refresh to verify attendance before trying again.",
            ));
        }
        *verified = None;
        let current = self.read_attendance()?;
        *verified = Some(current);
        if !current.same_shift(&expected) {
            return Ok(Punch::ChangedElsewhere(current));
        }
        if !current.display_systray {
            return Ok(Punch::Disabled(current));
        }
        if current.device_tracking_enabled && !allow_without_gps {
            return Ok(Punch::ConfirmWithoutGps(current));
        }
        // Odoo toggles the current state. A lost response invalidates this session's reading.
        *verified = None;
        let recorded = attendance(self.rpc(
            "/hr_attendance/systray_check_in_out",
            json!({"latitude": false, "longitude": false}),
        )?)?;
        if recorded.employee_id != expected.employee_id || recorded.state == expected.state {
            return Err(Failure::new(
                "Could not verify the change. Refresh your Odoo status.",
            ));
        }
        *verified = Some(recorded);
        Ok(Punch::Recorded(recorded))
    }

    pub fn remaining_balance(&self, employee_id: u64) -> Result<f64> {
        self.balance_at(employee_id, Utc::now())
    }

    fn balance_at(&self, employee_id: u64, now: DateTime<Utc>) -> Result<f64> {
        let summary = self.dataset(
            "hr.employee",
            "get_overtime_data_by_employee",
            json!([[employee_id]]),
            json!({}),
        )?;
        let total = summary
            .get(employee_id.to_string())
            .and_then(|row| row.get("unspent_compensable_overtime"))
            .and_then(Value::as_f64)
            .filter(|hours| plausible(*hours))
            .ok_or(BALANCE_UNAVAILABLE)?;
        let today = now
            .with_timezone(&self.employee_timezone(employee_id)?)
            .date_naive();
        let unfinished = self.dataset(
            "hr.attendance.overtime.line",
            "search_read",
            json!([]),
            json!({
                "domain": [
                    ["employee_id", "=", employee_id],
                    ["date", ">=", today.to_string()],
                    ["compensable_as_leave", "=", true],
                    ["status", "=", "approved"]
                ],
                "fields": ["manual_duration"],
                "limit": BALANCE_ROW_LIMIT,
            }),
        )?;
        let rows = unfinished
            .as_array()
            .filter(|rows| rows.len() < BALANCE_ROW_LIMIT)
            .ok_or(BALANCE_UNAVAILABLE)?;
        let excluded: f64 = rows
            .iter()
            .map(|row| row.get("manual_duration")?.as_f64())
            .sum::<Option<_>>()
            .ok_or(BALANCE_UNAVAILABLE)?;
        let hours = ((total - excluded) * 3600.0).round() / 3600.0;
        plausible(hours).then_some(hours).ok_or(BALANCE_UNAVAILABLE)
    }

    fn employee_timezone(&self, employee_id: u64) -> Result<Tz> {
        let employee = self.record(
            "hr.employee.public",
            employee_id,
            &["tz", "resource_calendar_id"],
        )?;
        if let Some(tz) = employee.get("tz").and_then(Value::as_str) {
            return tz.parse().map_err(|_| BALANCE_UNAVAILABLE);
        }
        let calendar_id = employee
            .pointer("/resource_calendar_id/0")
            .and_then(Value::as_u64)
            .filter(|id| *id > 0)
            .ok_or(BALANCE_UNAVAILABLE)?;
        let calendar = self.record("resource.calendar", calendar_id, &["tz"])?;
        calendar
            .get("tz")
            .and_then(Value::as_str)
            .and_then(|tz| tz.parse().ok())
            .ok_or(BALANCE_UNAVAILABLE)
    }

    fn record(&self, model: &str, id: u64, fields: &[&str]) -> Result<Value> {
        let reply = self.dataset(model, "read", json!([[id]]), json!({"fields": fields}))?;
        let rows = reply.as_array().ok_or(BALANCE_UNAVAILABLE)?;
        match rows.as_slice() {
            [row] if row.get("id").and_then(Value::as_u64) == Some(id) => Ok(row.clone()),
            _ => Err(BALANCE_UNAVAILABLE),
        }
    }

    fn dataset(&self, model: &str, method: &str, args: Value, mut kwargs: Value) -> Result<Value> {
        kwargs["context"] = self.context.clone();
        self.rpc(
            "/web/dataset/call_kw",
            json!({"model": model, "method": method, "args": args, "kwargs": kwargs}),
        )
    }
}

const BALANCE_ROW_LIMIT: usize = 1000;
const BALANCE_UNAVAILABLE: Failure = Failure {
    message: "Odoo extra-hours balance is unavailable for this account.",
    expired: false,
};

fn plausible(hours: f64) -> bool {
    hours.is_finite() && hours.abs() < i64::MAX as f64 / 60.0
}

fn rpc_result(data: Value) -> Result<Value> {
    if let Some(error) = data.get("error").filter(|error| !error.is_null()) {
        let name = error
            .pointer("/data/name")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if error.get("code").and_then(Value::as_i64) == Some(100)
            || name.ends_with("SessionExpiredException")
        {
            return Err(Failure::expired());
        }
        if name.ends_with("AccessError") || name.ends_with("AccessDenied") {
            return Err(Failure::new(
                "Odoo denied this operation. Check attendance permissions with your administrator.",
            ));
        }
        return Err(Failure::new(
            "Odoo could not complete this operation. Refresh and check the browser client.",
        ));
    }
    data.get("result")
        .cloned()
        .ok_or(Failure::new("Odoo returned an unsupported RPC response."))
}

#[cfg(test)]
mod tests;

fn identity(info: &Value, company_id: Option<u64>) -> Result<Identity> {
    if info
        .get("uid")
        .and_then(Value::as_u64)
        .is_none_or(|uid| uid == 0)
    {
        return Err(Failure::expired());
    }
    let company_id = company_id.or_else(|| {
        info.pointer("/user_companies/current_company")
            .and_then(Value::as_u64)
    });
    let company = company_id
        .and_then(|id| info.pointer(&format!("/user_companies/allowed_companies/{id}/name")))
        .and_then(Value::as_str)
        .or_else(|| info.pointer("/company_id/1").and_then(Value::as_str))
        .unwrap_or("Current Odoo company");
    Ok(Identity {
        name: info
            .get("name")
            .or_else(|| info.get("username"))
            .and_then(Value::as_str)
            .unwrap_or("Odoo user")
            .into(),
        company: company.into(),
    })
}

fn attendance(value: Value) -> Result<Attendance> {
    #[derive(Deserialize)]
    struct Raw {
        id: u64,
        attendance_state: AttendanceState,
        hours_today: f64,
        last_check_in: Value,
        display_systray: bool,
        #[serde(default)]
        device_tracking_enabled: bool,
    }
    if value.as_object().is_some_and(|object| object.is_empty()) {
        return Err(Failure::new(
            "No employee is linked to your account in the active Odoo company.",
        ));
    }
    let raw: Raw = serde_json::from_value(value)
        .map_err(|_| Failure::new("Odoo returned unsupported attendance data."))?;
    if raw.id == 0 || !raw.hours_today.is_finite() || !(0.0..=10000.0).contains(&raw.hours_today) {
        return Err(Failure::new("Odoo returned invalid attendance data."));
    }
    let last_check_in = match raw.last_check_in {
        Value::String(value) => Some(
            NaiveDateTime::parse_from_str(&value, "%Y-%m-%d %H:%M:%S")
                .map_err(|_| Failure::new("Odoo returned an invalid check-in time."))?
                .and_utc(),
        ),
        Value::Null | Value::Bool(false) => None,
        _ => return Err(Failure::new("Odoo returned an invalid check-in time.")),
    };
    if raw.attendance_state == AttendanceState::CheckedIn && last_check_in.is_none() {
        return Err(Failure::new(
            "Odoo returned a checked-in state without a check-in time.",
        ));
    }
    Ok(Attendance {
        employee_id: raw.id,
        state: raw.attendance_state,
        hours_today: raw.hours_today,
        last_check_in,
        display_systray: raw.display_systray,
        device_tracking_enabled: raw.device_tracking_enabled,
    })
}

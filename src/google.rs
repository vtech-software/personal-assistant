//! Google Calendar + Contacts (read-only) via OAuth for installed apps.
//!
//! Setup: put the OAuth client JSON downloaded from Google Cloud Console in
//! %APPDATA%\PersonalAssistant\google_client.json — or leave the downloaded
//! client_secret_*.json in your Downloads folder and Jarvis will find it.
//! The refresh token is stored in %APPDATA%\PersonalAssistant\google_token.json.

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use rand::RngCore;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::time::Duration;

const SCOPES: &str = "https://www.googleapis.com/auth/calendar.readonly \
                      https://www.googleapis.com/auth/contacts.readonly";
const AUTH_URL: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";

fn app_dir() -> PathBuf {
    crate::db::db_path().parent().map(|p| p.to_path_buf()).unwrap_or_default()
}
fn client_path() -> PathBuf {
    app_dir().join("google_client.json")
}
fn token_path() -> PathBuf {
    app_dir().join("google_token.json")
}

pub fn is_connected() -> bool {
    token_path().exists()
}

pub fn disconnect() {
    let _ = std::fs::remove_file(token_path());
}

/// Loads (client_id, client_secret). Copies a client_secret_*.json from Downloads if needed.
fn load_client() -> Result<(String, String), String> {
    let path = client_path();
    if !path.exists() {
        let downloads = std::env::var("USERPROFILE")
            .map(|h| PathBuf::from(h).join("Downloads"))
            .map_err(|e| e.to_string())?;
        let mut found: Vec<(std::time::SystemTime, PathBuf)> = std::fs::read_dir(&downloads)
            .map_err(|e| e.to_string())?
            .flatten()
            .filter(|e| {
                let n = e.file_name().to_string_lossy().to_lowercase();
                n.starts_with("client_secret") && n.ends_with(".json")
            })
            .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
            .collect();
        found.sort();
        let (_, newest) = found.pop().ok_or(
            "No Google OAuth client file found. Download it from Google Cloud Console \
             (Credentials → your Desktop client → Download JSON) into Downloads, then try again.",
        )?;
        std::fs::copy(&newest, &path).map_err(|e| e.to_string())?;
    }
    let v: Value = serde_json::from_str(&std::fs::read_to_string(&path).map_err(|e| e.to_string())?)
        .map_err(|e| format!("google_client.json is not valid JSON: {e}"))?;
    let c = if v["installed"].is_object() { &v["installed"] } else { &v["web"] };
    let id = c["client_id"].as_str().ok_or("client file has no client_id")?.to_string();
    let secret = c["client_secret"].as_str().unwrap_or("").to_string();
    Ok((id, secret))
}

fn http() -> Result<reqwest::blocking::Client, String> {
    reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|e| e.to_string())
}

fn random_b64(n: usize) -> String {
    let mut b = vec![0u8; n];
    rand::thread_rng().fill_bytes(&mut b);
    URL_SAFE_NO_PAD.encode(b)
}

fn pct(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn pct_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(b) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(b);
                i += 3;
                continue;
            }
        }
        out.push(if bytes[i] == b'+' { b' ' } else { bytes[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Opens the browser for Google sign-in and waits for the redirect. Blocking.
pub fn connect() -> Result<(), String> {
    let (client_id, client_secret) = load_client()?;
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let redirect = format!("http://127.0.0.1:{port}");
    let verifier = random_b64(48);
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    let state = random_b64(16);
    let url = format!(
        "{AUTH_URL}?client_id={}&redirect_uri={}&response_type=code&scope={}\
         &code_challenge={challenge}&code_challenge_method=S256&state={state}\
         &access_type=offline&prompt=consent",
        pct(&client_id),
        pct(&redirect),
        pct(SCOPES)
    );
    webbrowser::open(&url).map_err(|e| format!("could not open browser: {e}"))?;

    // Wait for Google to redirect back to us (up to 5 minutes).
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    let started = std::time::Instant::now();
    let mut stream = loop {
        match listener.accept() {
            Ok((s, _)) => break s,
            Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                if started.elapsed() > Duration::from_secs(300) {
                    return Err("Timed out waiting for Google sign-in".into());
                }
                std::thread::sleep(Duration::from_millis(200));
            }
            Err(e) => return Err(e.to_string()),
        }
    };
    stream.set_nonblocking(false).map_err(|e| e.to_string())?;
    let mut request_line = String::new();
    BufReader::new(&stream)
        .read_line(&mut request_line)
        .map_err(|e| e.to_string())?;
    let query = request_line
        .split_whitespace()
        .nth(1)
        .and_then(|p| p.split_once('?'))
        .map(|(_, q)| q.to_string())
        .unwrap_or_default();
    let param = |k: &str| {
        query
            .split('&')
            .filter_map(|kv| kv.split_once('='))
            .find(|(key, _)| *key == k)
            .map(|(_, v)| pct_decode(v))
    };
    let ok = param("code").is_some() && param("state").as_deref() == Some(state.as_str());
    let page = if ok {
        "<h2>Jarvis is connected to Google.</h2><p>You can close this tab.</p>"
    } else {
        "<h2>Google sign-in did not finish.</h2><p>Close this tab and try again in Jarvis.</p>"
    };
    let _ = write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nConnection: close\r\n\r\n\
         <html><body style='font-family:sans-serif;padding:40px'>{page}</body></html>"
    );
    if let Some(err) = param("error") {
        return Err(format!("Google sign-in was cancelled ({err})"));
    }
    if !ok {
        return Err("Google sign-in failed (bad response)".into());
    }
    let code = param("code").unwrap_or_default();

    let resp: Value = http()?
        .post(TOKEN_URL)
        .form(&[
            ("client_id", client_id.as_str()),
            ("client_secret", client_secret.as_str()),
            ("code", code.as_str()),
            ("code_verifier", verifier.as_str()),
            ("redirect_uri", redirect.as_str()),
            ("grant_type", "authorization_code"),
        ])
        .send()
        .map_err(|e| e.to_string())?
        .json()
        .map_err(|e| e.to_string())?;
    let refresh = resp["refresh_token"]
        .as_str()
        .ok_or_else(|| format!("Google did not return a refresh token: {resp}"))?;
    std::fs::write(token_path(), json!({ "refresh_token": refresh }).to_string())
        .map_err(|e| e.to_string())?;
    Ok(())
}

fn access_token() -> Result<String, String> {
    let tok: Value = serde_json::from_str(
        &std::fs::read_to_string(token_path())
            .map_err(|_| "Google is not connected. Connect it in Jarvis Settings.".to_string())?,
    )
    .map_err(|e| e.to_string())?;
    let refresh = tok["refresh_token"].as_str().ok_or("token file is damaged")?;
    let (client_id, client_secret) = load_client()?;
    let resp: Value = http()?
        .post(TOKEN_URL)
        .form(&[
            ("client_id", client_id.as_str()),
            ("client_secret", client_secret.as_str()),
            ("refresh_token", refresh),
            ("grant_type", "refresh_token"),
        ])
        .send()
        .map_err(|e| e.to_string())?
        .json()
        .map_err(|e| e.to_string())?;
    resp["access_token"].as_str().map(|s| s.to_string()).ok_or_else(|| {
        format!(
            "Google sign-in has expired or was revoked; reconnect in Settings ({})",
            resp["error"]
        )
    })
}

fn api_get(url: &str, query: &[(&str, String)]) -> Result<Value, String> {
    let token = access_token()?;
    let resp = http()?
        .get(url)
        .bearer_auth(token)
        .query(query)
        .send()
        .map_err(|e| e.to_string())?;
    let status = resp.status();
    let v: Value = resp.json().unwrap_or(Value::Null);
    if !status.is_success() {
        return Err(format!("Google API error {status}: {}", v["error"]["message"]));
    }
    Ok(v)
}

// ------------------------------------------------------------ calendar

/// Extra calendars (by name, e.g. "home") shown alongside the main one.
static EXTRA_CALENDARS: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

pub fn set_extra_calendars(names: &str) {
    let list: Vec<String> = names
        .split(',')
        .map(|n| n.trim().to_lowercase())
        .filter(|n| !n.is_empty())
        .collect();
    if let Ok(mut g) = EXTRA_CALENDARS.lock() {
        *g = list;
    }
}

pub struct CalendarInfo {
    pub id: String,
    pub name: String,
    pub color: String,
    pub primary: bool,
}

/// Every calendar the account can see (main, "Other calendars", shared ones).
pub fn calendar_list() -> Result<Vec<CalendarInfo>, String> {
    let v = api_get(
        "https://www.googleapis.com/calendar/v3/users/me/calendarList",
        &[("minAccessRole", "reader".into()), ("maxResults", "250".into())],
    )?;
    Ok(v["items"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .map(|c| CalendarInfo {
            id: c["id"].as_str().unwrap_or("").to_string(),
            name: c["summaryOverride"].as_str().or(c["summary"].as_str()).unwrap_or("").to_string(),
            color: c["backgroundColor"].as_str().unwrap_or("#3D7BF5").to_string(),
            primary: c["primary"].as_bool().unwrap_or(false),
        })
        .collect())
}

fn sort_key(start: &str) -> i64 {
    if let Ok(t) = chrono::DateTime::parse_from_rfc3339(start) {
        return t.timestamp();
    }
    chrono::NaiveDate::parse_from_str(start, "%Y-%m-%d")
        .ok()
        .and_then(|d| d.and_hms_opt(0, 0, 0))
        .and_then(|d| d.and_local_timezone(chrono::Local).single())
        .map(|t| t.timestamp())
        .unwrap_or(i64::MAX)
}

/// Events from the main calendar plus any extra calendars chosen in Settings.
pub fn calendar_events(args: &Value) -> Result<Value, String> {
    let now = chrono::Local::now();
    let start = args["start_date"]
        .as_str()
        .and_then(|s| chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").ok())
        .and_then(|d| d.and_hms_opt(0, 0, 0))
        .and_then(|dt| dt.and_local_timezone(chrono::Local).single())
        .unwrap_or(now);
    let days = args["days"].as_i64().unwrap_or(7).clamp(1, 90);
    let end = start + chrono::Duration::days(days);
    let mut q = vec![
        ("timeMin", start.to_rfc3339()),
        ("timeMax", end.to_rfc3339()),
        ("singleEvents", "true".into()),
        ("orderBy", "startTime".into()),
        ("maxResults", "100".into()),
    ];
    if let Some(s) = args["search"].as_str().filter(|s| !s.trim().is_empty()) {
        q.push(("q", s.to_string()));
    }

    // Which calendars to read: the main one plus extras matched by name.
    let wanted = EXTRA_CALENDARS.lock().map(|g| g.clone()).unwrap_or_default();
    let all = calendar_list().unwrap_or_default();
    let mut cals: Vec<(String, String, String)> = Vec::new(); // id, name, color
    match all.iter().find(|c| c.primary) {
        Some(p) => cals.push((p.id.clone(), p.name.clone(), p.color.clone())),
        None => cals.push(("primary".into(), "Main".into(), "#3D7BF5".into())),
    }
    let mut missing = Vec::new();
    for w in &wanted {
        match all.iter().find(|c| !c.primary && c.name.to_lowercase() == *w) {
            Some(c) => cals.push((c.id.clone(), c.name.clone(), c.color.clone())),
            None => missing.push(w.clone()),
        }
    }

    let mut events: Vec<Value> = Vec::new();
    let mut errors: Vec<String> = Vec::new();
    for (i, (id, name, color)) in cals.iter().enumerate() {
        let url = format!("https://www.googleapis.com/calendar/v3/calendars/{}/events", pct(id));
        match api_get(&url, &q) {
            Ok(v) => {
                for e in v["items"].as_array().cloned().unwrap_or_default() {
                    events.push(json!({
                        "title": e["summary"],
                        "start": e["start"]["dateTime"].as_str().or(e["start"]["date"].as_str()),
                        "end": e["end"]["dateTime"].as_str().or(e["end"]["date"].as_str()),
                        "all_day": e["start"]["date"].is_string(),
                        "location": e["location"],
                        "description": e["description"].as_str().map(|d| d.chars().take(300).collect::<String>()),
                        "calendar": name,
                        "main_calendar": i == 0,
                        "color": color,
                    }));
                }
            }
            Err(e) => errors.push(format!("{name}: {e}")),
        }
    }
    if events.is_empty() && !errors.is_empty() {
        return Err(errors.join("; "));
    }
    events.sort_by_key(|e| sort_key(e["start"].as_str().unwrap_or("")));
    Ok(json!({
        "from": start.to_rfc3339(),
        "to": end.to_rfc3339(),
        "calendars": cals.iter().map(|c| c.1.clone()).collect::<Vec<_>>(),
        "calendars_not_found": missing,
        "count": events.len(),
        "events": events
    }))
}

// ------------------------------------------------------------ contacts

const FIELDS: &str = "names,emailAddresses,phoneNumbers,birthdays,addresses,organizations";

fn person(p: &Value) -> Value {
    let list = |k: &str, f: &str| -> Vec<Value> {
        p[k].as_array()
            .map(|a| a.iter().filter_map(|x| x[f].as_str().map(|s| json!(s))).collect())
            .unwrap_or_default()
    };
    let birthday = p["birthdays"][0]["date"].as_object().map(|d| {
        let m = d.get("month").and_then(|x| x.as_i64()).unwrap_or(0);
        let day = d.get("day").and_then(|x| x.as_i64()).unwrap_or(0);
        match d.get("year").and_then(|x| x.as_i64()) {
            Some(y) => format!("{y}-{m:02}-{day:02}"),
            None => format!("{m:02}-{day:02}"),
        }
    });
    json!({
        "name": p["names"][0]["displayName"],
        "emails": list("emailAddresses", "value"),
        "phones": list("phoneNumbers", "value"),
        "addresses": list("addresses", "formattedValue"),
        "organization": p["organizations"][0]["name"],
        "birthday": birthday,
    })
}

pub fn search_contacts(args: &Value) -> Result<Value, String> {
    let query = args["query"].as_str().unwrap_or("").trim().to_string();
    if query.is_empty() {
        return Err("give a name, email or phone to search for".into());
    }
    // Google asks for an empty "warm-up" search to refresh its cache first.
    let _ = api_get(
        "https://people.googleapis.com/v1/people:searchContacts",
        &[("query", String::new()), ("readMask", FIELDS.into())],
    );
    let v = api_get(
        "https://people.googleapis.com/v1/people:searchContacts",
        &[("query", query.clone()), ("readMask", FIELDS.into()), ("pageSize", "10".into())],
    )?;
    let people: Vec<Value> = v["results"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .map(|r| person(&r["person"]))
        .collect();
    Ok(json!({ "query": query, "count": people.len(), "contacts": people }))
}

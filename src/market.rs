//! Market rundown: runs the update-only mode of Portfolio Management and the
//! V-tech Crypto Forecaster, then reads the status snapshots they write and hands
//! Jarvis a compact, already-calculated summary to put into words.
//!
//! Safety: the model can only ask for "update or not". The two programs that are
//! run are fixed here and in Settings; nothing the model writes is ever run.
//!
//! Files (defaults, changeable in Settings → Market rundown):
//!   Portfolio Management  C:\vtech-software\apps\portfolio-management\Source-Code\target\release\portfolio-management.exe
//!   Forecaster runner     C:\vtech-software\apps\crypto-forecaster\Source-Code\engine\run_auto.py
//!   Snapshots             C:\vtech-software\shared\status\portfolio.json, crypto-forecaster.json

use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

pub const DEFAULT_PORTFOLIO_EXE: &str =
    r"C:\vtech-software\apps\portfolio-management\Source-Code\target\release\portfolio-management.exe";
pub const DEFAULT_FORECASTER: &str =
    r"C:\vtech-software\apps\crypto-forecaster\Source-Code\engine\run_auto.py";
pub const DEFAULT_STATUS_DIR: &str = r"C:\vtech-software\shared\status";

/// A snapshot younger than this is used as is (saves Alpha Vantage's 25 requests a day).
const FRESH_MINUTES: f64 = 10.0;
/// Longest wait for both updates together.
const UPDATE_TIMEOUT: Duration = Duration::from_secs(6 * 60);
const FORECASTER_TASK: &str = r"V-tech Crypto Forecaster\Hourly forecast";

#[derive(Clone)]
pub struct Config {
    pub enabled: bool,
    pub portfolio_exe: String,
    pub forecaster: String,
    pub status_dir: String,
}

static CONFIG: Mutex<Option<Config>> = Mutex::new(None);

pub fn configure(c: Config) {
    *CONFIG.lock().unwrap() = Some(c);
}

fn config() -> Option<Config> {
    CONFIG.lock().unwrap().clone().filter(|c| c.enabled)
}

pub fn enabled() -> bool {
    config().is_some()
}

fn or_default(s: &str, d: &str) -> PathBuf {
    PathBuf::from(if s.trim().is_empty() { d } else { s.trim() })
}

fn portfolio_file(c: &Config) -> PathBuf {
    or_default(&c.status_dir, DEFAULT_STATUS_DIR).join("portfolio.json")
}

fn forecaster_file(c: &Config) -> PathBuf {
    or_default(&c.status_dir, DEFAULT_STATUS_DIR).join("crypto-forecaster.json")
}

fn age_minutes(p: &Path) -> Option<f64> {
    let m = std::fs::metadata(p).ok()?.modified().ok()?;
    Some(SystemTime::now().duration_since(m).unwrap_or_default().as_secs_f64() / 60.0)
}

fn read_json(p: &Path) -> Option<Value> {
    serde_json::from_str(&std::fs::read_to_string(p).ok()?).ok()
}

// ---------------------------------------------------------------- running the updates

fn hidden(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null())
}

/// The Python the hourly scheduled task uses (so Jarvis runs the forecaster exactly the same way).
fn python_from_task() -> Option<String> {
    let out = hidden(&mut Command::new("schtasks"))
        .args(["/Query", "/TN", FORECASTER_TASK, "/XML"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let b = &out.stdout;
    let text = if b.len() >= 2 && b[0] == 0xFF && b[1] == 0xFE {
        let w: Vec<u16> = b[2..].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        String::from_utf16_lossy(&w)
    } else {
        String::from_utf8_lossy(b).into_owned()
    };
    let start = text.find("<Command>")? + "<Command>".len();
    let end = start + text[start..].find("</Command>")?;
    let cmd = text[start..end].replace("&quot;", "").replace("&amp;", "&").trim().trim_matches('"').to_string();
    (!cmd.is_empty()).then_some(cmd)
}

fn start_forecaster(c: &Config, out: &Path) -> Result<Child, String> {
    let runner = or_default(&c.forecaster, DEFAULT_FORECASTER);
    if !runner.exists() {
        return Err(format!("forecaster not found at {}", runner.display()));
    }
    let dir = runner.parent().map(Path::to_path_buf).unwrap_or_default();
    let mut pythons: Vec<String> = python_from_task().into_iter().collect();
    pythons.extend(["pythonw".to_string(), "pyw".to_string()]);
    let mut last = String::new();
    for py in pythons {
        match hidden(&mut Command::new(&py))
            .arg(&runner)
            .arg("--out")
            .arg(out)
            .args(["--wait", "4"])
            .current_dir(&dir)
            .spawn()
        {
            Ok(child) => return Ok(child),
            Err(e) => last = format!("{py}: {e}"),
        }
    }
    Err(format!("could not start Python ({last})"))
}

fn start_portfolio(c: &Config, out: &Path) -> Result<Child, String> {
    let exe = or_default(&c.portfolio_exe, DEFAULT_PORTFOLIO_EXE);
    if !exe.exists() {
        return Err(format!("Portfolio Management not found at {}", exe.display()));
    }
    hidden(&mut Command::new(&exe))
        .arg("--update")
        .arg("--out")
        .arg(out)
        .spawn()
        .map_err(|e| e.to_string())
}

fn describe_exit(app: &str, code: Option<i32>, secs: f64) -> String {
    match (app, code) {
        (_, Some(0)) => format!("updated ({secs:.0} s)"),
        ("portfolio", Some(1)) => format!("updated, but some prices are old or missing ({secs:.0} s)"),
        ("portfolio", Some(2)) => "update failed: no prices could be fetched".into(),
        ("forecaster", Some(1)) => format!("updated, but a coin failed ({secs:.0} s)"),
        ("forecaster", Some(4)) => "another forecaster run was still busy; using the latest saved data".into(),
        (_, Some(c)) => format!("update ended with code {c}"),
        (_, None) => "update was stopped".into(),
    }
}

/// Runs whichever updates are needed, both at once. Returns a note per app.
fn run_updates(c: &Config, force: bool) -> (String, String) {
    let pf = portfolio_file(c);
    let ff = forecaster_file(c);
    if let Some(dir) = pf.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let needs = |p: &Path| force || age_minutes(p).map_or(true, |a| a > FRESH_MINUTES);
    let fresh = |p: &Path| format!("not needed, data is {:.0} min old", age_minutes(p).unwrap_or(0.0));

    let mut jobs: Vec<(&str, Child)> = Vec::new();
    let mut port_note = fresh(&pf);
    let mut fore_note = fresh(&ff);
    if needs(&pf) {
        match start_portfolio(c, &pf) {
            Ok(ch) => jobs.push(("portfolio", ch)),
            Err(e) => port_note = format!("could not update: {e}"),
        }
    }
    if needs(&ff) {
        match start_forecaster(c, &ff) {
            Ok(ch) => jobs.push(("forecaster", ch)),
            Err(e) => fore_note = format!("could not update: {e}"),
        }
    }
    let started = Instant::now();
    while !jobs.is_empty() {
        let mut i = 0;
        while i < jobs.len() {
            let done = match jobs[i].1.try_wait() {
                Ok(Some(st)) => Some(describe_exit(jobs[i].0, st.code(), started.elapsed().as_secs_f64())),
                Ok(None) if started.elapsed() > UPDATE_TIMEOUT => {
                    let _ = jobs[i].1.kill();
                    let _ = jobs[i].1.wait();
                    Some(format!("took too long and was stopped after {} min", UPDATE_TIMEOUT.as_secs() / 60))
                }
                Ok(None) => None,
                Err(e) => Some(format!("update failed: {e}")),
            };
            match done {
                Some(note) => {
                    let (app, _) = jobs.remove(i);
                    if app == "portfolio" { port_note = note } else { fore_note = note }
                }
                None => i += 1,
            }
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    (port_note, fore_note)
}

// ---------------------------------------------------------------- the summary

fn num(v: &Value) -> Value {
    match v.as_f64() {
        Some(x) => json!((x * 100.0).round() / 100.0),
        None => Value::Null,
    }
}

/// Price rounded so it reads well aloud: 2 decimals above $1, 4 below.
fn price(v: &Value) -> Value {
    match v.as_f64() {
        Some(x) if x.abs() >= 1.0 => json!((x * 100.0).round() / 100.0),
        Some(x) => json!((x * 10_000.0).round() / 10_000.0),
        None => Value::Null,
    }
}

pub fn portfolio_summary(p: &Value, age: Option<f64>, note: &str) -> Value {
    let holdings: Vec<Value> = p["holdings"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|h| {
            json!({
                "symbol": h["symbol"], "type": h["kind"],
                "value": num(&h["value"]), "price": price(&h["price"]),
                "today_change": num(&h["day_change"]), "today_change_pct": num(&h["day_change_pct"]),
                "total_gain_pct": num(&h["gain_pct"]),
                "price_is_old": h["stale"],
                "stock_trading_day": h["trading_day"],
            })
        })
        .collect();
    let t = |k: &str| {
        let x = &p["totals"][k];
        json!({
            "value": num(&x["value"]), "today_change": num(&x["day_change"]),
            "today_change_pct": num(&x["day_change_pct"]), "total_gain": num(&x["gain"]),
            "total_gain_pct": num(&x["gain_pct"]),
        })
    };
    let mut warnings: Vec<String> = p["problems"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|x| x.as_str().map(String::from))
        .collect();
    if age.map_or(false, |a| a > 60.0) {
        warnings.push(format!("portfolio data is {:.0} minutes old", age.unwrap_or(0.0)));
    }
    json!({
        "update": note,
        "data_age_minutes": age.map(|a| a.round()),
        "total": t("all"), "stocks": t("stocks"), "crypto": t("crypto"),
        "biggest_gainer_today": p["biggest_gainer_today"],
        "biggest_loser_today": p["biggest_loser_today"],
        "holdings": holdings,
        "warnings": warnings,
        "note": "today_change is today for stocks (latest trading day; on weekends that's Friday) and the last 24 hours for crypto",
    })
}

pub fn forecaster_summary(f: &Value, age: Option<f64>, note: &str) -> Value {
    let coins: Vec<Value> = f["coins"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|c| {
            let fc = &c["forecast"];
            let hours_of = |h: &Value| {
                fc["moves"].as_array().into_iter().flatten()
                    .find(|m| m["horizon"] == *h)
                    .map(|m| m["hours"].clone())
                    .unwrap_or(Value::Null)
            };
            let moves: Vec<Value> = fc["moves"].as_array().into_iter().flatten().map(|m| json!({
                "hours_ahead": m["hours"],
                "expected_move_pct": num(&m["move_pct"]),
                "likely_range": [price(&m["low"]), price(&m["high"])],
                "gauge": m["gauge"],
            })).collect();
            let dir = fc["direction"].as_array().cloned().unwrap_or_default();
            let direction = if dir.is_empty() {
                json!("not forecast: no model has proven it can call up or down for this coin")
            } else {
                Value::Array(dir.iter().map(|d| json!({
                    "hours_ahead": hours_of(&d["horizon"]), "call": d["call"],
                    "expected_return_pct": num(&d["expected_return_pct"]),
                })).collect())
            };
            let record: Vec<Value> = c["track_record"].as_array().into_iter().flatten().map(|t| json!({
                "hours_ahead": hours_of(&t["horizon"]),
                "stayed_in_range_last_7_days_pct": t["inside_range_7d_pct"],
                "checked_last_7_days": t["scored_7d"],
                "stayed_in_range_overall_pct": t["inside_range_all_pct"],
            })).collect();
            json!({
                "coin": c["coin"],
                "price": price(&c["price"]),
                "change_24h_pct": num(&c["change_24h_pct"]),
                "price_time_utc": c["price_time_utc"],
                "summary": fc["headline"],
                "expected_moves": moves,
                "direction": direction,
                "track_record": record,
                "error": c["error"],
            })
        })
        .collect();
    let mut warnings: Vec<String> = f["last_run"]["errors"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|x| x.as_str().map(String::from))
        .collect();
    if age.map_or(false, |a| a > 90.0) {
        warnings.push(format!("forecast data is {:.0} minutes old", age.unwrap_or(0.0)));
    }
    json!({
        "update": note,
        "data_age_minutes": age.map(|a| a.round()),
        "coins": coins,
        "warnings": warnings,
        "note": "expected_move_pct is how big the move is likely to be, up OR down; it is not a prediction of direction",
    })
}

pub const HOW_TO_REPORT: &str = "Give a short spoken-style rundown (about 4-7 sentences, no tables): \
1) portfolio total value and today's change in dollars and %, and the biggest gainer and loser; \
2) for each forecaster coin: price, 24h change, the expected move size for the next 24 hours with its gauge \
(and the next hour only if notable), and how often the range held over the last 7 days; \
3) any warnings (old or missing prices, failed updates) in one short sentence. \
Never say a coin will go up or down unless 'direction' gives a call. Round numbers sensibly. \
Do not give buy/sell advice.";

/// The whole tool: optional updates, then the summary as JSON for the model.
pub fn rundown(update: bool) -> Result<Value, String> {
    let c = config().ok_or("the market rundown is turned off in Settings")?;
    let (pn, fnote) = if update {
        run_updates(&c, false)
    } else {
        ("not requested".to_string(), "not requested".to_string())
    };
    let pf = portfolio_file(&c);
    let ff = forecaster_file(&c);
    let portfolio = match read_json(&pf) {
        Some(p) => portfolio_summary(&p, age_minutes(&pf), &pn),
        None => json!({ "error": format!("no portfolio data yet ({pn})") }),
    };
    let forecaster = match read_json(&ff) {
        Some(f) => forecaster_summary(&f, age_minutes(&ff), &fnote),
        None => json!({ "error": format!("no forecast data yet ({fnote})") }),
    };
    Ok(json!({
        "as_of": chrono::Local::now().format("%A %-I:%M %p").to_string(),
        "portfolio": portfolio,
        "crypto_forecaster": forecaster,
        "how_to_report": HOW_TO_REPORT,
    }))
}

pub fn definition() -> Value {
    json!({
        "type": "function",
        "function": {
            "name": "get_market_rundown",
            "description": "The user's own portfolio (from their Portfolio Management app) and their V-tech Crypto \
Forecaster's latest forecasts and track record. Use for 'give me the rundown', 'how are my investments/portfolio \
doing', 'what does my forecaster say'. Updates both apps first (can take 1-3 minutes) unless update is false.",
            "parameters": {
                "type": "object",
                "properties": {
                    "update": { "type": "boolean", "description": "Fetch fresh prices and forecasts first (default true). False = read the last saved data instantly." }
                }
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portfolio_is_compacted() {
        let p = json!({
            "totals": {"all": {"value": 11500.0, "day_change": 110.0, "day_change_pct": 0.97, "gain": 4500.0, "gain_pct": 75.0},
                       "stocks": {}, "crypto": {}},
            "biggest_gainer_today": {"symbol": "BTC", "day_change": 90.0},
            "biggest_loser_today": null,
            "holdings": [{"symbol": "NVDA", "kind": "Stock", "value": 1500.0, "price": 150.0, "day_change": 30.0,
                          "day_change_pct": 2.04, "gain_pct": 50.0, "stale": false, "trading_day": "2026-12-11"}],
            "problems": ["Old prices used for: MSFT"]
        });
        let s = portfolio_summary(&p, Some(75.0), "updated (42 s)");
        assert_eq!(s["total"]["value"], json!(11500.0));
        assert_eq!(s["total"]["today_change_pct"], json!(0.97));
        assert_eq!(s["holdings"][0]["symbol"], json!("NVDA"));
        assert_eq!(s["warnings"].as_array().unwrap().len(), 2); // the problem + data is 75 min old
    }

    #[test]
    fn forecaster_direction_and_hours() {
        let f = json!({"coins": [{
            "coin": "BTC", "price": 91234.5678, "change_24h_pct": -1.234,
            "forecast": {"headline": "Turbulent", "direction": [],
                "moves": [{"horizon": 24, "hours": 24.0, "move_pct": 3.456, "low": 88000.1, "high": 94400.9, "gauge": "Turbulent"}]},
            "track_record": [{"horizon": 24, "inside_range_7d_pct": 76.2, "scored_7d": 120, "inside_range_all_pct": 74.0}]
        }, {
            "coin": "HBAR", "price": 0.123456, "change_24h_pct": 2.0,
            "forecast": {"direction": [{"horizon": 1, "call": "up", "expected_return_pct": 0.31}],
                "moves": [{"horizon": 1, "hours": 1.0, "move_pct": 0.6, "low": 0.12, "high": 0.13, "gauge": "Calm"}]},
            "track_record": []
        }], "last_run": {"errors": []}});
        let s = forecaster_summary(&f, Some(5.0), "updated (40 s)");
        let btc = &s["coins"][0];
        assert_eq!(btc["price"], json!(91234.57));
        assert_eq!(btc["expected_moves"][0]["expected_move_pct"], json!(3.46));
        assert!(btc["direction"].as_str().unwrap().starts_with("not forecast"));
        assert_eq!(btc["track_record"][0]["hours_ahead"], json!(24.0));
        let hbar = &s["coins"][1];
        assert_eq!(hbar["price"], json!(0.1235));
        assert_eq!(hbar["direction"][0]["call"], json!("up"));
        assert_eq!(hbar["direction"][0]["hours_ahead"], json!(1.0));
        assert!(s["warnings"].as_array().unwrap().is_empty());
    }

    #[test]
    fn off_unless_enabled() {
        configure(Config { enabled: false, portfolio_exe: String::new(), forecaster: String::new(), status_dir: String::new() });
        assert!(!enabled());
        assert!(rundown(false).is_err());
    }
}

//! Data for the right-hand live panel: weather, upcoming events, watchlist.
//! Fetched on a background thread so the window never freezes.

use serde_json::{json, Value};

#[derive(Default, Clone)]
pub struct LiveData {
    pub weather: Option<Result<Value, String>>,
    pub events: Option<Result<Vec<Value>, String>>,
    pub crypto: Vec<WatchRow>,
    pub stocks: Vec<WatchRow>,
    pub updated: String,
}

#[derive(Clone)]
pub struct WatchRow {
    pub symbol: String,
    pub price: Option<f64>,
    pub change_pct: Option<f64>,
}

pub struct Request {
    pub home: String,
    pub stocks: Vec<String>,
    pub crypto: Vec<String>,
    /// First day of the calendar window; None = from right now.
    pub cal_start: Option<chrono::NaiveDate>,
}

/// Length of the calendar window in the live panel.
pub const CAL_DAYS: i64 = 14;

/// Calendar events for a 2-week window starting `start` (None = from now).
pub fn fetch_events(start: Option<chrono::NaiveDate>) -> Option<Result<Vec<Value>, String>> {
    if !crate::google::is_connected() {
        return None;
    }
    let mut args = json!({ "days": CAL_DAYS });
    if let Some(d) = start {
        args["start_date"] = json!(d.format("%Y-%m-%d").to_string());
    }
    Some(
        crate::google::calendar_events(&args)
            .map(|v| v["events"].as_array().cloned().unwrap_or_default().into_iter().take(80).collect()),
    )
}

/// "Next 2 weeks", or "Jan 5 – Jan 18, 2027" for a chosen window.
pub fn range_label(start: Option<chrono::NaiveDate>) -> String {
    match start {
        None => "Coming up · next 2 weeks".into(),
        Some(d) => {
            let end = d + chrono::Duration::days(CAL_DAYS - 1);
            if d.format("%Y").to_string() == end.format("%Y").to_string() {
                format!("{} – {}", d.format("%b %-d"), end.format("%b %-d, %Y"))
            } else {
                format!("{} – {}", d.format("%b %-d, %Y"), end.format("%b %-d, %Y"))
            }
        }
    }
}

pub fn split_list(s: &str) -> Vec<String> {
    s.split(|c: char| c == ',' || c.is_whitespace())
        .map(|x| x.trim().to_uppercase())
        .filter(|x| !x.is_empty())
        .take(10)
        .collect()
}

pub fn fetch(req: Request) -> LiveData {
    let weather = if req.home.trim().is_empty() {
        None
    } else {
        Some(crate::tools::weather(&req.home))
    };

    let events = fetch_events(req.cal_start);

    // Test hook (debug builds only): sample events to check the layout.
    #[cfg(debug_assertions)]
    let events = if std::env::var("JARVIS_DEMO_EVENTS").is_ok() {
        let base = req.cal_start.unwrap_or_else(|| chrono::Local::now().date_naive());
        let d = |n: i64| base + chrono::Duration::days(n);
        let t = |n: i64, h: u32| d(n).and_hms_opt(h, 0, 0).unwrap().and_local_timezone(chrono::Local).unwrap().to_rfc3339();
        Some(Ok(vec![
            json!({"title":"Sample: Dentist","start":t(0,15),"all_day":false,"location":"Temple, TX"}),
            json!({"title":"Sample: Lunch with Mike","start":t(1,12),"all_day":false}),
            json!({"title":"Sample: Trash pickup","start":d(3).to_string(),"all_day":true}),
            json!({"title":"Sample: VA appointment","start":t(6,9),"all_day":false,"location":"Olin E. Teague VA"}),
            json!({"title":"Sample: Oil change","start":t(9,10),"all_day":false}),
            json!({"title":"Sample: Family dinner","start":t(12,18),"all_day":false}),
        ]))
    } else {
        events
    };
    let mut crypto = Vec::new();
    let mut stocks = Vec::new();
    if !req.crypto.is_empty() {
        let v = crate::tools::crypto(&req.crypto);
        for p in v["prices"].as_array().cloned().unwrap_or_default() {
            let sym = p["pair"].as_str().or(p["symbol"].as_str()).unwrap_or("?");
            crypto.push(WatchRow {
                symbol: sym.trim_end_matches("-USD").to_string(),
                price: p["price_usd"].as_f64(),
                change_pct: p["change_24h_pct"].as_f64(),
            });
        }
    }
    if !req.stocks.is_empty() {
        let v = crate::tools::stocks(&req.stocks);
        for q in v["quotes"].as_array().cloned().unwrap_or_default() {
            stocks.push(WatchRow {
                symbol: q["symbol"].as_str().unwrap_or("?").to_string(),
                price: q["price"].as_f64(),
                change_pct: q["change_pct"].as_f64(),
            });
        }
    }

    LiveData {
        weather,
        events,
        crypto,
        stocks,
        updated: chrono::Local::now().format("%-I:%M %p").to_string(),
    }
}

/// "Tue 2:00 PM" or "Tue · all day" from a Google Calendar start value.
#[allow(dead_code)]
pub fn when(start: &str, all_day: bool) -> String {
    if all_day {
        if let Ok(d) = chrono::NaiveDate::parse_from_str(start, "%Y-%m-%d") {
            return format!("{} · all day", d.format("%a %b %-d"));
        }
    }
    if let Ok(t) = chrono::DateTime::parse_from_rfc3339(start) {
        let t = t.with_timezone(&chrono::Local);
        return t.format("%a %b %-d · %-I:%M %p").to_string();
    }
    start.to_string()
}

fn local_date(start: &str) -> Option<chrono::NaiveDate> {
    if let Ok(d) = chrono::NaiveDate::parse_from_str(start, "%Y-%m-%d") {
        return Some(d);
    }
    chrono::DateTime::parse_from_rfc3339(start)
        .ok()
        .map(|t| t.with_timezone(&chrono::Local).date_naive())
}

/// "Today", "Tomorrow" or "Wed, Dec 9" for grouping calendar events.
pub fn day_label(start: &str) -> String {
    let today = chrono::Local::now().date_naive();
    match local_date(start) {
        Some(d) if d == today => "Today".into(),
        Some(d) if d == today + chrono::Duration::days(1) => "Tomorrow".into(),
        Some(d) if d.format("%Y").to_string() == today.format("%Y").to_string() => d.format("%a, %b %-d").to_string(),
        Some(d) => d.format("%a, %b %-d, %Y").to_string(),
        None => start.to_string(),
    }
}

/// "2:00 PM" or "All day".
pub fn time_label(start: &str, all_day: bool) -> String {
    if all_day {
        return "All day".into();
    }
    chrono::DateTime::parse_from_rfc3339(start)
        .map(|t| t.with_timezone(&chrono::Local).format("%-I:%M %p").to_string())
        .unwrap_or_default()
}

/// "Mon" from "2026-12-07".
pub fn weekday(date: &str) -> String {
    chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d")
        .map(|d| d.format("%a").to_string())
        .unwrap_or_else(|_| date.to_string())
}

pub fn money(x: f64) -> String {
    let s = if x >= 1.0 { format!("{x:.2}") } else { format!("{x:.4}") };
    // Thousands separators for the whole part.
    let (whole, frac) = s.split_once('.').unwrap_or((&s, ""));
    let mut out = String::new();
    for (i, c) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    format!("${out}.{frac}")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn formats() {
        assert_eq!(money(97123.456), "$97,123.46");
        assert_eq!(money(0.5), "$0.5000");
        assert_eq!(split_list("btc, eth aapl"), vec!["BTC", "ETH", "AAPL"]);
        assert_eq!(weekday("2026-12-07"), "Mon");
        assert_eq!(when("2026-12-08", true), "Tue Dec 8 · all day");
        assert_eq!(time_label("2026-12-08", true), "All day");
        let today = chrono::Local::now().format("%Y-%m-%d").to_string();
        assert_eq!(day_label(&today), "Today");
        assert_eq!(day_label("2031-03-04"), "Tue, Mar 4, 2031");
        let d = chrono::NaiveDate::from_ymd_opt(2027, 1, 5).unwrap();
        assert_eq!(range_label(Some(d)), "Jan 5 – Jan 18, 2027");
        let d = chrono::NaiveDate::from_ymd_opt(2026, 12, 25).unwrap();
        assert_eq!(range_label(Some(d)), "Dec 25, 2026 – Jan 7, 2027");
    }
}

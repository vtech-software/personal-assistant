//! The morning briefing: gathers today's information, then Jarvis writes it up.

use serde_json::{json, Value};

pub struct Request {
    pub home: String,
    pub stocks: Vec<String>,
    pub crypto: Vec<String>,
    pub news_topics: Vec<String>,
    /// Add the last saved portfolio and forecaster data (no updates, so it's instant).
    pub market: bool,
}

/// Collects the briefing data (runs on a background thread). Returns JSON text.
pub fn gather(req: Request) -> String {
    let mut data = serde_json::Map::new();
    let now = chrono::Local::now();
    data.insert("now".into(), json!(now.format("%A, %B %-d, %Y %-I:%M %p").to_string()));

    if !req.home.trim().is_empty() {
        let w = crate::tools::weather(&req.home);
        data.insert("weather".into(), w.unwrap_or_else(|e| json!({ "error": e })));
    }
    if crate::google::is_connected() {
        let start = now.format("%Y-%m-%d").to_string();
        let c = crate::google::calendar_events(&json!({ "start_date": start, "days": 2 }));
        data.insert("calendar_today_and_tomorrow".into(), c.unwrap_or_else(|e| json!({ "error": e })));
    }
    if !req.crypto.is_empty() {
        data.insert("crypto".into(), crate::tools::crypto(&req.crypto));
    }
    if !req.stocks.is_empty() {
        data.insert("stocks".into(), crate::tools::stocks(&req.stocks));
    }
    if req.market {
        if let Ok(m) = crate::market::rundown(false) {
            data.insert("my_portfolio_and_crypto_forecasts".into(), m);
        }
    }
    if crate::web::search_enabled() && !req.news_topics.is_empty() {
        let mut news = Vec::new();
        for topic in req.news_topics.iter().take(3) {
            let r = crate::web::search(&json!({ "query": format!("{topic} news today"), "topic": "news", "max_results": 3 }));
            news.push(json!({ "topic": topic, "results": r.unwrap_or_else(|e| json!({ "error": e })) }));
        }
        data.insert("news".into(), Value::Array(news));
    }
    serde_json::to_string_pretty(&Value::Object(data)).unwrap_or_default()
}

pub fn instructions(user_name: &str) -> String {
    let who = if user_name.trim().is_empty() { "the user".to_string() } else { user_name.trim().to_string() };
    format!(
        "Write {who}'s morning briefing from the DATA below, in Markdown. Keep it short and easy to scan:\n\
         1. A one-line greeting with the day and date.\n\
         2. **Weather** — now, today's high/low, rain chance, and one practical tip (jacket, umbrella…).\n\
         3. **Today & tomorrow** — calendar events with times; say so if there are none.\n\
         4. **Markets** — each crypto and stock with price and % change; note anything that moved more than 3%.\n\
         5. **My portfolio & forecasts** — total value and today's change, biggest mover, and for each \
         forecaster coin the expected 24-hour move size, its gauge and how often the range held this week \
         (never call a direction unless one is given); mention if the data is old.\n\
         6. **News** — for each topic, 1–2 headlines with a one-line summary and the link.\n\
         Leave out any section whose data is missing, and mention briefly if something failed to load. \
         Use only the DATA; do not invent numbers, events or news."
    )
}

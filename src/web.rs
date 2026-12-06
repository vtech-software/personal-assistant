//! General web research: search via Tavily (free 1,000 searches/month, key in
//! %APPDATA%\PersonalAssistant\tavily_key.txt) and read any web page directly.

use serde_json::{json, Value};
use std::path::PathBuf;
use std::time::Duration;

const MAX_PAGE_CHARS: usize = 12_000;

fn key_path() -> PathBuf {
    crate::db::db_path()
        .parent()
        .map(|p| p.join("tavily_key.txt"))
        .unwrap_or_else(|| PathBuf::from("tavily_key.txt"))
}

pub fn api_key() -> Option<String> {
    std::fs::read_to_string(key_path())
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

pub fn set_api_key(key: &str) {
    let key = key.trim();
    if key.is_empty() {
        let _ = std::fs::remove_file(key_path());
    } else {
        let _ = std::fs::write(key_path(), key);
    }
}

// ------------------------------------------------------------ monthly usage

/// Free plan allowance; replaced by Tavily's own number once synced.
pub const DEFAULT_LIMIT: u64 = 1000;
/// Alert levels, in percent of the monthly limit.
pub const ALERT_LEVELS: [u64; 3] = [75, 90, 100];

#[derive(Clone, Debug, PartialEq)]
pub struct Usage {
    pub month: String,
    pub used: u64,
    pub limit: u64,
    /// true when the numbers came from Tavily's /usage endpoint
    pub official: bool,
    /// highest alert level (percent) already shown this month
    pub warned: u64,
    /// searches made by Jarvis today (local count)
    pub today: u64,
}

fn usage_path() -> PathBuf {
    key_path().with_file_name("tavily_usage.json")
}

fn today_str() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

fn this_month() -> String {
    chrono::Local::now().format("%Y-%m").to_string()
}

pub fn usage() -> Usage {
    let v: Value = std::fs::read_to_string(usage_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or(Value::Null);
    let month = this_month();
    let today = if v["day"].as_str() == Some(today_str().as_str()) { v["today"].as_u64().unwrap_or(0) } else { 0 };
    if v["month"].as_str() != Some(month.as_str()) {
        // New month: Tavily's free credits reset, so start over.
        return Usage { month, used: 0, limit: v["limit"].as_u64().unwrap_or(DEFAULT_LIMIT), official: false, warned: 0, today };
    }
    Usage {
        month,
        used: v["used"].as_u64().unwrap_or(0),
        limit: v["limit"].as_u64().filter(|l| *l > 0).unwrap_or(DEFAULT_LIMIT),
        official: v["official"].as_bool().unwrap_or(false),
        warned: v["warned"].as_u64().unwrap_or(0),
        today,
    }
}

fn save_usage(u: &Usage) {
    let _ = std::fs::write(
        usage_path(),
        json!({
            "month": u.month, "used": u.used, "limit": u.limit, "official": u.official,
            "warned": u.warned, "day": today_str(), "today": u.today
        })
        .to_string(),
    );
}

impl Usage {
    pub fn percent(&self) -> u64 {
        if self.limit == 0 { 0 } else { self.used * 100 / self.limit }
    }
    pub fn remaining(&self) -> u64 {
        self.limit.saturating_sub(self.used)
    }
    /// The alert level that should be shown now but hasn't been yet.
    pub fn pending_alert(&self) -> Option<u64> {
        ALERT_LEVELS.iter().rev().copied().find(|l| self.percent() >= *l && self.warned < *l)
    }
}

/// Marks an alert level as shown so it isn't repeated this month.
pub fn mark_warned(level: u64) {
    let mut u = usage();
    u.warned = u.warned.max(level);
    save_usage(&u);
}

fn record_search() {
    let mut u = usage();
    u.used += 1;
    u.today += 1;
    save_usage(&u);
}

/// Asks Tavily for the real usage and limit (this call costs no credits).
pub fn sync_usage() -> Result<Usage, String> {
    let key = api_key().ok_or("no Tavily key")?;
    let resp = client(15)?
        .get("https://api.tavily.com/usage")
        .bearer_auth(&key)
        .send()
        .map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!("Tavily usage check failed ({})", resp.status()));
    }
    let v: Value = resp.json().map_err(|e| e.to_string())?;
    let used = v["account"]["plan_usage"].as_u64().or(v["key"]["usage"].as_u64());
    let limit = v["account"]["plan_limit"].as_u64().or(v["key"]["limit"].as_u64());
    let mut u = usage();
    if let Some(used) = used {
        u.used = used;
        u.official = true;
    }
    if let Some(limit) = limit.filter(|l| *l > 0) {
        u.limit = limit;
    }
    save_usage(&u);
    Ok(u)
}

pub fn search_enabled() -> bool {
    api_key().is_some()
}

fn client(timeout: u64) -> Result<reqwest::blocking::Client, String> {
    reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(timeout))
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) PersonalAssistant/0.4")
        .build()
        .map_err(|e| e.to_string())
}

pub fn search(args: &Value) -> Result<Value, String> {
    let key = api_key().ok_or("Web search is not set up. Add a Tavily API key in Jarvis Settings.")?;
    let query = args["query"].as_str().unwrap_or("").trim();
    if query.is_empty() {
        return Err("no search query given".into());
    }
    let before = usage();
    if before.used >= before.limit {
        return Err(format!(
            "The monthly web search allowance is used up ({} of {}). It resets on the 1st of next month. \
             Tell the user, and answer from what you already know if you can.",
            before.used, before.limit
        ));
    }
    let topic = match args["topic"].as_str() {
        Some("news") => "news",
        _ => "general",
    };
    let max = args["max_results"].as_u64().unwrap_or(6).clamp(1, 10);
    let resp = client(30)?
        .post("https://api.tavily.com/search")
        .bearer_auth(&key)
        .json(&json!({
            "query": query,
            "topic": topic,
            "search_depth": "basic",
            "max_results": max,
            "include_answer": false
        }))
        .send()
        .map_err(|e| format!("network error: {e}"))?;
    let status = resp.status();
    let body: Value = resp.json().unwrap_or(Value::Null);
    if status.as_u16() == 401 {
        return Err("Tavily rejected the API key. Check it in Jarvis Settings.".into());
    }
    if status.as_u16() == 432 || status.as_u16() == 429 {
        return Err("Tavily search limit reached for now (free plan: 1,000 searches a month).".into());
    }
    if !status.is_success() {
        return Err(format!("Tavily error {status}: {body}"));
    }
    let results: Vec<Value> = body["results"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .map(|r| {
            json!({
                "title": r["title"],
                "url": r["url"],
                "snippet": r["content"],
                "published": r["published_date"],
            })
        })
        .collect();
    record_search();
    let u = sync_usage().unwrap_or_else(|_| usage());
    Ok(json!({ "query": query, "results": results, "searches_left_this_month": u.remaining() }))
}

pub fn read_page(args: &Value) -> Result<Value, String> {
    let url = args["url"].as_str().unwrap_or("").trim();
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err("give a full web address starting with http:// or https://".into());
    }
    let resp = client(25)?
        .get(url)
        .send()
        .map_err(|e| format!("could not open the page: {e}"))?;
    let status = resp.status();
    let ctype = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_lowercase();
    if !status.is_success() {
        return Err(format!("the site answered with HTTP {status}"));
    }
    if !(ctype.contains("html") || ctype.contains("text") || ctype.is_empty()) {
        return Err(format!("this page is not text ({ctype})"));
    }
    let html = resp.text().map_err(|e| e.to_string())?;
    let title = extract_title(&html);
    let mut text = html_to_text(&html);
    let truncated = text.chars().count() > MAX_PAGE_CHARS;
    if truncated {
        text = text.chars().take(MAX_PAGE_CHARS).collect();
    }
    Ok(json!({ "url": url, "title": title, "text": text, "truncated": truncated }))
}

fn extract_title(html: &str) -> String {
    let lower = html.to_lowercase();
    if let Some(s) = lower.find("<title") {
        if let Some(gt) = lower[s..].find('>') {
            let start = s + gt + 1;
            if let Some(end) = lower[start..].find("</title>") {
                return decode_entities(html[start..start + end].trim());
            }
        }
    }
    String::new()
}

/// Rough but dependable HTML → plain text: drops scripts/styles/nav chrome,
/// turns block tags into line breaks, decodes common entities.
pub fn html_to_text(html: &str) -> String {
    let lower = html.to_lowercase();
    let bytes = html.as_bytes();
    let mut out = String::with_capacity(html.len() / 3);
    let mut i = 0;
    let skip_tags = ["script", "style", "noscript", "svg", "head", "nav", "footer", "form", "iframe"];
    while i < bytes.len() {
        if bytes[i] == b'<' {
            // Comments
            if lower[i..].starts_with("<!--") {
                i = lower[i..].find("-->").map(|e| i + e + 3).unwrap_or(bytes.len());
                continue;
            }
            let end = match lower[i..].find('>') {
                Some(e) => i + e + 1,
                None => break,
            };
            let tag = lower[i + 1..end - 1]
                .trim_start_matches('/')
                .split(|c: char| c.is_whitespace() || c == '/' || c == '>')
                .next()
                .unwrap_or("")
                .to_string();
            let closing = lower[i + 1..].starts_with('/');
            if !closing && skip_tags.contains(&tag.as_str()) {
                let close = format!("</{tag}");
                i = lower[end..].find(&close).map(|p| end + p).unwrap_or(bytes.len());
                if let Some(e) = lower[i..].find('>') {
                    i += e + 1;
                }
                continue;
            }
            if matches!(
                tag.as_str(),
                "p" | "br" | "div" | "li" | "tr" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6"
                    | "section" | "article" | "header" | "table" | "ul" | "ol" | "blockquote"
            ) {
                out.push('\n');
                if tag == "li" && !closing {
                    out.push_str("- ");
                }
            } else if tag == "td" || tag == "th" {
                out.push_str(" | ");
            }
            i = end;
        } else {
            let next = lower[i..].find('<').map(|p| i + p).unwrap_or(bytes.len());
            out.push_str(&html[i..next]);
            i = next;
        }
    }
    let decoded = decode_entities(&out);
    // Collapse whitespace and blank lines.
    let mut cleaned = String::new();
    let mut blank = 0;
    for line in decoded.lines() {
        let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if line.is_empty() {
            blank += 1;
            if blank == 1 && !cleaned.is_empty() {
                cleaned.push('\n');
            }
        } else {
            blank = 0;
            cleaned.push_str(&line);
            cleaned.push('\n');
        }
    }
    cleaned.trim().to_string()
}

fn decode_entities(s: &str) -> String {
    let mut out = s
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&rsquo;", "'")
        .replace("&lsquo;", "'")
        .replace("&ldquo;", "\"")
        .replace("&rdquo;", "\"")
        .replace("&mdash;", "—")
        .replace("&ndash;", "–")
        .replace("&hellip;", "…");
    // Numeric entities like &#8217; or &#x2019;
    while let Some(start) = out.find("&#") {
        let Some(len) = out[start..].find(';') else { break };
        let code = &out[start + 2..start + len];
        let ch = if let Some(hex) = code.strip_prefix('x').or_else(|| code.strip_prefix('X')) {
            u32::from_str_radix(hex, 16).ok()
        } else {
            code.parse::<u32>().ok()
        }
        .and_then(char::from_u32);
        match ch {
            Some(c) if len <= 10 => out.replace_range(start..start + len + 1, &c.to_string()),
            _ => out.replace_range(start..start + 2, "& #"),
        }
    }
    out.replace("& #", "&#")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn alert_levels() {
        let mut u = Usage { month: "2026-12".into(), used: 740, limit: 1000, official: true, warned: 0, today: 3 };
        assert_eq!(u.pending_alert(), None);
        u.used = 760;
        assert_eq!(u.pending_alert(), Some(75));
        u.warned = 75;
        assert_eq!(u.pending_alert(), None);
        u.used = 1000;
        assert_eq!(u.pending_alert(), Some(100));
        assert_eq!(u.remaining(), 0);
    }
    #[test]
    fn strips_html() {
        let h = "<html><head><title>T &amp; Co</title><script>x=1</script></head><body><nav>menu</nav>\
                 <h1>Hello</h1><p>World&nbsp;&#8217;s <b>best</b></p><ul><li>one</li><li>two</li></ul>\
                 <!-- hidden --><footer>foot</footer></body></html>";
        assert_eq!(extract_title(h), "T & Co");
        let t = html_to_text(h);
        assert!(t.contains("Hello"));
        assert!(t.contains("World ’s best"));
        assert!(t.contains("- one"));
        assert!(!t.contains("x=1") && !t.contains("menu") && !t.contains("foot") && !t.contains("hidden"));
    }
}

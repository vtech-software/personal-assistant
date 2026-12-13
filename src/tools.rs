//! Live-data tools Jarvis can call: weather, stock quotes, crypto prices.
//! All services are free and need no API key.
//!   Weather: Open-Meteo (open-meteo.com)
//!   Stocks:  Yahoo Finance chart endpoint (unofficial, near real-time)
//!   Crypto:  Coinbase Exchange public market data

use serde_json::{json, Value};
use std::time::Duration;

const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) PersonalAssistant/0.2";

fn client() -> Result<reqwest::blocking::Client, String> {
    reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(15))
        .user_agent(UA)
        .build()
        .map_err(|e| e.to_string())
}

fn get_json(url: &str) -> Result<Value, String> {
    let resp = client()?
        .get(url)
        .send()
        .map_err(|e| format!("network error: {e}"))?;
    let status = resp.status();
    let body: Value = resp.json().unwrap_or(Value::Null);
    if !status.is_success() {
        return Err(format!("HTTP {status}: {body}"));
    }
    Ok(body)
}

fn enc(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            b' ' => out.push_str("%20"),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Tool definitions sent to Ollama.
pub fn definitions() -> Value {
    let mut defs = json!([
        {
            "type": "function",
            "function": {
                "name": "get_weather",
                "description": "Get current weather and a 5-day forecast for a place. Use for any question about weather, temperature, rain or wind.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "location": { "type": "string", "description": "City, optionally with state or country, e.g. 'Belton, TX' or 'London, UK'" }
                    },
                    "required": ["location"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "get_stock_quote",
                "description": "Get the latest stock, ETF or index quote: price, change, day range, volume. Use for any question about a stock price.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "symbols": { "type": "array", "items": { "type": "string" }, "description": "Ticker symbols, e.g. ['AAPL','MSFT','^GSPC']" }
                    },
                    "required": ["symbols"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "get_crypto_price",
                "description": "Get the live price and 24-hour stats for cryptocurrencies from Coinbase. Use for any question about crypto prices.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "symbols": { "type": "array", "items": { "type": "string" }, "description": "Crypto symbols, e.g. ['BTC','ETH','SOL']" }
                    },
                    "required": ["symbols"]
                }
            }
        }
    ]);
    defs.as_array_mut().unwrap().push(json!({
        "type": "function",
        "function": {
            "name": "read_webpage",
            "description": "Open a web page and return its main text. Use it to read a page found with web_search, or a link the user gives.",
            "parameters": {
                "type": "object",
                "properties": {
                    "url": { "type": "string", "description": "Full address starting with https://" }
                },
                "required": ["url"]
            }
        }
    }));
    if crate::web::search_enabled() {
        defs.as_array_mut().unwrap().push(json!({
            "type": "function",
            "function": {
                "name": "web_search",
                "description": "Search the internet. Use for general research, current events, news, facts that may have changed, products, how-to questions, or anything you are not sure about. Returns titles, links and snippets; use read_webpage on the best links for details.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "query": { "type": "string", "description": "Search words, like a Google search" },
                        "topic": { "type": "string", "enum": ["general", "news"], "description": "Use 'news' for recent events" },
                        "max_results": { "type": "integer", "description": "1-10, default 6" }
                    },
                    "required": ["query"]
                }
            }
        }));
    }
    if crate::market::enabled() {
        defs.as_array_mut().unwrap().push(crate::market::definition());
    }
    if crate::recall::ready() {
        defs.as_array_mut().unwrap().push(json!({
            "type": "function",
            "function": {
                "name": "search_past_chats",
                "description": "Search the user's earlier conversations with you by meaning. Use when they refer to something discussed before (\"what did we decide about…\", \"remember when…\", \"last time\").",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "query": { "type": "string", "description": "What to look for, in plain words" }
                    },
                    "required": ["query"]
                }
            }
        }));
    }
    if crate::google::is_connected() {
        let list = defs.as_array_mut().unwrap();
        list.push(json!({
            "type": "function",
            "function": {
                "name": "get_calendar_events",
                "description": "List events from the user's Google Calendar. Use for questions about their schedule, appointments, meetings or what they have coming up.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "start_date": { "type": "string", "description": "First day to include, YYYY-MM-DD. Omit to start from now." },
                        "days": { "type": "integer", "description": "How many days to include (1-90). Default 7." },
                        "search": { "type": "string", "description": "Optional text to match in event titles/descriptions, e.g. 'dentist'." }
                    }
                }
            }
        }));
        list.push(json!({
            "type": "function",
            "function": {
                "name": "search_contacts",
                "description": "Look up people in the user's Google Contacts by name, email or phone. Returns phones, emails, addresses, birthdays.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "query": { "type": "string", "description": "Name, email or phone to search for" }
                    },
                    "required": ["query"]
                }
            }
        }));
    }
    defs
}

/// Human-friendly label shown in the status bar while a tool runs.
pub fn label(name: &str) -> &'static str {
    match name {
        "get_weather" => "Checking the weather…",
        "get_stock_quote" => "Getting stock quotes…",
        "get_crypto_price" => "Getting crypto prices…",
        "get_calendar_events" => "Checking your calendar…",
        "search_contacts" => "Searching your contacts…",
        "web_search" => "Searching the web…",
        "read_webpage" => "Reading a web page…",
        "search_past_chats" => "Searching past chats…",
        "get_market_rundown" => "Updating your portfolio and forecasts…",
        _ => "Working…",
    }
}

/// Runs a tool and returns its result as JSON text for the model.
pub fn execute(name: &str, args: &Value) -> String {
    let result = match name {
        "get_weather" => weather(args["location"].as_str().unwrap_or("")),
        "get_stock_quote" => Ok(stocks(&string_list(&args["symbols"]))),
        "get_crypto_price" => Ok(crypto(&string_list(&args["symbols"]))),
        "get_calendar_events" => crate::google::calendar_events(args),
        "search_contacts" => crate::google::search_contacts(args),
        "web_search" => crate::web::search(args),
        "read_webpage" => crate::web::read_page(args),
        "search_past_chats" => crate::recall::tool(crate::ollama::BASE, args),
        "get_market_rundown" => crate::market::rundown(args["update"].as_bool().unwrap_or(true)),
        other => Err(format!("unknown tool {other}")),
    };
    match result {
        Ok(v) => v.to_string(),
        Err(e) => json!({ "error": e }).to_string(),
    }
}

/// Accepts ["A","B"], "A,B" or "A".
fn string_list(v: &Value) -> Vec<String> {
    match v {
        Value::Array(a) => a.iter().filter_map(|x| x.as_str()).map(|s| s.trim().to_string()).collect(),
        Value::String(s) => s.split(',').map(|x| x.trim().to_string()).collect(),
        _ => vec![],
    }
    .into_iter()
    .filter(|s| !s.is_empty())
    .take(10)
    .collect()
}

// ---------------------------------------------------------------- weather

const US_STATES: &[(&str, &str)] = &[
    ("AL", "Alabama"), ("AK", "Alaska"), ("AZ", "Arizona"), ("AR", "Arkansas"), ("CA", "California"),
    ("CO", "Colorado"), ("CT", "Connecticut"), ("DE", "Delaware"), ("FL", "Florida"), ("GA", "Georgia"),
    ("HI", "Hawaii"), ("ID", "Idaho"), ("IL", "Illinois"), ("IN", "Indiana"), ("IA", "Iowa"),
    ("KS", "Kansas"), ("KY", "Kentucky"), ("LA", "Louisiana"), ("ME", "Maine"), ("MD", "Maryland"),
    ("MA", "Massachusetts"), ("MI", "Michigan"), ("MN", "Minnesota"), ("MS", "Mississippi"), ("MO", "Missouri"),
    ("MT", "Montana"), ("NE", "Nebraska"), ("NV", "Nevada"), ("NH", "New Hampshire"), ("NJ", "New Jersey"),
    ("NM", "New Mexico"), ("NY", "New York"), ("NC", "North Carolina"), ("ND", "North Dakota"), ("OH", "Ohio"),
    ("OK", "Oklahoma"), ("OR", "Oregon"), ("PA", "Pennsylvania"), ("RI", "Rhode Island"), ("SC", "South Carolina"),
    ("SD", "South Dakota"), ("TN", "Tennessee"), ("TX", "Texas"), ("UT", "Utah"), ("VT", "Vermont"),
    ("VA", "Virginia"), ("WA", "Washington"), ("WV", "West Virginia"), ("WI", "Wisconsin"), ("WY", "Wyoming"),
    ("DC", "District of Columbia"),
];

fn weather_text(code: i64) -> &'static str {
    match code {
        0 => "clear sky",
        1 => "mainly clear",
        2 => "partly cloudy",
        3 => "overcast",
        45 | 48 => "fog",
        51 | 53 | 55 => "drizzle",
        56 | 57 => "freezing drizzle",
        61 => "light rain",
        63 => "rain",
        65 => "heavy rain",
        66 | 67 => "freezing rain",
        71 => "light snow",
        73 => "snow",
        75 => "heavy snow",
        77 => "snow grains",
        80..=82 => "rain showers",
        85 | 86 => "snow showers",
        95 => "thunderstorm",
        96 | 99 => "thunderstorm with hail",
        _ => "unknown",
    }
}

pub fn weather(location: &str) -> Result<Value, String> {
    let location = location.trim();
    if location.is_empty() {
        return Err("no location given".into());
    }
    let mut parts = location.splitn(2, ',');
    let city = parts.next().unwrap_or("").trim();
    let region = parts.next().map(|s| s.trim().to_lowercase()).unwrap_or_default();
    let region_full = US_STATES
        .iter()
        .find(|(ab, _)| ab.eq_ignore_ascii_case(&region))
        .map(|(_, full)| full.to_lowercase())
        .unwrap_or_else(|| region.clone());

    let geo = get_json(&format!(
        "https://geocoding-api.open-meteo.com/v1/search?name={}&count=10&language=en&format=json",
        enc(city)
    ))?;
    let results = geo["results"].as_array().cloned().unwrap_or_default();
    if results.is_empty() {
        return Err(format!("could not find a place named '{location}'"));
    }
    let place = if region.is_empty() {
        results[0].clone()
    } else {
        results
            .iter()
            .find(|r| {
                let admin = r["admin1"].as_str().unwrap_or("").to_lowercase();
                let country = r["country"].as_str().unwrap_or("").to_lowercase();
                let cc = r["country_code"].as_str().unwrap_or("").to_lowercase();
                admin == region_full || country == region_full || cc == region
                    || (region_full.len() > 2 && (admin.contains(&region_full) || country.contains(&region_full)))
            })
            .cloned()
            .unwrap_or_else(|| results[0].clone())
    };
    let lat = place["latitude"].as_f64().ok_or("bad geocode result")?;
    let lon = place["longitude"].as_f64().ok_or("bad geocode result")?;
    let name = format!(
        "{}, {}, {}",
        place["name"].as_str().unwrap_or(city),
        place["admin1"].as_str().unwrap_or(""),
        place["country"].as_str().unwrap_or("")
    );

    let wx = get_json(&format!(
        "https://api.open-meteo.com/v1/forecast?latitude={lat}&longitude={lon}\
         &current=temperature_2m,apparent_temperature,relative_humidity_2m,weather_code,wind_speed_10m,wind_gusts_10m,precipitation\
         &daily=weather_code,temperature_2m_max,temperature_2m_min,precipitation_probability_max,sunrise,sunset\
         &temperature_unit=fahrenheit&wind_speed_unit=mph&precipitation_unit=inch&timezone=auto&forecast_days=5"
    ))?;
    let c = &wx["current"];
    let d = &wx["daily"];
    let mut days = Vec::new();
    if let Some(dates) = d["time"].as_array() {
        for (i, date) in dates.iter().enumerate() {
            days.push(json!({
                "date": date,
                "conditions": weather_text(d["weather_code"][i].as_i64().unwrap_or(-1)),
                "high_f": d["temperature_2m_max"][i],
                "low_f": d["temperature_2m_min"][i],
                "chance_of_rain_pct": d["precipitation_probability_max"][i],
                "sunrise": d["sunrise"][i],
                "sunset": d["sunset"][i],
            }));
        }
    }
    Ok(json!({
        "location": name,
        "as_of_local_time": c["time"],
        "current": {
            "conditions": weather_text(c["weather_code"].as_i64().unwrap_or(-1)),
            "temperature_f": c["temperature_2m"],
            "feels_like_f": c["apparent_temperature"],
            "humidity_pct": c["relative_humidity_2m"],
            "wind_mph": c["wind_speed_10m"],
            "gusts_mph": c["wind_gusts_10m"],
            "precipitation_in": c["precipitation"],
        },
        "forecast": days,
        "source": "Open-Meteo"
    }))
}

// ---------------------------------------------------------------- stocks

pub fn stocks(symbols: &[String]) -> Value {
    if symbols.is_empty() {
        return json!({ "error": "no symbols given" });
    }
    let quotes: Vec<Value> = symbols.iter().map(|s| stock_one(s)).collect();
    json!({ "quotes": quotes, "source": "Yahoo Finance (may be delayed up to 15 min for some exchanges)" })
}

fn stock_one(symbol: &str) -> Value {
    let sym = symbol.trim().to_uppercase();
    let url = format!(
        "https://query1.finance.yahoo.com/v8/finance/chart/{}?range=1d&interval=5m",
        enc(&sym)
    );
    let data = match get_json(&url) {
        Ok(d) => d,
        Err(e) => return json!({ "symbol": sym, "error": e }),
    };
    let m = &data["chart"]["result"][0]["meta"];
    let price = m["regularMarketPrice"].as_f64();
    let prev = m["chartPreviousClose"].as_f64().or(m["previousClose"].as_f64());
    let Some(price) = price else {
        return json!({ "symbol": sym, "error": "symbol not found" });
    };
    let (change, pct) = match prev {
        Some(p) if p != 0.0 => (Some(round2(price - p)), Some(round2((price - p) / p * 100.0))),
        _ => (None, None),
    };
    let time = m["regularMarketTime"]
        .as_i64()
        .and_then(|t| chrono::DateTime::from_timestamp(t, 0))
        .map(|t| t.with_timezone(&chrono::Local).format("%b %-d %-I:%M %p").to_string());
    json!({
        "symbol": sym,
        "name": m["longName"].as_str().or(m["shortName"].as_str()),
        "price": round2(price),
        "currency": m["currency"],
        "change": change,
        "change_pct": pct,
        "previous_close": prev,
        "day_high": m["regularMarketDayHigh"],
        "day_low": m["regularMarketDayLow"],
        "volume": m["regularMarketVolume"],
        "52wk_high": m["fiftyTwoWeekHigh"],
        "52wk_low": m["fiftyTwoWeekLow"],
        "exchange": m["fullExchangeName"].as_str().or(m["exchangeName"].as_str()),
        "last_trade_time": time,
    })
}

// ---------------------------------------------------------------- crypto

pub fn crypto(symbols: &[String]) -> Value {
    if symbols.is_empty() {
        return json!({ "error": "no symbols given" });
    }
    let prices: Vec<Value> = symbols.iter().map(|s| crypto_one(s)).collect();
    json!({ "prices": prices, "source": "Coinbase Exchange (live)" })
}

fn crypto_one(symbol: &str) -> Value {
    let sym = symbol.trim().to_uppercase();
    let pair = if sym.contains('-') { sym.clone() } else { format!("{sym}-USD") };
    let data = match get_json(&format!(
        "https://api.exchange.coinbase.com/products/{}/stats",
        enc(&pair)
    )) {
        Ok(d) => d,
        Err(_) => return json!({ "symbol": sym, "error": format!("{pair} is not traded on Coinbase") }),
    };
    let f = |k: &str| data[k].as_str().and_then(|s| s.parse::<f64>().ok());
    let last = f("last");
    let open = f("open");
    let pct = match (last, open) {
        (Some(l), Some(o)) if o != 0.0 => Some(round2((l - o) / o * 100.0)),
        _ => None,
    };
    json!({
        "pair": pair,
        "price_usd": last,
        "change_24h_pct": pct,
        "high_24h": f("high"),
        "low_24h": f("low"),
        "volume_24h": f("volume"),
    })
}

fn round2(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

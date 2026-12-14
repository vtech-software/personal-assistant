// Phone access: a small built-in web server with a phone-friendly chat page.
// It listens on this PC only (127.0.0.1); Tailscale ("tailscale serve") makes it reachable,
// encrypted, from the user's own phone and nowhere else.
// © 2026 V-tech Software LLC. Licensed under the MIT License.

use crate::db::Db;
use crate::ollama::{self, ChatMsg, Event};
use eframe::egui;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Mutex, OnceLock};

/// Port the page is served on (local only; Tailscale forwards to it).
pub const PORT: u16 = 8765;
/// Same history length the desktop window sends.
const HISTORY_LIMIT: usize = 40;

const PAGE: &str = include_str!("phone.html");
const ICON: &[u8] = include_bytes!("../assets/app_icon.png");

/// What the chat needs from the desktop app, refreshed by the app every few seconds.
#[derive(Clone, Default)]
pub struct Snapshot {
    pub enabled: bool,
    pub pin: String,
    pub assistant_name: String,
    pub model: String,
    pub use_tools: bool,
    pub system_prompt: String,
}

static SNAP: OnceLock<Mutex<Snapshot>> = OnceLock::new();
static CTX: OnceLock<egui::Context> = OnceLock::new();
/// The phone changed chats or memory: the desktop window should reload its lists.
pub static CHANGED: AtomicBool = AtomicBool::new(false);
/// The phone said "go to sleep" (models unloaded) / asked something (model loading again).
pub static SLEPT: AtomicBool = AtomicBool::new(false);
pub static WOKE: AtomicBool = AtomicBool::new(false);

fn snap() -> Snapshot {
    SNAP.get_or_init(Default::default).lock().map(|s| s.clone()).unwrap_or_default()
}

pub fn update(s: Snapshot) {
    if let Ok(mut g) = SNAP.get_or_init(Default::default).lock() {
        *g = s;
    }
}

fn poke() {
    CHANGED.store(true, Ordering::SeqCst);
    if let Some(c) = CTX.get() {
        c.request_repaint();
    }
}

/// Starts the server once, in the background. Returns an error text if the port is taken.
pub fn start(ctx: egui::Context) -> Result<(), String> {
    let _ = CTX.set(ctx);
    let server = tiny_http::Server::http(("127.0.0.1", PORT))
        .map_err(|e| format!("Phone access could not start on port {PORT}: {e}"))?;
    std::thread::spawn(move || {
        for req in server.incoming_requests() {
            std::thread::spawn(move || handle(req));
        }
    });
    Ok(())
}

// ------------------------------------------------------------ requests

fn handle(mut req: tiny_http::Request) {
    let s = snap();
    let url = req.url().to_string();
    let path = url.split('?').next().unwrap_or("").to_string();
    let method = req.method().as_str().to_string();

    // The page itself and its icons are always served; the API needs access to be on (and the PIN).
    match (method.as_str(), path.as_str()) {
        ("GET", "/") | ("GET", "/index.html") => {
            return respond(req, 200, "text/html; charset=utf-8", PAGE.as_bytes().to_vec());
        }
        ("GET", "/icon.png") | ("GET", "/apple-touch-icon.png") => {
            return respond(req, 200, "image/png", ICON.to_vec());
        }
        ("GET", "/manifest.webmanifest") => {
            let m = json!({
                "name": s.assistant_name, "short_name": s.assistant_name,
                "start_url": "/", "display": "standalone",
                "background_color": "#0E1320", "theme_color": "#0E1320",
                "icons": [{ "src": "/icon.png", "sizes": "256x256", "type": "image/png" }]
            });
            return respond(req, 200, "application/manifest+json", m.to_string().into_bytes());
        }
        _ => {}
    }
    if !path.starts_with("/api/") {
        return respond(req, 404, "text/plain", b"Not found".to_vec());
    }
    if !s.enabled {
        return json_err(req, 403, "Phone access is turned off in Jarvis Settings on your PC.");
    }
    if !s.pin.is_empty() {
        let given = req
            .headers()
            .iter()
            .find(|h| h.field.equiv("X-Pin"))
            .map(|h| h.value.as_str().to_string())
            .unwrap_or_default();
        if given.trim() != s.pin.trim() {
            return json_err(req, 401, "PIN needed");
        }
    }

    let db = match Db::open() {
        Ok(d) => d,
        Err(e) => return json_err(req, 500, &format!("Database error: {e}")),
    };
    match (method.as_str(), path.as_str()) {
        ("GET", "/api/info") => respond_json(req, json!({ "name": s.assistant_name, "model": s.model })),
        ("GET", "/api/chats") => {
            let list: Vec<Value> = db
                .conversations()
                .unwrap_or_default()
                .into_iter()
                .take(100)
                .map(|c| json!({ "id": c.id, "title": c.title, "created": c.created_at }))
                .collect();
            respond_json(req, json!(list))
        }
        ("GET", p) if p.starts_with("/api/chat/") => {
            let id: i64 = p["/api/chat/".len()..].parse().unwrap_or(-1);
            let msgs: Vec<Value> = db
                .messages(id)
                .unwrap_or_default()
                .into_iter()
                .filter(|m| m.role == "user" || m.role == "assistant")
                .map(|m| json!({ "role": m.role, "content": m.content }))
                .collect();
            respond_json(req, json!(msgs))
        }
        ("POST", "/api/send") => {
            let mut body = String::new();
            let _ = req.as_reader().take(200_000).read_to_string(&mut body);
            let v: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
            let text = v["text"].as_str().unwrap_or("").trim().to_string();
            let chat = v["chat"].as_i64();
            if text.is_empty() {
                return json_err(req, 400, "Empty message");
            }
            send(req, db, s, chat, text);
        }
        _ => json_err(req, 404, "Unknown request"),
    }
}

/// Answers one message, streaming the reply back as lines of JSON.
fn send(req: tiny_http::Request, db: Db, s: Snapshot, chat: Option<i64>, text: String) {
    let mut out = Stream::open(req);

    // /remember works the same as on the PC.
    if text.to_lowercase().starts_with("/remember") {
        let fact = text["/remember".len()..].trim().trim_start_matches(':').trim().to_string();
        let reply = if fact.is_empty() {
            "Type a fact after /remember.".to_string()
        } else if db.add_fact(&fact).is_ok() {
            poke();
            format!("Saved to memory: {fact}")
        } else {
            "Couldn't save that.".to_string()
        };
        out.line(json!({ "c": reply }));
        out.line(json!({ "done": true }));
        return;
    }

    // "go to sleep" frees the video card, exactly like on the PC.
    if ollama::is_sleep_command(&text, &s.assistant_name) {
        let reply = match ollama::unload_all(ollama::BASE) {
            Ok(mb) => {
                SLEPT.store(true, Ordering::SeqCst);
                poke();
                if mb > 0 {
                    format!("Going to sleep. Freed {} of video memory. Ask me anything to wake me.", crate::gpu::gb(mb))
                } else {
                    "Going to sleep. The video memory is free. Ask me anything to wake me.".to_string()
                }
            }
            Err(e) => format!("Couldn't go to sleep: {e}"),
        };
        out.line(json!({ "c": reply }));
        out.line(json!({ "done": true }));
        return;
    }
    WOKE.store(true, Ordering::SeqCst);

    let conv = match chat {
        Some(id) if id > 0 => id,
        _ => {
            let title: String = text.chars().take(40).collect();
            match db.new_conversation(&title) {
                Ok(id) => id,
                Err(e) => {
                    out.line(json!({ "error": format!("Database error: {e}") }));
                    return;
                }
            }
        }
    };
    out.line(json!({ "chat": conv }));
    let _ = db.add_message(conv, "user", &text, "");
    poke();

    let history = db.messages(conv).unwrap_or_default();
    let mut payload = vec![ChatMsg { role: "system".into(), content: s.system_prompt.clone() }];
    let start = history.len().saturating_sub(HISTORY_LIMIT);
    payload.extend(history[start..].iter().map(|m| ChatMsg { role: m.role.clone(), content: m.content.clone() }));

    let (tx, rx) = channel();
    let ctx = CTX.get().cloned().unwrap_or_default();
    // Phone questions get the quick answer (no hidden "thinking" step), like voice questions.
    ollama::stream_chat(ollama::BASE.into(), s.model.clone(), payload, s.use_tools, true, tx, ctx);

    let mut reply = String::new();
    let mut tools: Vec<String> = Vec::new();
    for ev in rx {
        match ev {
            Event::Chunk(t) => {
                reply.push_str(&t);
                if !out.line(json!({ "c": t })) {
                    // The phone went away; keep collecting so the answer is still saved.
                }
            }
            Event::Clear => {
                reply.clear();
                out.line(json!({ "clear": true }));
            }
            Event::Status(st) => {
                out.line(json!({ "s": st }));
            }
            Event::Tool(name) => tools.push(name),
            Event::Done => {
                let r = reply.trim();
                if !r.is_empty() {
                    let _ = db.add_message(conv, "assistant", r, &tools.join(","));
                }
                poke();
                out.line(json!({ "done": true }));
                return;
            }
            Event::Error(e) => {
                poke();
                out.line(json!({ "error": e }));
                return;
            }
        }
    }
}

// ------------------------------------------------------------ responses

fn respond(req: tiny_http::Request, code: u16, mime: &str, body: Vec<u8>) {
    let header = tiny_http::Header::from_bytes(&b"Content-Type"[..], mime.as_bytes()).unwrap();
    let nocache = tiny_http::Header::from_bytes(&b"Cache-Control"[..], &b"no-store"[..]).unwrap();
    let resp = tiny_http::Response::from_data(body).with_status_code(code).with_header(header).with_header(nocache);
    let _ = req.respond(resp);
}

fn respond_json(req: tiny_http::Request, v: Value) {
    respond(req, 200, "application/json", v.to_string().into_bytes());
}

fn json_err(req: tiny_http::Request, code: u16, msg: &str) {
    respond(req, code, "application/json", json!({ "error": msg }).to_string().into_bytes());
}

/// A streamed reply: one JSON object per line, sent as soon as it is ready.
struct Stream {
    w: Box<dyn Write + Send>,
    ok: bool,
}

impl Stream {
    fn open(req: tiny_http::Request) -> Self {
        let mut w = req.into_writer();
        let ok = w
            .write_all(
                b"HTTP/1.1 200 OK\r\nContent-Type: application/x-ndjson; charset=utf-8\r\n\
                  Cache-Control: no-store\r\nX-Accel-Buffering: no\r\nTransfer-Encoding: chunked\r\n\
                  Connection: close\r\n\r\n",
            )
            .and_then(|_| w.flush())
            .is_ok();
        Stream { w, ok }
    }

    /// Sends one line; returns false once the phone has disconnected.
    fn line(&mut self, v: Value) -> bool {
        if !self.ok {
            return false;
        }
        let mut data = v.to_string();
        data.push('\n');
        let chunk = format!("{:x}\r\n{}\r\n", data.len(), data);
        self.ok = self.w.write_all(chunk.as_bytes()).and_then(|_| self.w.flush()).is_ok();
        self.ok
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        if self.ok {
            let _ = self.w.write_all(b"0\r\n\r\n");
            let _ = self.w.flush();
        }
    }
}

/// The Tailscale command that publishes the page to the user's own devices.
pub fn serve_command() -> String {
    format!("tailscale serve --bg {PORT}")
}

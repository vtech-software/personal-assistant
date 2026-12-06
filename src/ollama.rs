//! Minimal Ollama client: list installed models and stream a chat reply,
//! running any tools the model asks for along the way.

use crate::tools;
use eframe::egui;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader};
use std::sync::mpsc::Sender;
use std::time::Duration;

/// Max model→tool→model rounds per user message.
const MAX_TOOL_ROUNDS: usize = 5;

#[derive(Serialize, Clone)]
pub struct ChatMsg {
    pub role: String,
    pub content: String,
}

pub enum Event {
    Chunk(String),
    /// Throw away text streamed so far (the model switched to calling a tool).
    Clear,
    Status(String),
    Done,
    Error(String),
}

#[derive(Deserialize)]
struct StreamLine {
    message: Option<StreamMsg>,
    done: Option<bool>,
    error: Option<String>,
}

#[derive(Deserialize)]
struct StreamMsg {
    content: Option<String>,
    tool_calls: Option<Vec<Value>>,
}

pub fn list_models(base: &str) -> Result<Vec<String>, String> {
    #[derive(Deserialize)]
    struct Tags {
        models: Vec<Tag>,
    }
    #[derive(Deserialize)]
    struct Tag {
        name: String,
    }
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(3))
        .build()
        .map_err(|e| e.to_string())?;
    let tags: Tags = client
        .get(format!("{base}/api/tags"))
        .send()
        .map_err(|_| "Ollama is not running (start the Ollama app)".to_string())?
        .json()
        .map_err(|e| e.to_string())?;
    let mut names: Vec<String> = tags.models.into_iter().map(|t| t.name).collect();
    names.sort();
    Ok(names)
}

/// Streams the reply on a background thread, sending events through `tx`.
pub fn stream_chat(
    base: String,
    model: String,
    messages: Vec<ChatMsg>,
    use_tools: bool,
    tx: Sender<Event>,
    ctx: egui::Context,
) {
    std::thread::spawn(move || {
        let send = |ev: Event| {
            let _ = tx.send(ev);
            ctx.request_repaint();
        };
        let result = (|| -> Result<(), String> {
            let client = reqwest::blocking::Client::builder()
                .timeout(None::<Duration>)
                .build()
                .map_err(|e| e.to_string())?;
            let mut convo: Vec<Value> = messages
                .iter()
                .map(|m| json!({ "role": m.role, "content": m.content }))
                .collect();

            for round in 0..=MAX_TOOL_ROUNDS {
                let mut body = json!({
                    "model": model,
                    "messages": convo,
                    "stream": true,
                    "options": { "num_ctx": 8192 }
                });
                // On the last round, withhold tools so the model must answer.
                if use_tools && round < MAX_TOOL_ROUNDS {
                    body["tools"] = tools::definitions();
                }
                let resp = client
                    .post(format!("{base}/api/chat"))
                    .json(&body)
                    .send()
                    .map_err(|_| "Could not reach Ollama. Is it running?".to_string())?;
                if !resp.status().is_success() {
                    let status = resp.status();
                    let text = resp.text().unwrap_or_default();
                    return Err(format!("Ollama error {status}: {text}"));
                }

                let mut content = String::new();
                let mut calls: Vec<Value> = Vec::new();
                for line in BufReader::new(resp).lines() {
                    let line = line.map_err(|e| e.to_string())?;
                    if line.trim().is_empty() {
                        continue;
                    }
                    let parsed: StreamLine =
                        serde_json::from_str(&line).map_err(|e| e.to_string())?;
                    if let Some(err) = parsed.error {
                        return Err(err);
                    }
                    if let Some(msg) = parsed.message {
                        if let Some(text) = msg.content {
                            if !text.is_empty() {
                                content.push_str(&text);
                                send(Event::Chunk(text));
                            }
                        }
                        if let Some(tc) = msg.tool_calls {
                            calls.extend(tc);
                        }
                    }
                    if parsed.done.unwrap_or(false) {
                        break;
                    }
                }

                if calls.is_empty() {
                    return Ok(());
                }

                // Run the requested tools, then go round again with the results.
                send(Event::Clear);
                convo.push(json!({ "role": "assistant", "content": content, "tool_calls": calls }));
                for call in &calls {
                    let name = call["function"]["name"].as_str().unwrap_or("").to_string();
                    let mut args = call["function"]["arguments"].clone();
                    if let Some(s) = args.as_str() {
                        args = serde_json::from_str(s).unwrap_or(Value::Null);
                    }
                    send(Event::Status(tools::label(&name).to_string()));
                    let output = tools::execute(&name, &args);
                    convo.push(json!({ "role": "tool", "tool_name": name, "content": output }));
                }
                send(Event::Status("Thinking…".into()));
            }
            Ok(())
        })();
        send(match result {
            Ok(()) => Event::Done,
            Err(e) => Event::Error(e),
        });
    });
}

//! Minimal Ollama client: list installed models and stream a chat reply,
//! running any tools the model asks for along the way.

use crate::tools;
use eframe::egui;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader};
use std::sync::mpsc::Sender;
use std::time::Duration;

/// Where Ollama listens on this PC.
pub const BASE: &str = "http://localhost:11434";

/// Keep the model loaded on the GPU between questions (reloading a big model takes several seconds).
const KEEP_ALIVE: &str = "60m";
/// Every request to the main model must use the same context size: when it changes,
/// Ollama reloads the whole model (about 7 seconds on this PC).
const NUM_CTX: u32 = 16384;

/// Max model→tool→model rounds per user message.
const MAX_TOOL_ROUNDS: usize = 8;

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
    /// A tool Jarvis just ran (for the "Searched the web" labels)
    Tool(String),
    Done,
    Error(String),
}

#[derive(Deserialize)]
struct StreamLine {
    message: Option<StreamMsg>,
    done: Option<bool>,
    error: Option<String>,
    // Timing figures Ollama sends with the last line (nanoseconds).
    load_duration: Option<u64>,
    prompt_eval_count: Option<u64>,
    prompt_eval_duration: Option<u64>,
    eval_count: Option<u64>,
    eval_duration: Option<u64>,
}

#[derive(Deserialize)]
struct StreamMsg {
    content: Option<String>,
    thinking: Option<String>,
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
    quick: bool,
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

            // `quick`: skip the model's hidden "thinking" step so the answer starts right away.
            let mut no_think = quick;
            for round in 0..=MAX_TOOL_ROUNDS {
                let asked = std::time::Instant::now();
                let resp = loop {
                    let mut body = json!({
                        "model": model,
                        "messages": convo,
                        "stream": true,
                        "keep_alive": KEEP_ALIVE,
                        "options": { "num_ctx": NUM_CTX }
                    });
                    if no_think {
                        body["think"] = json!(false);
                    }
                    // On the last round, withhold tools so the model must answer.
                    if use_tools && round < MAX_TOOL_ROUNDS {
                        body["tools"] = tools::definitions();
                    }
                    let resp = client
                        .post(format!("{base}/api/chat"))
                        .json(&body)
                        .send()
                        .map_err(|_| "Could not reach Ollama. Is it running?".to_string())?;
                    if resp.status().is_success() {
                        break resp;
                    }
                    let status = resp.status();
                    let text = resp.text().unwrap_or_default();
                    // A model without a thinking step may reject the setting: ask again without it.
                    if no_think && text.contains("think") {
                        no_think = false;
                        continue;
                    }
                    return Err(format!("Ollama error {status}: {text}"));
                };

                let mut content = String::new();
                let mut calls: Vec<Value> = Vec::new();
                let mut first_text: Option<f32> = None;
                let mut thinking_chars = 0usize;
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
                        thinking_chars += msg.thinking.as_deref().map(|t| t.chars().count()).unwrap_or(0);
                        if let Some(text) = msg.content {
                            if !text.is_empty() {
                                first_text.get_or_insert(asked.elapsed().as_secs_f32());
                                content.push_str(&text);
                                send(Event::Chunk(text));
                            }
                        }
                        if let Some(tc) = msg.tool_calls {
                            calls.extend(tc);
                        }
                    }
                    if parsed.done.unwrap_or(false) {
                        let secs = |ns: Option<u64>| ns.unwrap_or(0) as f64 / 1e9;
                        crate::tts::log(&format!(
                            "AI round {round}: first words after {:.1}s, done in {:.1}s (model {model}) | load {:.1}s, read {} tokens in {:.1}s, wrote {} tokens in {:.1}s, hidden thinking {} chars{}",
                            first_text.unwrap_or(-1.0),
                            asked.elapsed().as_secs_f32(),
                            secs(parsed.load_duration),
                            parsed.prompt_eval_count.unwrap_or(0),
                            secs(parsed.prompt_eval_duration),
                            parsed.eval_count.unwrap_or(0),
                            secs(parsed.eval_duration),
                            thinking_chars,
                            if no_think { ", quick mode" } else { "" },
                        ));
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
                    send(Event::Tool(name.clone()));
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

/// Vector embeddings for several texts at once (Ollama /api/embed).
pub fn embed(base: &str, model: &str, inputs: &[String]) -> Result<Vec<Vec<f32>>, String> {
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(120))
        .build()
        .map_err(|e| e.to_string())?;
    let resp = client
        .post(format!("{base}/api/embed"))
        .json(&json!({ "model": model, "input": inputs, "truncate": true }))
        .send()
        .map_err(|_| "Could not reach Ollama".to_string())?;
    let status = resp.status();
    let v: Value = resp.json().map_err(|e| e.to_string())?;
    if !status.is_success() {
        return Err(v["error"].as_str().unwrap_or("embedding failed").to_string());
    }
    let out: Vec<Vec<f32>> = v["embeddings"]
        .as_array()
        .ok_or("no embeddings returned")?
        .iter()
        .map(|e| {
            e.as_array()
                .map(|a| a.iter().filter_map(|x| x.as_f64()).map(|x| x as f32).collect())
                .unwrap_or_default()
        })
        .collect();
    if out.len() != inputs.len() {
        return Err("embedding count mismatch".into());
    }
    Ok(out)
}

/// One short, non-streaming answer (used for small background jobs).
pub fn complete(base: &str, model: &str, system: &str, user: &str, json_mode: bool) -> Result<String, String> {
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(180))
        .build()
        .map_err(|e| e.to_string())?;
    let mut body = json!({
        "model": model,
        "stream": false,
        "messages": [
            { "role": "system", "content": system },
            { "role": "user", "content": user }
        ],
        "keep_alive": KEEP_ALIVE,
        "think": false,
        "options": { "num_ctx": NUM_CTX, "temperature": 0.1 }
    });
    if json_mode {
        body["format"] = json!("json");
    }
    let mut v: Value = client
        .post(format!("{base}/api/chat"))
        .json(&body)
        .send()
        .map_err(|_| "Could not reach Ollama".to_string())?
        .json()
        .map_err(|e| e.to_string())?;
    // A model without a thinking step may reject "think": ask again without it.
    if v["error"].as_str().map(|e| e.contains("think")).unwrap_or(false) {
        body.as_object_mut().map(|o| o.remove("think"));
        v = client
            .post(format!("{base}/api/chat"))
            .json(&body)
            .send()
            .map_err(|_| "Could not reach Ollama".to_string())?
            .json()
            .map_err(|e| e.to_string())?;
    }
    if let Some(e) = v["error"].as_str() {
        return Err(e.to_string());
    }
    Ok(v["message"]["content"].as_str().unwrap_or("").trim().to_string())
}

/// Downloads a model through Ollama (blocking; can take minutes).
pub fn pull(base: &str, model: &str) -> Result<(), String> {
    let client = reqwest::blocking::Client::builder()
        .timeout(None::<Duration>)
        .build()
        .map_err(|e| e.to_string())?;
    let resp = client
        .post(format!("{base}/api/pull"))
        .json(&json!({ "model": model, "stream": false }))
        .send()
        .map_err(|_| "Could not reach Ollama".to_string())?;
    let v: Value = resp.json().map_err(|e| e.to_string())?;
    if let Some(e) = v["error"].as_str() {
        return Err(e.to_string());
    }
    Ok(())
}

/// Loads the model onto the GPU in the background so the first question doesn't wait for it.
pub fn warm_up(base: &str, model: &str) {
    let (base, model) = (base.to_string(), model.to_string());
    std::thread::spawn(move || {
        if let Ok(client) = reqwest::blocking::Client::builder().timeout(Duration::from_secs(300)).build() {
            let _ = client
                .post(format!("{base}/api/generate"))
                .json(&json!({ "model": model, "keep_alive": KEEP_ALIVE, "options": { "num_ctx": NUM_CTX } }))
                .send();
        }
    });
}

/// Unloads every model Ollama has loaded (chat model, search model, …) so the
/// video card memory is free for games. Returns the MB released.
/// The next question loads the model again by itself.
pub fn unload_all(base: &str) -> Result<u64, String> {
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| e.to_string())?;
    let ps: Value = client
        .get(format!("{base}/api/ps"))
        .send()
        .map_err(|_| "Could not reach Ollama".to_string())?
        .json()
        .map_err(|e| e.to_string())?;
    let mut freed_mb = 0;
    for m in ps["models"].as_array().cloned().unwrap_or_default() {
        let Some(name) = m["name"].as_str() else { continue };
        // keep_alive 0 = "unload now". Embedding models need /api/embed, chat models /api/generate;
        // try generate first and fall back.
        let ok = client
            .post(format!("{base}/api/generate"))
            .json(&json!({ "model": name, "keep_alive": 0 }))
            .send()
            .map(|r| r.status().is_success())
            .unwrap_or(false);
        if !ok {
            let _ = client
                .post(format!("{base}/api/embed"))
                .json(&json!({ "model": name, "input": [], "keep_alive": 0 }))
                .send();
        }
        freed_mb += m["size_vram"].as_u64().unwrap_or(0) / 1_048_576;
    }
    Ok(freed_mb)
}

/// "go to sleep", "Jarvis, go to sleep", "/sleep", … — typed or spoken.
/// `name` is the assistant's name so a typed "Jarvis, go to sleep" also counts.
pub fn is_sleep_command(text: &str, name: &str) -> bool {
    let t: String = text
        .chars()
        .map(|c| if c.is_alphanumeric() || c == '/' { c } else { ' ' })
        .collect::<String>()
        .to_lowercase();
    let name = name.to_lowercase();
    let words: Vec<&str> = t
        .split_whitespace()
        .filter(|w| !matches!(*w, "hey" | "ok" | "okay" | "please" | "now" | "jarvis") && *w != name)
        .collect();
    matches!(
        words.join(" ").as_str(),
        "/sleep" | "sleep" | "go to sleep" | "time to sleep" | "go sleep" | "goodnight" | "good night"
            | "free the gpu" | "free up the gpu" | "release the gpu" | "release memory" | "release the memory"
            | "release your memory" | "free up memory" | "gaming mode"
    )
}

#[cfg(test)]
mod sleep_tests {
    use super::is_sleep_command;

    #[test]
    fn hears_sleep() {
        assert!(is_sleep_command("Go to sleep.", "Jarvis"));
        assert!(is_sleep_command("Jarvis, go to sleep", "Jarvis"));
        assert!(is_sleep_command("Hey Jarvis go to sleep now", "Jarvis"));
        assert!(is_sleep_command("/sleep", "Jarvis"));
        assert!(is_sleep_command("Friday, release the GPU", "Friday"));
        assert!(!is_sleep_command("How much sleep should I get?", "Jarvis"));
        assert!(!is_sleep_command("Remind me to go to sleep at 10", "Jarvis"));
    }
}

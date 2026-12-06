//! Search past chats by meaning, using a small local embedding model in Ollama.
//! Every message gets a vector (a list of numbers describing its meaning); a
//! question is turned into a vector too and matched against them.

use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};

pub const EMBED_MODEL: &str = "nomic-embed-text";
/// Download size shown to the user.
pub const EMBED_SIZE: &str = "about 274 MB";
const BATCH: usize = 32;
const MAX_CHARS: usize = 2000;

/// Set by the app once it has seen the embedding model in Ollama.
static READY: AtomicBool = AtomicBool::new(false);

pub fn set_ready(ready: bool) {
    READY.store(ready, Ordering::Relaxed);
}

pub fn ready() -> bool {
    READY.load(Ordering::Relaxed)
}

pub fn model_installed(models: &[String]) -> bool {
    models.iter().any(|m| m == EMBED_MODEL || m.starts_with(&format!("{EMBED_MODEL}:")))
}

fn clip(s: &str) -> String {
    s.chars().take(MAX_CHARS).collect()
}

fn normalize(v: &mut [f32]) {
    let n = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if n > 0.0 {
        v.iter_mut().for_each(|x| *x /= n);
    }
}

/// Indexes up to one batch of messages that have no vector yet.
/// Returns how many were indexed (0 = all caught up).
pub fn index_some(base: &str) -> Result<usize, String> {
    let db = crate::db::Db::open().map_err(|e| e.to_string())?;
    let todo = db.unindexed_messages(EMBED_MODEL, BATCH).map_err(|e| e.to_string())?;
    if todo.is_empty() {
        return Ok(0);
    }
    let inputs: Vec<String> = todo.iter().map(|(_, t)| format!("search_document: {}", clip(t))).collect();
    let vecs = crate::ollama::embed(base, EMBED_MODEL, &inputs)?;
    for ((id, _), mut v) in todo.iter().zip(vecs) {
        normalize(&mut v);
        db.store_vector(*id, EMBED_MODEL, &v).map_err(|e| e.to_string())?;
    }
    Ok(todo.len())
}

#[derive(Clone, Debug)]
pub struct Hit {
    pub conversation_id: i64,
    pub title: String,
    #[allow(dead_code)]
    pub role: String,
    pub snippet: String,
    pub date: String,
    pub score: f32,
}

/// Best matches for `query`, at most one per chat.
pub fn search(base: &str, query: &str, k: usize) -> Result<Vec<Hit>, String> {
    let mut q = crate::ollama::embed(base, EMBED_MODEL, &[format!("search_query: {}", clip(query))])?
        .pop()
        .ok_or("no vector for the question")?;
    normalize(&mut q);
    let db = crate::db::Db::open().map_err(|e| e.to_string())?;
    let rows = db.all_vectors(EMBED_MODEL).map_err(|e| e.to_string())?;
    let mut hits: Vec<Hit> = rows
        .into_iter()
        .filter(|r| r.5.len() == q.len())
        .map(|(cid, title, role, text, date, v)| Hit {
            conversation_id: cid,
            title,
            role,
            snippet: snippet(&text),
            date: date.chars().take(10).collect(),
            score: v.iter().zip(&q).map(|(a, b)| a * b).sum(),
        })
        .collect();
    hits.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal));
    let mut seen = std::collections::HashSet::new();
    hits.retain(|h| seen.insert(h.conversation_id));
    hits.truncate(k);
    // Drop weak matches so unrelated chats don't show up.
    hits.retain(|h| h.score > 0.45);
    Ok(hits)
}

fn snippet(text: &str) -> String {
    let one_line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut s: String = one_line.chars().take(160).collect();
    if one_line.chars().count() > 160 {
        s.push('…');
    }
    s
}

/// The `search_past_chats` tool for the model.
pub fn tool(base: &str, args: &Value) -> Result<Value, String> {
    if !ready() {
        return Err("Searching past chats is not set up yet (Settings → Search past chats).".into());
    }
    let query = args["query"].as_str().unwrap_or("").trim();
    if query.is_empty() {
        return Err("no search text given".into());
    }
    let hits = search(base, query, 5)?;
    let db = crate::db::Db::open().map_err(|e| e.to_string())?;
    let results: Vec<Value> = hits
        .iter()
        .map(|h| {
            // Give the model the matching chat's key messages, trimmed.
            let msgs = db.messages(h.conversation_id).unwrap_or_default();
            let excerpt: Vec<Value> = msgs
                .iter()
                .rev()
                .take(6)
                .rev()
                .map(|m| json!({ "role": m.role, "text": m.content.chars().take(600).collect::<String>() }))
                .collect();
            json!({ "chat": h.title, "date": h.date, "best_match": h.snippet, "messages": excerpt })
        })
        .collect();
    Ok(json!({ "query": query, "matches": results }))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn helpers() {
        let mut v = vec![3.0, 4.0];
        normalize(&mut v);
        assert!((v[0] - 0.6).abs() < 1e-6 && (v[1] - 0.8).abs() < 1e-6);
        assert!(model_installed(&["nomic-embed-text:latest".into()]));
        assert!(!model_installed(&["qwen3.5:27b".into()]));
        assert_eq!(snippet("a  b\nc"), "a b c");
    }

    /// Needs the stand-in Ollama on localhost:11434: cargo test -- --ignored
    #[test]
    #[ignore]
    fn index_and_search_end_to_end() {
        let dir = std::env::temp_dir().join(format!("jarvis-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::env::set_var("APPDATA", &dir);
        let db = crate::db::Db::open().unwrap();
        let a = db.new_conversation("Heat pump research").unwrap();
        db.add_message(a, "user", "Which heat pump is best for Central Texas summers?", "").unwrap();
        db.add_message(a, "assistant", "For hot summers pick a high SEER2 heat pump.", "").unwrap();
        let b = db.new_conversation("Dentist").unwrap();
        db.add_message(b, "user", "My dentist appointment is next Tuesday", "").unwrap();
        set_ready(true);
        let mut n = 0;
        while let Ok(k) = index_some(crate::ollama::BASE) {
            if k == 0 { break; }
            n += k;
        }
        assert_eq!(n, 3);
        assert_eq!(db.index_counts(EMBED_MODEL).unwrap(), (3, 3));
        let hits = search(crate::ollama::BASE, "best heat pump for summers", 5).unwrap();
        assert_eq!(hits[0].conversation_id, a);
        let tool_out = tool(crate::ollama::BASE, &json!({"query": "dentist appointment"})).unwrap();
        assert_eq!(tool_out["matches"][0]["chat"], "Dentist");
    }
}

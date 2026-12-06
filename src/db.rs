//! SQLite storage: conversations, messages, long-term facts and settings.

use rusqlite::{params, Connection, OptionalExtension, Result};
use std::path::PathBuf;

pub struct Db {
    conn: Connection,
}

#[derive(Clone)]
pub struct Conversation {
    pub id: i64,
    pub title: String,
    /// "YYYY-MM-DD HH:MM:SS" local time
    pub created_at: String,
}

#[derive(Clone)]
pub struct Message {
    pub role: String,
    pub content: String,
    /// Comma-separated tool names Jarvis used for this reply
    pub tools: String,
}

#[derive(Clone)]
pub struct Fact {
    pub id: i64,
    pub text: String,
}

/// %APPDATA%\PersonalAssistant\assistant.db
pub fn db_path() -> PathBuf {
    let base = std::env::var("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("."));
    let dir = base.join("PersonalAssistant");
    let _ = std::fs::create_dir_all(&dir);
    dir.join("assistant.db")
}

impl Db {
    pub fn open() -> Result<Self> {
        let conn = Connection::open(db_path())?;
        conn.execute_batch(
            "
            PRAGMA foreign_keys = ON;
            PRAGMA journal_mode = WAL;
            CREATE TABLE IF NOT EXISTS conversations (
                id         INTEGER PRIMARY KEY AUTOINCREMENT,
                title      TEXT NOT NULL,
                created_at TEXT NOT NULL DEFAULT (datetime('now','localtime'))
            );
            CREATE TABLE IF NOT EXISTS messages (
                id              INTEGER PRIMARY KEY AUTOINCREMENT,
                conversation_id INTEGER NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
                role            TEXT NOT NULL,
                content         TEXT NOT NULL,
                created_at      TEXT NOT NULL DEFAULT (datetime('now','localtime'))
            );
            CREATE INDEX IF NOT EXISTS idx_messages_conv ON messages(conversation_id, id);
            CREATE TABLE IF NOT EXISTS facts (
                id         INTEGER PRIMARY KEY AUTOINCREMENT,
                fact       TEXT NOT NULL,
                created_at TEXT NOT NULL DEFAULT (datetime('now','localtime'))
            );
            CREATE TABLE IF NOT EXISTS message_vectors (
                message_id INTEGER PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,
                model      TEXT NOT NULL,
                vec        BLOB NOT NULL
            );
            CREATE TABLE IF NOT EXISTS settings (
                key   TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );
            ",
        )?;
        // Upgrade older databases: add the tools column if missing.
        let has_tools: bool = conn
            .prepare("SELECT 1 FROM pragma_table_info('messages') WHERE name = 'tools'")?
            .exists([])?;
        if !has_tools {
            conn.execute_batch("ALTER TABLE messages ADD COLUMN tools TEXT NOT NULL DEFAULT ''")?;
        }
        Ok(Self { conn })
    }

    // ---- conversations ----
    pub fn new_conversation(&self, title: &str) -> Result<i64> {
        self.conn
            .execute("INSERT INTO conversations (title) VALUES (?1)", params![title])?;
        Ok(self.conn.last_insert_rowid())
    }

    #[allow(dead_code)]
    pub fn rename_conversation(&self, id: i64, title: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE conversations SET title = ?1 WHERE id = ?2",
            params![title, id],
        )?;
        Ok(())
    }

    pub fn delete_conversation(&self, id: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM conversations WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn conversations(&self) -> Result<Vec<Conversation>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, title, created_at FROM conversations ORDER BY id DESC")?;
        let rows = stmt.query_map([], |r| {
            Ok(Conversation {
                id: r.get(0)?,
                title: r.get(1)?,
                created_at: r.get(2)?,
            })
        })?;
        rows.collect()
    }

    // ---- messages ----
    pub fn messages(&self, conversation_id: i64) -> Result<Vec<Message>> {
        let mut stmt = self.conn.prepare(
            "SELECT role, content, tools FROM messages WHERE conversation_id = ?1 ORDER BY id",
        )?;
        let rows = stmt.query_map(params![conversation_id], |r| {
            Ok(Message {
                role: r.get(0)?,
                content: r.get(1)?,
                tools: r.get(2)?,
            })
        })?;
        rows.collect()
    }

    pub fn add_message(&self, conversation_id: i64, role: &str, content: &str, tools: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO messages (conversation_id, role, content, tools) VALUES (?1, ?2, ?3, ?4)",
            params![conversation_id, role, content, tools],
        )?;
        Ok(())
    }

    // ---- meaning search (vectors) ----
    /// Messages that have no vector yet for `model` (newest first).
    pub fn unindexed_messages(&self, model: &str, limit: usize) -> Result<Vec<(i64, String)>> {
        let mut stmt = self.conn.prepare(
            "SELECT m.id, m.content FROM messages m
             LEFT JOIN message_vectors v ON v.message_id = m.id AND v.model = ?1
             WHERE v.message_id IS NULL AND length(trim(m.content)) > 0
             ORDER BY m.id DESC LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![model, limit as i64], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect()
    }

    pub fn index_counts(&self, model: &str) -> Result<(i64, i64)> {
        let total: i64 = self.conn.query_row("SELECT count(*) FROM messages", [], |r| r.get(0))?;
        let done: i64 = self.conn.query_row(
            "SELECT count(*) FROM message_vectors WHERE model = ?1",
            params![model],
            |r| r.get(0),
        )?;
        Ok((done, total))
    }

    pub fn store_vector(&self, message_id: i64, model: &str, v: &[f32]) -> Result<()> {
        let bytes: Vec<u8> = v.iter().flat_map(|x| x.to_le_bytes()).collect();
        self.conn.execute(
            "INSERT OR REPLACE INTO message_vectors (message_id, model, vec) VALUES (?1, ?2, ?3)",
            params![message_id, model, bytes],
        )?;
        Ok(())
    }

    /// Every indexed message: (conversation id, chat title, role, text, date, vector).
    pub fn all_vectors(&self, model: &str) -> Result<Vec<(i64, String, String, String, String, Vec<f32>)>> {
        let mut stmt = self.conn.prepare(
            "SELECT m.conversation_id, c.title, m.role, m.content, m.created_at, v.vec
             FROM message_vectors v
             JOIN messages m ON m.id = v.message_id
             JOIN conversations c ON c.id = m.conversation_id
             WHERE v.model = ?1",
        )?;
        let rows = stmt.query_map(params![model], |r| {
            let blob: Vec<u8> = r.get(5)?;
            let vec = blob
                .chunks_exact(4)
                .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
                .collect();
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, vec))
        })?;
        rows.collect()
    }

    // ---- long-term facts ----
    pub fn facts(&self) -> Result<Vec<Fact>> {
        let mut stmt = self.conn.prepare("SELECT id, fact FROM facts ORDER BY id")?;
        let rows = stmt.query_map([], |r| {
            Ok(Fact {
                id: r.get(0)?,
                text: r.get(1)?,
            })
        })?;
        rows.collect()
    }

    pub fn add_fact(&self, text: &str) -> Result<()> {
        self.conn
            .execute("INSERT INTO facts (fact) VALUES (?1)", params![text])?;
        Ok(())
    }

    pub fn delete_fact(&self, id: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM facts WHERE id = ?1", params![id])?;
        Ok(())
    }

    // ---- settings ----
    pub fn get_setting(&self, key: &str) -> Option<String> {
        self.conn
            .query_row(
                "SELECT value FROM settings WHERE key = ?1",
                params![key],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten()
    }

    pub fn set_setting(&self, key: &str, value: &str) {
        let _ = self.conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        );
    }
}

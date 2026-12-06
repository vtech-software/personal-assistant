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
}

#[derive(Clone)]
pub struct Message {
    pub role: String,
    pub content: String,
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
            CREATE TABLE IF NOT EXISTS settings (
                key   TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );
            ",
        )?;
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
            .prepare("SELECT id, title FROM conversations ORDER BY id DESC")?;
        let rows = stmt.query_map([], |r| {
            Ok(Conversation {
                id: r.get(0)?,
                title: r.get(1)?,
            })
        })?;
        rows.collect()
    }

    // ---- messages ----
    pub fn messages(&self, conversation_id: i64) -> Result<Vec<Message>> {
        let mut stmt = self.conn.prepare(
            "SELECT role, content FROM messages WHERE conversation_id = ?1 ORDER BY id",
        )?;
        let rows = stmt.query_map(params![conversation_id], |r| {
            Ok(Message {
                role: r.get(0)?,
                content: r.get(1)?,
            })
        })?;
        rows.collect()
    }

    pub fn add_message(&self, conversation_id: i64, role: &str, content: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO messages (conversation_id, role, content) VALUES (?1, ?2, ?3)",
            params![conversation_id, role, content],
        )?;
        Ok(())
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

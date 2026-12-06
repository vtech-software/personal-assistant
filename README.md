# Personal Assistant

A private, local AI assistant for Windows: a chat window (Rust + egui) that talks to
Ollama on your GPU and keeps its memory in SQLite.

© 2026 V-tech Software LLC. All rights reserved.

## Setup

Double-click **Setup.cmd** in this folder (or run `powershell -ExecutionPolicy Bypass -File .\setup.ps1`).

This installs Ollama (via winget), downloads `qwen3.5:27b` (~17 GB, fits in 24 GB VRAM with
room for context), and builds the app. Then run:

```powershell
.\target\release\personal-assistant.exe
```

## Using it

- **Enter** sends, **Shift+Enter** adds a new line.
- **New chat** starts a conversation; right-click a chat in the list to delete it.
- **/remember <fact>** saves a permanent fact (e.g. `/remember my dentist is Dr. Lee`).
  Every chat sees these facts. View or remove them under **Memory**.
- **Model** dropdown lists every model installed in Ollama (`ollama pull <name>` to add more).
- **Settings** lets you rename the assistant.

## Live tools

Jarvis can look up live data (toggle in **Settings**). No API keys needed:

| Tool | Ask things like | Source |
| --- | --- | --- |
| Weather | "What's the weather in Belton this week?" | Open-Meteo |
| Stocks | "How is AAPL doing today?" | Yahoo Finance (unofficial; some exchanges delayed) |
| Crypto | "Price of BTC and ETH?" | Coinbase Exchange |

| Google Calendar | "What's on my calendar this week?" | Google Calendar API (read-only) |
| Google Contacts | "What's Mike's phone number?" | Google People API (read-only) |

Code: `src/tools.rs`, `src/google.rs`. After pulling new code, close Jarvis and double-click **Rebuild.cmd**.

## Connecting Google (one-time)

1. Google Cloud Console → create a project (e.g. "Jarvis").
2. APIs & Services → Library → enable **Google Calendar API** and **People API**.
3. Google Auth Platform (OAuth consent screen) → External → app name "Jarvis", your email →
   add yourself as a test user → then **Publish app** (In production) so sign-in doesn't expire every 7 days.
4. Clients (Credentials) → Create client → **Desktop app** → Download JSON (leave it in Downloads).
5. Jarvis → Settings → **Connect Google…** → sign in → on "Google hasn't verified this app" click
   Advanced → Go to Jarvis → Allow.

Files: `%APPDATA%\PersonalAssistant\google_client.json` and `google_token.json` (keep these private).

## Where things live

| What | Where |
| --- | --- |
| Database | `%APPDATA%\PersonalAssistant\assistant.db` |
| Code | `src/main.rs` (UI), `src/ollama.rs` (model API), `src/db.rs` (SQLite), `src/tools.rs` (live data) |

Database tables: `conversations`, `messages`, `facts`, `settings`.

## Next steps

Tools (weather, calendar, reminders), search over old chats, and voice — see the build plan doc.

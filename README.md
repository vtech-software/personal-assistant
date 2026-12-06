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

## The window

- **Left:** your chats (Today / Yesterday / Previous 7 days / Earlier) with search; Memory and Settings at the bottom.
- **Middle:** the conversation. Replies are formatted (headings, lists, tables, links) and show what Jarvis did, e.g. "Searched the web · 2", "Read 3 pages". A new chat starts with one-click suggestions.
- **Right (Live panel, show/hide in the header):** weather for your home town, your next Google Calendar events, a crypto/stock watchlist and your web search allowance. Refreshes every 15 minutes or with the refresh button. Set your name, home town and watchlist in Settings.

- **Bottom status bar:** AI model status (green = ready on your GPU), Google connection, chat and memory counts, and the app version. (Web search usage is in the Live panel.)
- **Extra Google calendars:** Settings → "Also show these calendars" (default `home`) adds calendars from Google's "Other calendars" list to the Live panel, the briefing and Jarvis's answers, each in its Google colour.

- **Window memory:** Jarvis reopens at the size and position you left it (and keeps your sidebar/panel widths). Saved in `%APPDATA%\Jarvis\data`; delete that folder to reset the layout.

- **Start with Windows:** on by default (Settings → Startup). Jarvis adds itself to your Windows startup apps, no admin needed; you'll also see it in Task Manager → Startup apps. If Jarvis opens before Ollama is ready, it keeps checking every 15 seconds and connects on its own.

- **Morning briefing:** the first time Jarvis starts each day (once the AI model is ready) it writes a briefing in a new chat: weather, today's and tomorrow's calendar, your watchlist, and up to 3 news topics (each uses one web search). The **Briefing** button makes one any time. Settings → Morning briefing.
- **Search past chats by meaning:** one-time download of the small `nomic-embed-text` model (about 274 MB) from Settings. Jarvis then indexes your messages in the background. Type in the chat search and press Enter for "Best matches", or ask "what did we decide about…?" and Jarvis looks it up itself.
- **Suggested memories:** after a reply, if you mentioned a lasting fact (a doctor, a pet, your truck…), a "Remember this?" bar appears. Nothing is saved unless you click Save. Sensitive items (passwords, account or ID numbers) are never suggested.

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
| Web search | "Research the best heat pumps for Central Texas" | Tavily (free key, 1,000 searches/month) |
| Read a page | "Summarize https://…" | Opens the page directly (no key needed) |
| Weather | "What's the weather in Belton this week?" | Open-Meteo |
| Stocks | "How is AAPL doing today?" | Yahoo Finance (unofficial; some exchanges delayed) |
| Crypto | "Price of BTC and ETH?" | Coinbase Exchange |

| Google Calendar | "What's on my calendar this week?" | Google Calendar API (read-only) |
| Google Contacts | "What's Mike's phone number?" | Google People API (read-only) |

Code: `src/tools.rs`, `src/google.rs`, `src/web.rs`.

Web search setup: get a free key at app.tavily.com (no credit card) and paste it in Settings → Web search. The key is saved in `%APPDATA%\PersonalAssistant\tavily_key.txt`.

Monthly usage: Jarvis reads your real count from Tavily after each search (and at startup), shows it in Settings, and pops up an alert at 75%, 90% and 100% of the monthly limit. At 100% it stops searching until the 1st. Usage is cached in `tavily_usage.json` in the same folder. After pulling new code, close Jarvis and double-click **Rebuild.cmd**.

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
| Icons | `assets/app.ico` (the .exe), `assets/app_icon.png` (window/taskbar), `assets/mark.png` (in-app logo) |
| Code | `src/main.rs` (UI), `src/ollama.rs` (model API), `src/db.rs` (SQLite), `src/tools.rs` (live data) |

Database tables: `conversations`, `messages`, `facts`, `settings`.

## Next steps

Tools (weather, calendar, reminders), search over old chats, and voice — see the build plan doc.

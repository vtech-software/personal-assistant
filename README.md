# Personal Assistant

A private, local AI assistant for Windows: a chat window (Rust + egui) that talks to
Ollama on your GPU and keeps its memory in SQLite.

© 2026 V-tech Software LLC. Licensed under the MIT License.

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
- **Right (Live panel, show/hide in the header):** weather for your home town, your next Google Calendar events, and a crypto/stock watchlist at the bottom. Refreshes every 15 minutes or with the refresh button. Set your name, home town and watchlist in Settings.

- **Bottom status bar:** AI model status (green = ready on your GPU), Google connection, a **video card memory meter** (used / total, refreshed every 3 seconds; hover it to see how much each AI model holds and the card's busy %), chat and memory counts, and the app version. The meter turns amber above 90%, and red above 97% or when part of an AI model has spilled onto the processor (answers get slower). (Web searches left this month show in the header; details in Settings.)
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
- **Go to sleep (free the video card for gaming):** type or say **"Jarvis, go to sleep"** (also `/sleep`, "Jarvis, release the GPU" or "gaming mode"). Jarvis unloads every Ollama model from the video card and beeps; the status line shows how much memory was freed. The microphone keeps listening (speech-to-text runs on the CPU), so the next question — typed or "Hey Jarvis, …" — wakes it. The first answer after waking takes a few extra seconds while the model loads again.

## Phone access (through Tailscale)

Use Jarvis from your iPhone anywhere, privately. Jarvis serves a phone-friendly chat page on this PC only (`127.0.0.1:8765`); **Tailscale** makes it reachable, encrypted, from your own devices and nobody else's.

One-time setup:
1. Install Tailscale on this PC (https://tailscale.com/download/windows) and on your phone, signed in with the **same account**.
2. In Command Prompt on this PC run: `tailscale serve --bg 8765`. It prints your private address, like `https://your-pc.your-tailnet.ts.net`. (If it asks you to enable HTTPS for your tailnet, open the link it shows and click Enable, then run the command again.)
3. On the phone, with Tailscale on, open that address in Safari and tap **Share → Add to Home Screen**.

What you get: the same chats, memory and live tools as the PC window (chats started on the phone show up on the PC and vice versa), `/remember`, "go to sleep", and an optional **read replies aloud** button. To talk instead of typing, use the 🎤 on the iPhone keyboard.

Settings → **Phone access**: turn it on or off, and set an optional PIN that the phone asks for once. The PC must be on and awake with Jarvis running.

Code: `src/phone.rs` (server), `src/phone.html` (the page).

## Voice ("Hey Jarvis")

Talk to Jarvis hands-free through your headset; typing still works the same.

- Say **"Hey Jarvis, what's on my calendar today?"** in one go, or say **"Hey Jarvis"**, wait for the beep, then ask (you have about 8 seconds).
- The chip next to "Live tools" shows what voice is doing: *Say "Hey Jarvis"* (waiting), *Hearing you…*, *Understanding…*, *Listening — go ahead*. Click it to turn listening off or on.
- Your words are turned into text on this PC by Whisper (whisper.cpp, on the CPU so the GPU stays free for Ollama) and sent as a normal chat message, so voice chats are saved like typed ones. Talk that doesn't start with "Jarvis" is ignored and never saved or sent anywhere. Windows shows the microphone-in-use icon while listening is on.
- If you ask while Jarvis is still answering, your request is sent as soon as the answer finishes.
- **Settings → Voice:** turn listening on/off, pick your headset microphone, choose the speech model and download it once (Base ≈ 148 MB, fastest; Small ≈ 488 MB, more accurate, the default). Renaming the assistant changes the wake word too.
- Models are saved in `%APPDATA%\PersonalAssistant\whisper`.
- **Spoken replies:** Jarvis reads its answer aloud (starting with the first sentence while the rest is still being written) using **Piper**, a local voice. By default it speaks when you asked by voice; Settings → Voice → "Read replies aloud" can make it *Always* or *Off*. Pick a voice (Cori – British female, high quality, the default; or Ryan – American male), set the speed, download once (about 115 MB) and click **Test voice**.
- To interrupt: say **"Hey Jarvis"** (or "Hey Jarvis, stop"), press **Esc**, or click **Stop talking**. Code blocks, tables and web addresses are skipped when reading aloud.
- Piper is saved in `%APPDATA%\PersonalAssistant\piper`.
- Building needs **CMake** and **LLVM** (Rebuild.cmd and setup install them with winget if missing). The first build after adding voice compiles whisper.cpp and takes several extra minutes. If you build with `cargo` yourself instead of Rebuild.cmd, first run `set "LIBCLANG_PATH=C:\Program Files\LLVM\bin"` in that window.

Code: `src/voice.rs` (listening), `src/tts.rs` (speaking).

## Live tools

Jarvis can look up live data (toggle in **Settings**). No API keys needed:

| Tool | Ask things like | Source |
| --- | --- | --- |
| Web search | "Research the best heat pumps for Central Texas" | Tavily (free key, 1,000 searches/month) |
| Read a page | "Summarize https://…" | Opens the page directly (no key needed) |
| Weather | "What's the weather in Belton this week?" | Open-Meteo |
| Stocks | "How is AAPL doing today?" | Yahoo Finance (unofficial; some exchanges delayed) |
| Crypto | "Price of BTC and ETH?" | Coinbase Exchange |
| My portfolio & forecasts | "Give me the rundown" | Your Portfolio Management and Crypto Forecaster apps |

| Google Calendar | "What's on my calendar this week?" | Google Calendar API (read-only) |
| Google Contacts | "What's Mike's phone number?" | Google People API (read-only) |

Code: `src/tools.rs`, `src/google.rs`, `src/web.rs`.

Web search setup: get a free key at app.tavily.com (no credit card) and paste it in Settings → Web search. The key is saved in `%APPDATA%\PersonalAssistant\tavily_key.txt`.

Monthly usage: Jarvis reads your real count from Tavily after each search (and at startup), shows it in Settings, and pops up an alert at 75%, 90% and 100% of the monthly limit. At 100% it stops searching until the 1st. Usage is cached in `tavily_usage.json` in the same folder. After pulling new code, close Jarvis and double-click **Rebuild.cmd**.

## Market rundown (Portfolio Management + Crypto Forecaster)

Say **"Hey Jarvis, give me the rundown"** (or "how's my portfolio doing?", "what does my forecaster say?").

1. Jarvis runs both apps' update-only mode at the same time, with no windows:
   `portfolio-management.exe --update` and the forecaster's `run_auto.py`. This takes about 1-3 minutes,
   mostly the 13-second pauses between stocks.
2. It reads the two status files they write to `C:\vtech-software\shared\status\`
   (`portfolio.json`, `crypto-forecaster.json`). All the numbers are calculated by the apps and by Jarvis's code, not by the AI.
3. The AI turns them into a short spoken rundown: portfolio value and today's change, biggest mover,
   and for each coin the expected size of the next 24 hours' move, its Calm/Normal/Turbulent gauge, and
   how often the forecast range held this week. It never calls up or down unless the forecaster has a proven direction model.

- A status file younger than 10 minutes is reused instead of updating again (saves your 25 Alpha Vantage requests a day).
  Say "quick rundown" or "without updating" to read the last saved data instantly.
- Only those two programs are ever run; the AI can only choose whether to update. The forecaster is run with the
  same Python as its hourly scheduled task.
- Updates that hang are stopped after 6 minutes; old or missing prices and failed updates are mentioned in the rundown.
- The morning briefing includes the last saved portfolio and forecast data (no update, so it stays fast).
- **Settings → Market rundown:** turn it on/off and change the three paths if you move things.

Code: `src/market.rs`.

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

Vivint home security: live camera feeds and controls (via Home Assistant).

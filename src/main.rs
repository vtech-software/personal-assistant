// Jarvis — personal assistant: local Ollama model, SQLite memory, live tools.
// © 2026 V-tech Software LLC. Licensed under the MIT License.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod autostart;
mod briefing;
mod db;
mod google;
mod gpu;
mod market;
mod ollama;
mod panel;
mod phone;
mod recall;
mod tools;
mod tts;
mod voice;
mod web;

use db::{Conversation, Db, Fact, Message};
use eframe::egui::{self, Align, Color32, CornerRadius, Layout, Margin, RichText, Stroke};
use egui_commonmark::{CommonMarkCache, CommonMarkViewer};
use ollama::{ChatMsg, Event};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};

const OLLAMA_URL: &str = "http://localhost:11434";
const DEFAULT_MODEL: &str = "qwen3.5:27b";
const DEFAULT_NAME: &str = "Jarvis";
/// How many recent messages from the current chat are sent to the model.
const HISTORY_LIMIT: usize = 40;
/// Live panel refresh interval.
const PANEL_REFRESH: Duration = Duration::from_secs(15 * 60);
const CHAT_WIDTH: f32 = 760.0;

// ---------------------------------------------------------------- colours
const BG: Color32 = Color32::from_rgb(0x0E, 0x13, 0x20);
const SIDEBAR: Color32 = Color32::from_rgb(0x12, 0x18, 0x28);
const RIGHT: Color32 = Color32::from_rgb(0x10, 0x16, 0x2A);
const CARD: Color32 = Color32::from_rgb(0x15, 0x1C, 0x2C);
const HOVER: Color32 = Color32::from_rgb(0x1C, 0x25, 0x38);
const BORDER: Color32 = Color32::from_rgb(0x22, 0x2B, 0x3D);
const BORDER_STRONG: Color32 = Color32::from_rgb(0x2A, 0x34, 0x49);
const TEXT: Color32 = Color32::from_rgb(0xE6, 0xEA, 0xF2);
const SOFT: Color32 = Color32::from_rgb(0xC3, 0xCA, 0xDB);
const MUTED: Color32 = Color32::from_rgb(0x8A, 0x95, 0xAB);
const ACCENT: Color32 = Color32::from_rgb(0x3D, 0x7B, 0xF5);
const GREEN: Color32 = Color32::from_rgb(0x3F, 0xB9, 0x8A);
const RED: Color32 = Color32::from_rgb(0xF0, 0x7A, 0x6A);
const AMBER: Color32 = Color32::from_rgb(0xE6, 0x96, 0x28);

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Jarvis")
            .with_icon(
                eframe::icon_data::from_png_bytes(include_bytes!("../assets/app_icon.png"))
                    .unwrap_or_default(),
            )
            .with_inner_size([1360.0, 860.0])
            .with_min_inner_size([760.0, 480.0]),
        // Remember window size and position (and panel widths) between runs.
        // The size above is only used the very first time.
        persist_window: true,
        ..Default::default()
    };
    eframe::run_native("Jarvis", options, Box::new(|cc| Ok(Box::new(App::new(cc)?))))
}

fn apply_theme(ctx: &egui::Context) {
    let mut v = egui::Visuals::dark();
    v.panel_fill = BG;
    v.window_fill = SIDEBAR;
    v.window_stroke = Stroke::new(1.0_f32, BORDER_STRONG);
    v.window_corner_radius = CornerRadius::same(12);
    v.extreme_bg_color = Color32::from_rgb(0x0A, 0x0F, 0x1A);
    v.faint_bg_color = CARD;
    v.code_bg_color = Color32::from_rgb(0x0A, 0x0F, 0x1A);
    v.hyperlink_color = Color32::from_rgb(0x7F, 0xB0, 0xFF);
    v.selection.bg_fill = ACCENT.gamma_multiply(0.55);
    v.selection.stroke = Stroke::new(1.0_f32, TEXT);
    let r = CornerRadius::same(8);
    v.widgets.noninteractive.bg_fill = SIDEBAR;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, SOFT);
    v.widgets.noninteractive.corner_radius = r;
    v.widgets.inactive.bg_fill = CARD;
    v.widgets.inactive.weak_bg_fill = CARD;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER_STRONG);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT);
    v.widgets.inactive.corner_radius = r;
    v.widgets.hovered.bg_fill = HOVER;
    v.widgets.hovered.weak_bg_fill = HOVER;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(0x3A, 0x46, 0x60));
    v.widgets.hovered.fg_stroke = Stroke::new(1.5_f32, TEXT);
    v.widgets.hovered.corner_radius = r;
    v.widgets.active.bg_fill = ACCENT;
    v.widgets.active.weak_bg_fill = ACCENT;
    v.widgets.active.fg_stroke = Stroke::new(1.5_f32, Color32::WHITE);
    v.widgets.active.corner_radius = r;
    v.widgets.open.corner_radius = r;
    ctx.set_visuals(v);
    ctx.style_mut(|s| {
        s.spacing.item_spacing = egui::vec2(8.0, 8.0);
        s.spacing.button_padding = egui::vec2(12.0, 6.0);
        s.spacing.interact_size.y = 30.0;
        use egui::{FontId, TextStyle};
        s.text_styles.insert(TextStyle::Body, FontId::proportional(14.5));
        s.text_styles.insert(TextStyle::Button, FontId::proportional(14.0));
        s.text_styles.insert(TextStyle::Small, FontId::proportional(12.0));
        s.text_styles.insert(TextStyle::Heading, FontId::proportional(21.0));
        s.text_styles.insert(TextStyle::Monospace, FontId::monospace(13.0));
    });
}

fn card() -> egui::Frame {
    egui::Frame::new()
        .fill(CARD)
        .stroke(Stroke::new(1.0_f32, BORDER))
        .corner_radius(CornerRadius::same(14))
        .inner_margin(Margin::symmetric(16, 14))
}

/// A card for the bottom-up pinned area: lays its contents out top-down.
fn pinned_card(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    card().show(ui, |ui| {
        ui.with_layout(Layout::top_down(Align::Min), |ui| {
            ui.set_width(ui.available_width());
            add(ui);
        });
    });
}

fn caption(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text.to_uppercase()).size(11.0).color(MUTED).strong());
}

/// Small rounded label ("Searched the web · 6", "qwen3.5:27b · GPU").
fn chip(ui: &mut egui::Ui, text: &str, dot: Option<Color32>) {
    egui::Frame::new()
        .fill(CARD)
        .stroke(Stroke::new(1.0_f32, BORDER))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(9, 3))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if let Some(c) = dot {
                    let (rect, _) = ui.allocate_exact_size(egui::vec2(7.0, 7.0), egui::Sense::hover());
                    ui.painter().circle_filled(rect.center(), 3.5, c);
                }
                ui.label(RichText::new(text).size(12.0).color(SOFT));
            });
        });
}

/// The V-tech mark (V + arrow) used inside the app.
fn logo(ui: &mut egui::Ui, size: f32) {
    ui.add(
        egui::Image::new(egui::include_image!("../assets/mark.png"))
            .fit_to_exact_size(egui::vec2(size, size))
            .corner_radius(CornerRadius::same((size * 0.24) as u8)),
    );
}

/// Turns stored tool names into labels like "Searched the web · 2", "Read 3 pages".
fn tool_labels(tools: &str) -> Vec<String> {
    let mut counts: Vec<(String, usize)> = Vec::new();
    for t in tools.split(',').map(str::trim).filter(|t| !t.is_empty()) {
        match counts.iter_mut().find(|(n, _)| n == t) {
            Some((_, c)) => *c += 1,
            None => counts.push((t.to_string(), 1)),
        }
    }
    counts
        .into_iter()
        .map(|(t, n)| match t.as_str() {
            "web_search" if n > 1 => format!("Searched the web · {n}"),
            "web_search" => "Searched the web".into(),
            "read_webpage" if n > 1 => format!("Read {n} pages"),
            "read_webpage" => "Read a page".into(),
            "get_weather" => "Checked the weather".into(),
            "get_stock_quote" => "Stock quotes".into(),
            "get_crypto_price" => "Crypto prices".into(),
            "get_calendar_events" => "Checked your calendar".into(),
            "search_contacts" => "Searched contacts".into(),
            "get_market_rundown" => "Market rundown".into(),
            other => other.to_string(),
        })
        .collect()
}

struct App {
    db: Db,
    conversations: Vec<Conversation>,
    current: Option<i64>,
    messages: Vec<Message>,
    input: String,
    chat_search: String,
    model: String,
    models: Vec<String>,
    assistant_name: String,
    user_name: String,
    home: String,
    watch_stocks: String,
    watch_crypto: String,
    status: String,
    rx: Option<Receiver<Event>>,
    partial: String,
    partial_tools: Vec<String>,
    show_memory: bool,
    show_settings: bool,
    show_panel: bool,
    facts: Vec<Fact>,
    new_fact: String,
    use_tools: bool,
    google_rx: Option<Receiver<Result<(), String>>>,
    tavily_key: String,
    usage: web::Usage,
    usage_rx: Option<Receiver<()>>,
    usage_alert: Option<u64>,
    live: panel::LiveData,
    live_rx: Option<Receiver<panel::LiveData>>,
    /// Calendar window shown in the live panel: None = next 2 weeks from now.
    cal_start: Option<chrono::NaiveDate>,
    /// Date shown in the calendar's date picker.
    cal_pick: chrono::NaiveDate,
    cal_rx: Option<Receiver<Option<Result<Vec<serde_json::Value>, String>>>>,
    live_at: Option<Instant>,
    md_cache: CommonMarkCache,
    scroll_to_bottom: bool,
    autostart: bool,
    models_checked: Instant,
    pinned_h: f32,
    extra_calendars: String,
    cal_names_rx: Option<Receiver<Result<Vec<String>, String>>>,
    cal_names: Option<Result<Vec<String>, String>>,
    // market rundown (Portfolio Management + Crypto Forecaster)
    market_on: bool,
    market_portfolio_exe: String,
    market_forecaster: String,
    market_status_dir: String,
    // morning briefing
    briefing_on: bool,
    news_topics: String,
    briefing_rx: Option<Receiver<String>>,
    briefing_checked: bool,
    // search past chats by meaning
    recall_ready: bool,
    recall_counts: (i64, i64),
    index_rx: Option<Receiver<Result<usize, String>>>,
    index_at: Instant,
    index_last: usize,
    pull_rx: Option<Receiver<Result<(), String>>>,
    meaning_search: bool,
    search_rx: Option<Receiver<Result<Vec<recall::Hit>, String>>>,
    search_hits: Option<Vec<recall::Hit>>,
    // suggested memories
    suggest_on: bool,
    suggest_rx: Option<Receiver<Option<String>>>,
    suggested: Option<String>,
    // voice input (push-to-talk + Whisper)
    listener: Option<voice::Listener>,
    wake_on: bool,
    pending_voice: Option<String>,
    mic_device: String,
    mic_list: Vec<String>,
    speech_model: String,
    speech_dl: Option<(Arc<AtomicU64>, u64, Receiver<Result<(), String>>)>,
    speech_dl_error: Option<String>,
    // spoken replies (Piper)
    speak_mode: String,
    tts_voice: String,
    tts_speed: f32,
    utter: Option<tts::Utterance>,
    spoken_upto: usize,
    next_from_voice: bool,
    tts_dl: Option<(Arc<AtomicU64>, u64, Receiver<Result<(), String>>)>,
    tts_dl_error: Option<String>,
    speaker_device: String,
    speaker_list: Vec<String>,
    think_typed: bool,
    // video card memory meter
    gpu: gpu::GpuInfo,
    gpu_rx: Option<Receiver<gpu::GpuInfo>>,
    gpu_at: Option<Instant>,
    // "Jarvis, go to sleep": models unloaded from the video card until the next question
    sleeping: bool,
    sleep_rx: Option<Receiver<Result<u64, String>>>,
    // phone access (built-in web page, reached through Tailscale)
    phone_on: bool,
    phone_pin: String,
    phone_error: Option<String>,
    phone_at: Instant,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        apply_theme(&cc.egui_ctx);
        egui_extras::install_image_loaders(&cc.egui_ctx);
        cc.egui_ctx.set_zoom_factor(1.1);
        let db = Db::open().map_err(|e| format!("Could not open database: {e}"))?;
        let get = |k: &str, d: &str| db.get_setting(k).unwrap_or_else(|| d.to_string());
        let mut app = Self {
            conversations: db.conversations().unwrap_or_default(),
            facts: db.facts().unwrap_or_default(),
            model: get("model", DEFAULT_MODEL),
            assistant_name: get("assistant_name", DEFAULT_NAME),
            user_name: get("user_name", ""),
            home: get("home_location", ""),
            watch_stocks: get("watch_stocks", ""),
            watch_crypto: get("watch_crypto", "BTC, ETH"),
            show_panel: get("show_panel", "1") == "1",
            use_tools: get("use_tools", "1") != "0",
            db,
            current: None,
            messages: Vec::new(),
            input: String::new(),
            chat_search: String::new(),
            models: Vec::new(),
            status: String::new(),
            rx: None,
            partial: String::new(),
            partial_tools: Vec::new(),
            show_memory: false,
            show_settings: false,
            new_fact: String::new(),
            google_rx: None,
            tavily_key: web::api_key().unwrap_or_default(),
            usage: web::usage(),
            usage_rx: None,
            usage_alert: None,
            live: panel::LiveData::default(),
            live_rx: None,
            cal_start: None,
            cal_pick: chrono::Local::now().date_naive(),
            cal_rx: None,
            live_at: None,
            md_cache: CommonMarkCache::default(),
            scroll_to_bottom: false,
            autostart: autostart::is_enabled(),
            models_checked: Instant::now(),
            pinned_h: 320.0,
            extra_calendars: String::new(),
            cal_names_rx: None,
            cal_names: None,
            market_on: true,
            market_portfolio_exe: String::new(),
            market_forecaster: String::new(),
            market_status_dir: String::new(),
            briefing_on: true,
            news_topics: String::new(),
            briefing_rx: None,
            briefing_checked: false,
            recall_ready: false,
            recall_counts: (0, 0),
            index_rx: None,
            index_at: Instant::now(),
            index_last: 0,
            pull_rx: None,
            meaning_search: true,
            search_rx: None,
            search_hits: None,
            suggest_on: true,
            suggest_rx: None,
            suggested: None,
            listener: None,
            wake_on: true,
            pending_voice: None,
            mic_device: String::new(),
            mic_list: Vec::new(),
            speech_model: voice::DEFAULT_MODEL.to_string(),
            speech_dl: None,
            speech_dl_error: None,
            speak_mode: "voice".into(),
            tts_voice: tts::DEFAULT_VOICE.into(),
            tts_speed: 1.0,
            utter: None,
            spoken_upto: 0,
            next_from_voice: false,
            tts_dl: None,
            tts_dl_error: None,
            speaker_device: String::new(),
            speaker_list: Vec::new(),
            think_typed: false,
            gpu: gpu::GpuInfo::default(),
            gpu_rx: None,
            gpu_at: None,
            sleeping: false,
            sleep_rx: None,
            phone_on: true,
            phone_pin: String::new(),
            phone_error: None,
            phone_at: Instant::now() - Duration::from_secs(60),
        };
        app.think_typed = app.db.get_setting("think_typed").as_deref() == Some("1");
        ollama::warm_up(OLLAMA_URL, &app.model);
        app.speaker_device = app.db.get_setting("speaker_device").unwrap_or_default();
        tts::set_output_device(&app.speaker_device);
        tts::log_devices();
        app.speak_mode = app.db.get_setting("speak_mode").unwrap_or_else(|| "voice".into());
        app.tts_voice = tts::known_voice(&app.db.get_setting("tts_voice").unwrap_or_default());
        std::thread::spawn(tts::remove_unlisted_voices);
        app.tts_speed = app.db.get_setting("tts_speed").and_then(|v| v.parse().ok()).unwrap_or(1.0);
        app.wake_on = app.db.get_setting("wake_on").as_deref() != Some("0");
        app.mic_device = app.db.get_setting("mic_device").unwrap_or_default();
        app.speech_model = app.db.get_setting("speech_model").unwrap_or_else(|| voice::DEFAULT_MODEL.to_string());
        app.briefing_on = app.db.get_setting("briefing_on").as_deref() != Some("0");
        app.news_topics = app.db.get_setting("news_topics").unwrap_or_default();
        app.suggest_on = app.db.get_setting("suggest_memories").as_deref() != Some("0");
        app.update_recall_state();
        app.extra_calendars = app.db.get_setting("extra_calendars").unwrap_or_else(|| "home".to_string());
        google::set_extra_calendars(&app.extra_calendars);
        app.market_on = app.db.get_setting("market_on").as_deref() != Some("0");
        app.market_portfolio_exe = app.db.get_setting("market_portfolio_exe").unwrap_or_else(|| market::DEFAULT_PORTFOLIO_EXE.into());
        app.market_forecaster = app.db.get_setting("market_forecaster").unwrap_or_else(|| market::DEFAULT_FORECASTER.into());
        app.market_status_dir = app.db.get_setting("market_status_dir").unwrap_or_else(|| market::DEFAULT_STATUS_DIR.into());
        app.apply_market();
        // Test hook (debug builds only): show a sample "Remember this?" suggestion.
        #[cfg(debug_assertions)]
        if let Ok(f) = std::env::var("JARVIS_DEMO_SUGGEST") {
            app.suggested = Some(f);
        }
        // First run: turn on "Start with Windows" once; after that the user's choice stands.
        if app.db.get_setting("autostart_init").is_none() {
            if autostart::set(true).is_ok() {
                app.autostart = true;
            }
            app.set("autostart_init", "1");
        }
        app.refresh_models();
        app.sync_usage_in_background(&cc.egui_ctx);
        app.refresh_live(&cc.egui_ctx);
        app.restart_listener(&cc.egui_ctx);
        app.phone_on = app.db.get_setting("phone_on").as_deref() != Some("0");
        app.phone_pin = app.db.get_setting("phone_pin").unwrap_or_default();
        app.push_phone_snapshot();
        if let Err(e) = phone::start(cc.egui_ctx.clone()) {
            tts::log(&e);
            app.phone_error = Some(e);
        }
        Ok(app)
    }

    fn apply_market(&self) {
        market::configure(market::Config {
            enabled: self.market_on,
            portfolio_exe: self.market_portfolio_exe.clone(),
            forecaster: self.market_forecaster.clone(),
            status_dir: self.market_status_dir.clone(),
        });
    }

    fn set(&self, key: &str, value: &str) {
        self.db.set_setting(key, value.trim());
    }

    fn is_busy(&self) -> bool {
        self.rx.is_some()
    }

    // ------------------------------------------------------------ background work

    fn sync_usage_in_background(&mut self, ctx: &egui::Context) {
        if !web::search_enabled() {
            return;
        }
        let (tx, rx) = channel();
        self.usage_rx = Some(rx);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = web::sync_usage();
            let _ = tx.send(());
            ctx.request_repaint();
        });
    }

    fn refresh_usage(&mut self) {
        self.usage = web::usage();
        if web::search_enabled() && self.usage_alert.is_none() {
            self.usage_alert = self.usage.pending_alert();
        }
    }

    fn refresh_live(&mut self, ctx: &egui::Context) {
        if self.live_rx.is_some() || !self.use_tools {
            return;
        }
        let req = panel::Request {
            home: self.home.clone(),
            stocks: panel::split_list(&self.watch_stocks),
            crypto: panel::split_list(&self.watch_crypto),
            cal_start: self.cal_start,
        };
        let (tx, rx) = channel();
        self.live_rx = Some(rx);
        self.live_at = Some(Instant::now());
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(panel::fetch(req));
            ctx.request_repaint();
        });
    }

    /// Shows a different 2-week calendar window (None = back to the next 2 weeks).
    fn set_calendar_window(&mut self, ctx: &egui::Context, start: Option<chrono::NaiveDate>) {
        let today = chrono::Local::now().date_naive();
        self.cal_start = start.filter(|d| *d != today);
        self.cal_pick = self.cal_start.unwrap_or(today);
        self.live.events = None;
        let (tx, rx) = channel();
        self.cal_rx = Some(rx);
        let ctx = ctx.clone();
        let window = self.cal_start;
        std::thread::spawn(move || {
            let _ = tx.send(panel::fetch_events(window));
            ctx.request_repaint();
        });
    }

    fn refresh_models(&mut self) {
        match ollama::list_models(OLLAMA_URL) {
            Ok(list) => {
                self.status = if list.is_empty() {
                    "Ollama is running, but no models are installed yet".into()
                } else if !list.contains(&self.model) {
                    format!("Model {} is not installed", self.model)
                } else {
                    "Ready".into()
                };
                self.models = list;
            }
            Err(e) => {
                self.models.clear();
                self.status = e;
            }
        }
        self.update_recall_state();
    }

    fn update_recall_state(&mut self) {
        self.recall_ready = recall::model_installed(&self.models);
        recall::set_ready(self.recall_ready);
        self.recall_counts = self.db.index_counts(recall::EMBED_MODEL).unwrap_or((0, 0));
    }

    fn model_ready(&self) -> bool {
        self.models.contains(&self.model)
    }

    // ------------------------------------------------------------ morning briefing

    fn start_briefing_fetch(&mut self, ctx: &egui::Context) {
        if self.briefing_rx.is_some() || self.is_busy() {
            return;
        }
        let req = briefing::Request {
            home: self.home.clone(),
            stocks: panel::split_list(&self.watch_stocks),
            crypto: panel::split_list(&self.watch_crypto),
            news_topics: self
                .news_topics
                .split(',')
                .map(|t| t.trim().to_string())
                .filter(|t| !t.is_empty())
                .collect(),
            market: self.use_tools && self.market_on,
        };
        let (tx, rx) = channel();
        self.briefing_rx = Some(rx);
        self.status = "Preparing your briefing…".into();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(briefing::gather(req));
            ctx.request_repaint();
        });
    }

    fn write_briefing(&mut self, ctx: &egui::Context, data: String) {
        if self.is_busy() {
            return;
        }
        let title = format!("Morning briefing · {}", chrono::Local::now().format("%a, %b %-d"));
        let Ok(id) = self.db.new_conversation(&title) else { return };
        let ask = "Give me my morning briefing.";
        let _ = self.db.add_message(id, "user", ask, "");
        self.conversations = self.db.conversations().unwrap_or_default();
        self.open_conversation(id);
        self.set("last_briefing", &chrono::Local::now().format("%Y-%m-%d").to_string());
        let system = format!(
            "{}\n\n{}\n\nDATA:\n{}",
            self.system_prompt(),
            briefing::instructions(&self.user_name),
            data
        );
        let payload = vec![
            ChatMsg { role: "system".into(), content: system },
            ChatMsg { role: "user".into(), content: ask.into() },
        ];
        let (tx, rx) = channel();
        self.rx = Some(rx);
        self.partial.clear();
        self.partial_tools.clear();
        self.status = "Writing your briefing…".into();
        // Data is already gathered, so no tools are needed for this reply.
        ollama::stream_chat(OLLAMA_URL.into(), self.model.clone(), payload, false, false, tx, ctx.clone());
    }

    // ------------------------------------------------------------ suggested memories

    fn suggest_memory(&mut self, ctx: &egui::Context, user_text: String) {
        if !self.suggest_on || self.suggest_rx.is_some() || user_text.trim().len() < 15 || user_text.starts_with('/') {
            return;
        }
        let known = self.facts.iter().map(|f| format!("- {}", f.text)).collect::<Vec<_>>().join("\n");
        let model = self.model.clone();
        let (tx, rx) = channel();
        self.suggest_rx = Some(rx);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let system = "You decide if the user's message states a LASTING personal fact worth remembering for \
                future conversations: their name, family, pets, where they live, work, vehicles, doctors and \
                other providers, preferences, important dates, ongoing projects or goals. NOT questions, \
                one-time tasks, passing moods, or anything sensitive like passwords, account or card numbers, \
                Social Security or ID numbers. Reply ONLY with JSON: {\"fact\": \"<short fact, e.g. 'Dentist is \
                Dr. Lee in Temple'>\"} or {\"fact\": null}. Never repeat a fact that is already known.";
            let user = format!("Already known:\n{}\n\nUser's message:\n{}", if known.is_empty() { "(none)".into() } else { known }, user_text);
            let fact = ollama::complete(OLLAMA_URL, &model, system, &user, true)
                .ok()
                .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
                .and_then(|v| v["fact"].as_str().map(|s| s.trim().to_string()))
                .filter(|f| f.len() > 3 && f.len() < 200);
            let _ = tx.send(fact);
            ctx.request_repaint();
        });
    }

    // ------------------------------------------------------------ chats

    fn open_conversation(&mut self, id: i64) {
        self.current = Some(id);
        self.messages = self.db.messages(id).unwrap_or_default();
        self.scroll_to_bottom = true;
    }

    fn new_chat(&mut self) {
        self.current = None;
        self.messages.clear();
        self.partial.clear();
    }

    fn current_title(&self) -> String {
        self.current
            .and_then(|id| self.conversations.iter().find(|c| c.id == id))
            .map(|c| c.title.clone())
            .unwrap_or_else(|| "New chat".into())
    }

    fn system_prompt(&self) -> String {
        let now = chrono::Local::now().format("%A, %B %-d, %Y %-I:%M %p");
        let facts = if self.facts.is_empty() {
            "(nothing saved yet)".to_string()
        } else {
            self.facts.iter().map(|f| format!("- {}", f.text)).collect::<Vec<_>>().join("\n")
        };
        let mut about = String::new();
        if !self.user_name.trim().is_empty() {
            about.push_str(&format!(" The user's name is {}.", self.user_name.trim()));
        }
        if !self.home.trim().is_empty() {
            about.push_str(&format!(" Their home location is {}.", self.home.trim()));
        }
        let web = if self.use_tools && web::search_enabled() {
            " You can research the internet: call web_search, then read_webpage on the most relevant \
             results before answering anything detailed. Prefer recent, reputable sources, and end \
             research answers with a short Sources list of the page titles and links you used."
        } else if self.use_tools {
            " You can open a web page the user links with read_webpage. Web search is not set up yet; \
             if asked to research, say a Tavily key can be added in Settings."
        } else {
            ""
        };
        let google = if self.use_tools && google::is_connected() {
            " You can also read the user's Google Calendar (get_calendar_events) and Google Contacts \
             (search_contacts); use them for questions about their schedule or people they know."
        } else {
            ""
        };
        let market = if self.use_tools && market::enabled() {
            " For the user's own investments, call get_market_rundown: it reads their Portfolio Management \
             app and their V-tech Crypto Forecaster. Use it for \"give me the rundown\", \"how is my portfolio \
             doing\" or \"what does my forecaster say\", and follow its how_to_report. The forecaster predicts \
             how big moves will be, not which way, unless it gives a direction call."
        } else {
            ""
        };
        let tools = if self.use_tools {
            "You have live tools: get_weather, get_stock_quote and get_crypto_price. \
             Always call the matching tool for questions about current weather or prices; never guess \
             or use old numbers. If no location is given for weather, use the user's home location. \
             Mention the time the data is from when it matters."
        } else {
            "You have no internet access, so say so if asked for live information."
        };
        format!(
            "You are {name}, a helpful personal assistant running locally on the user's own PC. \
             Be friendly, clear and concise. The current date and time is {now}.{about}\n\n\
             Format replies in Markdown: short paragraphs, **bold** for key facts, bullet or numbered \
             lists for options, tables for comparisons, and links as [title](url).\n\n\
             Long-term memory — things the user asked you to remember:\n{facts}\n\n\
             {tools}{web}{google}{market}\n\n\
             If the user wants you to remember something permanently, tell them to start a message \
             with /remember followed by the fact.",
            name = self.assistant_name,
        )
    }

    fn send(&mut self, ctx: &egui::Context) {
        let from_voice = std::mem::take(&mut self.next_from_voice);
        let text = self.input.trim().to_string();
        if text.is_empty() || self.is_busy() {
            return;
        }
        self.input.clear();
        self.stop_speaking();

        if text.to_lowercase().starts_with("/remember") {
            let fact = text["/remember".len()..].trim().trim_start_matches(':').trim();
            if fact.is_empty() {
                self.status = "Type a fact after /remember".into();
            } else if self.db.add_fact(fact).is_ok() {
                self.facts = self.db.facts().unwrap_or_default();
                self.status = format!("Saved to memory: {fact}");
            }
            return;
        }

        if ollama::is_sleep_command(&text, &self.assistant_name) {
            self.go_to_sleep(ctx);
            return;
        }
        // Any other question wakes Jarvis; Ollama loads the model again by itself.
        let waking = std::mem::take(&mut self.sleeping);

        let conv_id = match self.current {
            Some(id) => id,
            None => {
                let title: String = text.chars().take(40).collect();
                match self.db.new_conversation(&title) {
                    Ok(id) => {
                        self.conversations = self.db.conversations().unwrap_or_default();
                        self.current = Some(id);
                        id
                    }
                    Err(e) => {
                        self.status = format!("Database error: {e}");
                        return;
                    }
                }
            }
        };
        let _ = self.db.add_message(conv_id, "user", &text, "");
        self.messages = self.db.messages(conv_id).unwrap_or_default();

        let mut payload = vec![ChatMsg { role: "system".into(), content: self.system_prompt() }];
        let start = self.messages.len().saturating_sub(HISTORY_LIMIT);
        payload.extend(
            self.messages[start..]
                .iter()
                .map(|m| ChatMsg { role: m.role.clone(), content: m.content.clone() }),
        );

        let (tx, rx) = channel();
        self.rx = Some(rx);
        self.partial.clear();
        self.partial_tools.clear();
        self.status = if waking { "Waking up — loading the model (a few seconds)…".into() } else { "Thinking…".into() };
        self.scroll_to_bottom = true;
        // Voice questions always get a quick answer; typed ones follow the Settings choice.
        let quick = from_voice || !self.think_typed;
        ollama::stream_chat(OLLAMA_URL.into(), self.model.clone(), payload, self.use_tools, quick, tx, ctx.clone());

        // Speak the answer as it arrives?
        let speak = match self.speak_mode.as_str() {
            "always" => true,
            "voice" => from_voice,
            _ => false,
        };
        self.spoken_upto = 0;
        if speak && tts::installed(&self.tts_voice) {
            match tts::Utterance::start(&self.tts_voice, self.tts_speed) {
                Ok(u) => self.utter = Some(u),
                Err(e) => self.status = e,
            }
        }
    }

    // ------------------------------------------------------------ spoken replies

    fn stop_speaking(&mut self) {
        if let Some(mut u) = self.utter.take() {
            u.stop();
        }
    }

    /// Sends the finished sentences of the reply so far to the voice (all of it when `last`).
    fn feed_speech(&mut self, last: bool) {
        let Some(u) = self.utter.as_mut() else { return };
        if self.spoken_upto > self.partial.len() || !self.partial.is_char_boundary(self.spoken_upto) {
            self.spoken_upto = 0;
        }
        let rest = &self.partial[self.spoken_upto..];
        let n = if last { rest.len() } else { tts::complete_sentences(rest) };
        if n > 0 {
            let piece = rest[..n].to_string();
            self.spoken_upto += n;
            if !u.say(&piece) {
                self.utter = None;
                return;
            }
        }
        if last {
            u.finish();
        }
    }

    fn start_tts_download(&mut self, ctx: &egui::Context) {
        if self.tts_dl.is_some() {
            return;
        }
        let voice = self.tts_voice.clone();
        let total = tts::download_size(&voice) * 1_000_000;
        let done = Arc::new(AtomicU64::new(0));
        let done2 = done.clone();
        let (tx, rx) = channel();
        let ctx2 = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(tts::download(&voice, done2));
            ctx2.request_repaint();
        });
        self.tts_dl_error = None;
        self.tts_dl = Some((done, total.max(1), rx));
    }

    fn test_voice(&mut self) {
        self.stop_speaking();
        match tts::Utterance::start(&self.tts_voice, self.tts_speed) {
            Ok(mut u) => {
                u.say(&format!("Hello, I'm {}. How can I help you today?", self.assistant_name));
                u.finish();
                self.utter = Some(u);
            }
            Err(e) => self.tts_dl_error = Some(e),
        }
    }

    // ------------------------------------------------------------ voice input

    /// (Re)starts the always-on "Hey Jarvis" listener with the current settings.
    fn restart_listener(&mut self, ctx: &egui::Context) {
        self.listener = None; // dropping the old one closes its microphone
        if !self.wake_on || !voice::model_installed(&self.speech_model) {
            return;
        }
        let ctx2 = ctx.clone();
        self.listener = Some(voice::Listener::start(
            self.mic_device.clone(),
            self.speech_model.clone(),
            voice::wake_names(&self.assistant_name),
            move || ctx2.request_repaint(),
        ));
    }

    /// Turns voice activation on or off. Off closes the microphone so the headset is free;
    /// the choice is remembered across restarts.
    fn toggle_voice(&mut self, ctx: &egui::Context) {
        if !self.wake_on && !voice::model_installed(&self.speech_model) {
            self.show_settings = true; // speech model still needs downloading
            return;
        }
        self.wake_on = !self.wake_on;
        self.set("wake_on", if self.wake_on { "1" } else { "0" });
        self.restart_listener(ctx);
        self.status = if self.wake_on {
            format!("Voice on — say \"Hey {}\" when you need me", self.assistant_name)
        } else {
            "Voice off — microphone released".into()
        };
    }

    /// "Jarvis, go to sleep": unload every Ollama model so games can use the video card memory.
    /// The microphone keeps listening (Whisper runs on the CPU), so "Hey Jarvis" still wakes it.
    fn go_to_sleep(&mut self, ctx: &egui::Context) {
        if self.sleep_rx.is_some() {
            return;
        }
        self.sleeping = true;
        self.status = "Going to sleep — releasing video card memory…".into();
        let (tx, rx) = channel();
        self.sleep_rx = Some(rx);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(ollama::unload_all(OLLAMA_URL));
            ctx.request_repaint();
        });
    }

    /// Gives the phone page what it needs (prompt, model, settings).
    fn push_phone_snapshot(&mut self) {
        self.phone_at = Instant::now();
        phone::update(phone::Snapshot {
            enabled: self.phone_on,
            pin: self.phone_pin.clone(),
            assistant_name: self.assistant_name.clone(),
            model: self.model.clone(),
            use_tools: self.use_tools,
            system_prompt: self.system_prompt(),
        });
    }

    /// Keeps the phone page up to date, and picks up chats, memories and sleep/wake from the phone.
    fn poll_phone(&mut self) {
        if self.phone_at.elapsed() > Duration::from_secs(2) {
            self.push_phone_snapshot();
        }
        if phone::SLEPT.swap(false, std::sync::atomic::Ordering::SeqCst) {
            self.sleeping = true;
            self.gpu_at = None;
            self.status = "Asleep (from your phone). Ask me anything to wake me.".into();
        }
        if phone::WOKE.swap(false, std::sync::atomic::Ordering::SeqCst) {
            self.sleeping = false;
        }
        if phone::CHANGED.swap(false, std::sync::atomic::Ordering::SeqCst) {
            self.conversations = self.db.conversations().unwrap_or_default();
            self.facts = self.db.facts().unwrap_or_default();
            if !self.is_busy() {
                if let Some(id) = self.current {
                    self.messages = self.db.messages(id).unwrap_or_default();
                }
            }
        }
    }

    fn poll_sleep(&mut self) {
        let Some(rx) = &self.sleep_rx else { return };
        let Ok(res) = rx.try_recv() else { return };
        self.sleep_rx = None;
        self.gpu_at = None; // refresh the memory meter now
        match res {
            Ok(mb) => {
                voice::beep(440.0, 180);
                let freed = if mb > 0 { format!("freed {} of video memory", gpu::gb(mb)) } else { "video memory is free".into() };
                self.status = format!("Asleep — {freed}. Ask me anything (or say \"Hey {}\") to wake me.", self.assistant_name);
            }
            Err(e) => {
                self.sleeping = false;
                self.status = format!("Couldn't go to sleep: {e}");
            }
        }
    }

    fn poll_voice(&mut self, ctx: &egui::Context) {
        let mut heard = Vec::new();
        if let Some(l) = &self.listener {
            while let Ok(h) = l.rx.try_recv() {
                heard.push(h);
            }
        }
        for h in heard {
            match h {
                voice::Heard::Awake => {
                    self.stop_speaking();
                    self.status = "Listening — go ahead".into();
                }
                voice::Heard::Asleep => self.status = format!("Say \"Hey {}\" when you need me", self.assistant_name),
                voice::Heard::Command(text) => {
                    self.stop_speaking();
                    if tts::is_stop_command(&text) {
                        self.status = "Okay".into();
                    } else {
                        self.pending_voice = Some(text);
                    }
                }
                voice::Heard::Error(e) => self.status = e,
            }
        }
        // Send what was said, keeping anything already typed in the box.
        if let Some(text) = self.pending_voice.take() {
            if self.is_busy() {
                self.status = "Got it — I'll ask as soon as this answer finishes".into();
                self.pending_voice = Some(text);
            } else {
                let draft = std::mem::replace(&mut self.input, text);
                self.next_from_voice = true;
                self.send(ctx);
                if self.input.is_empty() {
                    self.input = draft;
                }
            }
        }
        if self.utter.as_ref().map(|u| u.is_done()).unwrap_or(false) {
            self.utter = None;
        }
        if self.utter.is_some() {
            ctx.request_repaint_after(Duration::from_millis(200));
        }
        if let Some((_, _, rx)) = &self.tts_dl {
            ctx.request_repaint_after(Duration::from_millis(250));
            if let Ok(result) = rx.try_recv() {
                self.tts_dl = None;
                match result {
                    Ok(()) => {
                        self.tts_dl_error = None;
                        self.test_voice();
                    }
                    Err(e) => self.tts_dl_error = Some(e),
                }
            }
        }
        if let Some((_, _, rx)) = &self.speech_dl {
            ctx.request_repaint_after(Duration::from_millis(250));
            if let Ok(result) = rx.try_recv() {
                self.speech_dl = None;
                match result {
                    Ok(()) => {
                        self.speech_dl_error = None;
                        self.status = format!("Voice ready — say \"Hey {}\"", self.assistant_name);
                        self.restart_listener(ctx);
                    }
                    Err(e) => self.speech_dl_error = Some(e),
                }
            }
        }
    }

    /// Refreshes the video card meter every few seconds (in the background).
    fn poll_gpu(&mut self, ctx: &egui::Context) {
        if let Some(rx) = &self.gpu_rx {
            if let Ok(info) = rx.try_recv() {
                self.gpu = info;
                self.gpu_rx = None;
            }
        }
        let due = self.gpu_at.map(|t| t.elapsed() >= Duration::from_secs(3)).unwrap_or(true);
        if due && self.gpu_rx.is_none() {
            self.gpu_at = Some(Instant::now());
            let (tx, rx) = channel();
            self.gpu_rx = Some(rx);
            let ctx2 = ctx.clone();
            std::thread::spawn(move || {
                let _ = tx.send(gpu::read(OLLAMA_URL));
                ctx2.request_repaint();
            });
        }
        ctx.request_repaint_after(Duration::from_secs(3));
    }

    fn start_speech_download(&mut self, ctx: &egui::Context) {
        if self.speech_dl.is_some() {
            return;
        }
        let id = self.speech_model.clone();
        let total = voice::model_info(&id).mb * 1_000_000;
        let done = Arc::new(AtomicU64::new(0));
        let done2 = done.clone();
        let (tx, rx) = channel();
        let ctx2 = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(voice::download_model(&id, done2));
            ctx2.request_repaint();
        });
        self.speech_dl_error = None;
        self.speech_dl = Some((done, total, rx));
    }

    fn poll_background(&mut self, ctx: &egui::Context) {
        let events: Vec<Event> = match &self.rx {
            Some(rx) => rx.try_iter().collect(),
            None => Vec::new(),
        };
        for ev in events {
            match ev {
                Event::Chunk(t) => {
                    self.partial.push_str(&t);
                    self.feed_speech(false);
                }
                Event::Clear => {
                    self.partial.clear();
                    self.spoken_upto = 0;
                }
                Event::Status(s) => self.status = s,
                Event::Tool(name) => self.partial_tools.push(name),
                Event::Done => {
                    self.feed_speech(true);
                    let last_user = self
                        .messages
                        .iter()
                        .rev()
                        .find(|m| m.role == "user")
                        .map(|m| m.content.clone())
                        .unwrap_or_default();
                    if let Some(id) = self.current {
                        let reply = self.partial.trim().to_string();
                        if !reply.is_empty() {
                            let _ = self.db.add_message(id, "assistant", &reply, &self.partial_tools.join(","));
                        }
                        self.messages = self.db.messages(id).unwrap_or_default();
                    }
                    self.partial.clear();
                    self.partial_tools.clear();
                    self.rx = None;
                    self.status = "Ready".into();
                    self.refresh_usage();
                    if last_user != "Give me my morning briefing." {
                        self.suggest_memory(ctx, last_user);
                    }
                }
                Event::Error(e) => {
                    self.stop_speaking();
                    self.partial.clear();
                    self.partial_tools.clear();
                    self.rx = None;
                    self.refresh_usage();
                    self.status = if e.contains("does not support tools") {
                        "This model can't use tools. Pick another model or turn off live tools in Settings".into()
                    } else {
                        format!("Error: {e}")
                    };
                }
            }
        }
        if let Some(rx) = &self.usage_rx {
            if rx.try_recv().is_ok() {
                self.usage_rx = None;
                self.refresh_usage();
            }
        }
        if let Some(rx) = &self.live_rx {
            if let Ok(data) = rx.try_recv() {
                self.live = data;
                self.live_rx = None;
            }
        }
        if let Some(rx) = &self.cal_rx {
            if let Ok(events) = rx.try_recv() {
                self.live.events = events;
                self.cal_rx = None;
            }
        }
        if let Some(rx) = &self.google_rx {
            if let Ok(res) = rx.try_recv() {
                self.status = match res {
                    Ok(()) => "Google connected — try asking about your calendar".into(),
                    Err(e) => format!("Google: {e}"),
                };
                self.google_rx = None;
                self.live_at = None;
            }
        }
        // Morning briefing: once a day, the first time Jarvis is up and the model is ready.
        if let Some(rx) = &self.briefing_rx {
            if let Ok(data) = rx.try_recv() {
                self.briefing_rx = None;
                self.write_briefing(ctx, data);
            }
        }
        if self.briefing_on && !self.briefing_checked && self.model_ready() && !self.is_busy() {
            self.briefing_checked = true;
            let today = chrono::Local::now().format("%Y-%m-%d").to_string();
            if self.db.get_setting("last_briefing").as_deref() != Some(today.as_str()) {
                self.start_briefing_fetch(ctx);
            }
        }
        if let Some(rx) = &self.cal_names_rx {
            if let Ok(res) = rx.try_recv() {
                self.cal_names_rx = None;
                self.cal_names = Some(res);
            }
        }
        // Suggested memory result.
        if let Some(rx) = &self.suggest_rx {
            if let Ok(fact) = rx.try_recv() {
                self.suggest_rx = None;
                if let Some(f) = fact {
                    let dup = self.facts.iter().any(|x| x.text.eq_ignore_ascii_case(&f));
                    if !dup {
                        self.suggested = Some(f);
                    }
                }
            }
        }
        // Model download for meaning search.
        if let Some(rx) = &self.pull_rx {
            if let Ok(res) = rx.try_recv() {
                self.pull_rx = None;
                self.status = match res {
                    Ok(()) => "Search model installed — indexing your chats".into(),
                    Err(e) => format!("Download failed: {e}"),
                };
                self.refresh_models();
            }
        }
        // Background indexing of messages for meaning search.
        if let Some(rx) = &self.index_rx {
            if let Ok(res) = rx.try_recv() {
                self.index_rx = None;
                self.index_last = res.unwrap_or(0);
                self.recall_counts = self.db.index_counts(recall::EMBED_MODEL).unwrap_or((0, 0));
            }
        }
        let wait = if self.index_last > 0 { Duration::from_secs(1) } else { Duration::from_secs(30) };
        // While asleep, don't index: it would load the search model back onto the video card.
        if self.recall_ready && !self.sleeping && self.index_rx.is_none() && !self.is_busy() && self.index_at.elapsed() > wait {
            self.index_at = Instant::now();
            let (tx, rx) = channel();
            self.index_rx = Some(rx);
            let ctx2 = ctx.clone();
            std::thread::spawn(move || {
                let _ = tx.send(recall::index_some(OLLAMA_URL));
                ctx2.request_repaint();
            });
        }
        if let Some(rx) = &self.search_rx {
            if let Ok(res) = rx.try_recv() {
                self.search_rx = None;
                match res {
                    Ok(h) => self.search_hits = Some(h),
                    Err(e) => self.status = format!("Search: {e}"),
                }
            }
        }

        // Ollama may still be starting (e.g. right after a reboot): keep checking.
        if !self.models.contains(&self.model) && self.models_checked.elapsed() > Duration::from_secs(15) {
            self.models_checked = Instant::now();
            self.refresh_models();
            ctx.request_repaint_after(Duration::from_secs(15));
        }
        // Periodic live-panel refresh.
        let due = self.live_at.map(|t| t.elapsed() > PANEL_REFRESH).unwrap_or(true);
        if self.show_panel && due {
            self.refresh_live(ctx);
        }
        ctx.request_repaint_after(Duration::from_secs(60));
    }

    // ------------------------------------------------------------ panels

    /// Full-width status bar along the bottom of the window.
    fn footer(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::bottom("footer")
            .exact_height(30.0)
            .frame(
                egui::Frame::new()
                    .fill(Color32::from_rgb(0x0B, 0x10, 0x1B))
                    .inner_margin(Margin::symmetric(14, 4))
                    .stroke(Stroke::new(1.0_f32, BORDER)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let small = |t: String, c: Color32| RichText::new(t).size(12.0).color(c);
                    let dot = |ui: &mut egui::Ui, c: Color32| {
                        let (rect, _) = ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
                        ui.painter().circle_filled(rect.center(), 4.0, c);
                    };
                    let sep = |ui: &mut egui::Ui| {
                        ui.add_space(6.0);
                        ui.label(small("|".into(), BORDER_STRONG));
                        ui.add_space(6.0);
                    };

                    // AI model / Ollama
                    let ready = self.models.contains(&self.model);
                    let (c, t) = if self.is_busy() {
                        (AMBER, format!("{} · working", self.model))
                    } else if ready {
                        (GREEN, format!("{} · ready on GPU", self.model))
                    } else if self.models.is_empty() {
                        (RED, "Ollama not running".to_string())
                    } else {
                        (AMBER, format!("{} not installed", self.model))
                    };
                    dot(ui, c);
                    ui.label(small(t, SOFT));
                    sep(ui);

                    // Google
                    if google::is_connected() {
                        dot(ui, GREEN);
                        ui.label(small("Google: connected".into(), SOFT));
                    } else {
                        dot(ui, MUTED);
                        ui.label(small("Google: off".into(), MUTED));
                    }

                    // Video card memory
                    if self.gpu.total_mb > 0 {
                        sep(ui);
                        let frac = self.gpu.fraction();
                        let spilled = self.gpu.models.iter().any(|(_, vram, size)| vram < size);
                        let color = if frac > 0.97 || spilled {
                            RED
                        } else if frac > 0.90 {
                            AMBER
                        } else {
                            GREEN
                        };
                        ui.label(small("GPU".into(), MUTED));
                        let (rect, resp) = ui.allocate_exact_size(egui::vec2(90.0, 8.0), egui::Sense::hover());
                        ui.painter().rect_filled(rect, CornerRadius::same(4), BORDER_STRONG);
                        let mut fill = rect;
                        fill.set_width(rect.width() * frac);
                        ui.painter().rect_filled(fill, CornerRadius::same(4), color);
                        let label = ui.label(small(
                            format!("{} / {}", gpu::gb(self.gpu.used_mb), gpu::gb(self.gpu.total_mb)),
                            if spilled { RED } else { SOFT },
                        ));
                        let info = self.gpu.clone();
                        let tip = move |ui: &mut egui::Ui| {
                            ui.label(RichText::new(&info.name).strong());
                            ui.label(format!(
                                "Memory: {} of {} used ({:.0}%), busy {}%",
                                gpu::gb(info.used_mb),
                                gpu::gb(info.total_mb),
                                info.fraction() * 100.0,
                                info.busy
                            ));
                            if info.models.is_empty() {
                                ui.label(RichText::new("No AI model loaded right now").color(MUTED));
                            }
                            for (name, vram, size) in &info.models {
                                if vram < size {
                                    ui.colored_label(
                                        RED,
                                        format!("{name}: {} on the card, {} on the processor (slower answers)", gpu::gb(*vram), gpu::gb(size - vram)),
                                    );
                                } else {
                                    ui.label(format!("{name}: {} on the card", gpu::gb(*vram)));
                                }
                            }
                            ui.label(RichText::new("The rest is Windows, your screen and other apps.").size(11.0).color(MUTED));
                        };
                        resp.union(label).on_hover_ui(tip);
                    } else if let Some(e) = &self.gpu.error {
                        sep(ui);
                        ui.label(small(e.clone(), MUTED));
                    }

                    // Right side only when there's room, so nothing overlaps.
                    let room = ui.available_width();
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if room > 330.0 {
                            ui.label(small(format!("v{} · © 2026 V-tech Software LLC", env!("CARGO_PKG_VERSION")), MUTED));
                        }
                        if room > 480.0 {
                            sep(ui);
                            ui.label(small(format!("{} chats · {} facts", self.conversations.len(), self.facts.len()), MUTED));
                        }
                    });
                });
            });
    }

    fn sidebar(&mut self, ctx: &egui::Context) {
        let mut open_id = None;
        let mut delete_id = None;
        let mut start_new = false;
        egui::SidePanel::left("chats")
            .resizable(true)
            .default_width(260.0)
            .width_range(220.0..=360.0)
            .frame(egui::Frame::new().fill(SIDEBAR).inner_margin(Margin::same(14)).stroke(Stroke::new(1.0_f32, BORDER)))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    logo(ui, 30.0);
                    ui.label(RichText::new(&self.assistant_name).size(17.0).strong().color(TEXT));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| chip(ui, "local", None));
                });
                ui.add_space(4.0);
                let new_btn = egui::Button::new(RichText::new("+   New chat").strong())
                    .min_size(egui::vec2(ui.available_width(), 38.0));
                if ui.add(new_btn).on_hover_text("Start a new conversation").clicked() {
                    start_new = true;
                }
                let hint = if self.recall_ready && self.meaning_search {
                    "🔍 Search chats, press Enter"
                } else {
                    "🔍 Search chats"
                };
                let r = ui.add(
                    egui::TextEdit::singleline(&mut self.chat_search)
                        .hint_text(hint)
                        .desired_width(f32::INFINITY)
                        .margin(Margin::symmetric(10, 7)),
                );
                if r.changed() && self.chat_search.trim().is_empty() {
                    self.search_hits = None;
                }
                if self.recall_ready {
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut self.meaning_search, RichText::new("Search by meaning").size(12.0).color(MUTED))
                            .on_hover_text("Finds chats about the same thing even if the words differ");
                        if self.search_rx.is_some() {
                            ui.spinner();
                        }
                    });
                    let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if enter && self.meaning_search && self.chat_search.trim().len() >= 3 && self.search_rx.is_none() {
                        let q = self.chat_search.trim().to_string();
                        let (tx, rx) = channel();
                        self.search_rx = Some(rx);
                        let ctx2 = ctx.clone();
                        std::thread::spawn(move || {
                            let _ = tx.send(recall::search(OLLAMA_URL, &q, 8));
                            ctx2.request_repaint();
                        });
                    }
                }
                ui.add_space(4.0);

                let bottom_h = 84.0;
                let today = chrono::Local::now().date_naive();
                let q = self.chat_search.to_lowercase();
                egui::ScrollArea::vertical()
                    .max_height((ui.available_height() - bottom_h).max(60.0))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if let Some(hits) = &self.search_hits {
                            caption(ui, "Best matches");
                            if hits.is_empty() {
                                ui.label(RichText::new("No close matches").color(MUTED));
                            }
                            for h in hits {
                                let r = egui::Frame::new()
                                    .fill(CARD)
                                    .stroke(Stroke::new(1.0_f32, BORDER))
                                    .corner_radius(CornerRadius::same(8))
                                    .inner_margin(Margin::symmetric(10, 8))
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        ui.label(RichText::new(&h.title).strong().color(TEXT));
                                        ui.label(RichText::new(&h.snippet).size(12.0).color(MUTED));
                                        ui.label(RichText::new(&h.date).size(11.0).color(MUTED));
                                    })
                                    .response
                                    .interact(egui::Sense::click());
                                if r.clicked() {
                                    open_id = Some(h.conversation_id);
                                }
                            }
                            ui.add_space(8.0);
                            caption(ui, "Title matches");
                        }
                        let mut last_group = "";
                        for c in &self.conversations {
                            if !q.is_empty() && !c.title.to_lowercase().contains(&q) {
                                continue;
                            }
                            let date = chrono::NaiveDate::parse_from_str(c.created_at.get(..10).unwrap_or(""), "%Y-%m-%d").ok();
                            let group = match date.map(|d| (today - d).num_days()) {
                                Some(0) => "Today",
                                Some(1) => "Yesterday",
                                Some(2..=7) => "Previous 7 days",
                                _ => "Earlier",
                            };
                            if group != last_group {
                                ui.add_space(6.0);
                                caption(ui, group);
                                last_group = group;
                            }
                            let selected = self.current == Some(c.id);
                            let (rect, r) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 32.0), egui::Sense::click());
                            let fill = if selected { HOVER } else if r.hovered() { Color32::from_rgb(0x18, 0x20, 0x31) } else { Color32::TRANSPARENT };
                            ui.painter().rect_filled(rect, CornerRadius::same(8), fill);
                            let galley = ui.painter().layout(
                                c.title.clone(),
                                egui::FontId::proportional(14.0),
                                if selected { TEXT } else { SOFT },
                                rect.width() - 20.0,
                            );
                            let galley = if galley.rows.len() > 1 {
                                let short: String = c.title.chars().take(30).collect::<String>() + "…";
                                ui.painter().layout_no_wrap(short, egui::FontId::proportional(14.0), if selected { TEXT } else { SOFT })
                            } else {
                                galley
                            };
                            let pos = egui::pos2(rect.left() + 10.0, rect.center().y - galley.size().y / 2.0);
                            ui.painter().galley(pos, galley, TEXT);
                            let r = r.on_hover_text(&c.title);
                            if r.clicked() {
                                open_id = Some(c.id);
                            }
                            r.context_menu(|ui| {
                                if ui.button("Delete chat").clicked() {
                                    delete_id = Some(c.id);
                                    ui.close_menu();
                                }
                            });
                        }
                        if self.conversations.is_empty() {
                            ui.label(RichText::new("No chats yet").color(MUTED));
                        }
                    });

                ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                    let w = ui.available_width();
                    if ui.add(egui::Button::new("⚙  Settings").frame(false).min_size(egui::vec2(w, 32.0))).clicked() {
                        self.show_settings = !self.show_settings;
                    }
                    let mem = format!("Memory  ({} facts)", self.facts.len());
                    if ui.add(egui::Button::new(mem).frame(false).min_size(egui::vec2(w, 32.0))).clicked() {
                        self.show_memory = !self.show_memory;
                    }
                    ui.separator();
                });
            });

        if !self.is_busy() {
            if start_new {
                self.new_chat();
            }
            if let Some(id) = open_id {
                self.open_conversation(id);
            }
            if let Some(id) = delete_id {
                let _ = self.db.delete_conversation(id);
                self.conversations = self.db.conversations().unwrap_or_default();
                if self.current == Some(id) {
                    self.new_chat();
                }
            }
        }
    }

    fn live_panel(&mut self, ctx: &egui::Context) {
        if !self.show_panel {
            return;
        }
        let mut refresh = false;
        let mut open_settings = false;
        // Set by the calendar controls: Some(None) = back to next 2 weeks, Some(Some(d)) = window starting d.
        let mut cal_jump: Option<Option<chrono::NaiveDate>> = None;
        egui::SidePanel::right("live")
            .resizable(true)
            .default_width(310.0)
            .width_range(260.0..=420.0)
            .frame(egui::Frame::new().fill(RIGHT).inner_margin(Margin::same(16)).stroke(Stroke::new(1.0_f32, BORDER)))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Live").size(16.0).strong().color(TEXT));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if self.live_rx.is_some() {
                            ui.spinner();
                        } else if ui.small_button("⟳").on_hover_text("Refresh now").clicked() {
                            refresh = true;
                        }
                        if !self.live.updated.is_empty() {
                            ui.label(RichText::new(format!("Updated {}", self.live.updated)).size(11.0).color(MUTED));
                        }
                    });
                });
                if !self.use_tools {
                    ui.label(RichText::new("Live tools are off (Settings).").color(MUTED));
                    return;
                }
                ui.spacing_mut().item_spacing.y = 12.0;

                // Weather and the calendar take the space above the pinned cards.
                // The pinned cards' height is measured each frame (self.pinned_h).
                let top_h = (ui.available_height() - self.pinned_h - 12.0).max(170.0);
                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), top_h),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_min_height(top_h);
                        // Weather
                        card().show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            let title = if self.home.trim().is_empty() {
                                "Weather".to_string()
                            } else {
                                format!("Weather · {}", self.home.trim())
                            };
                            caption(ui, &title);
                            match &self.live.weather {
                                None if self.home.trim().is_empty() => {
                                    if ui.link("Set your home town in Settings").clicked() {
                                        open_settings = true;
                                    }
                                }
                                None => {
                                    ui.label(RichText::new("Loading…").color(MUTED));
                                }
                                Some(Err(e)) => {
                                    ui.label(RichText::new(e).color(RED));
                                }
                                Some(Ok(w)) => {
                                    let c = &w["current"];
                                    ui.horizontal(|ui| {
                                        let t = c["temperature_f"].as_f64().map(|t| format!("{t:.0}°")).unwrap_or("--".into());
                                        ui.label(RichText::new(t).size(34.0).strong().color(TEXT));
                                        ui.vertical(|ui| {
                                            ui.add_space(6.0);
                                            ui.label(RichText::new(c["conditions"].as_str().unwrap_or("")).color(SOFT));
                                            if let Some(f) = c["feels_like_f"].as_f64() {
                                                ui.label(RichText::new(format!("Feels like {f:.0}°")).size(12.0).color(MUTED));
                                            }
                                        });
                                    });
                                    let days = w["forecast"].as_array().cloned().unwrap_or_default();
                                    egui::Grid::new("fc").num_columns(4).spacing([14.0, 2.0]).show(ui, |ui| {
                                        for d in days.iter().skip(1).take(4) {
                                            ui.label(RichText::new(panel::weekday(d["date"].as_str().unwrap_or(""))).size(12.0).color(MUTED));
                                        }
                                        ui.end_row();
                                        for d in days.iter().skip(1).take(4) {
                                            let hi = d["high_f"].as_f64().unwrap_or(0.0);
                                            let lo = d["low_f"].as_f64().unwrap_or(0.0);
                                            ui.label(RichText::new(format!("{hi:.0}° / {lo:.0}°")).size(12.0).color(TEXT));
                                        }
                                        ui.end_row();
                                    });
                                }
                            }
                        });

                        // Calendar: any 2-week window (next 2 weeks by default), grouped by day,
                        // filling the remaining height.
                        let fill_h = (ui.available_height() - 4.0).max(130.0);
                        card().show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            caption(ui, &panel::range_label(self.cal_start));
                            // Controls: previous / pick a date / next / back to now.
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                let today = chrono::Local::now().date_naive();
                                let base = self.cal_start.unwrap_or(today);
                                let step = chrono::Duration::days(panel::CAL_DAYS);
                                if ui.small_button("‹").on_hover_text("Previous 2 weeks").clicked() {
                                    cal_jump = Some(Some(base - step));
                                }
                                let before = self.cal_pick;
                                ui.add(
                                    egui_extras::DatePickerButton::new(&mut self.cal_pick)
                                        .id_salt("cal_pick")
                                        .format("%b %-d, %Y")
                                        .calendar_week(false)
                                        .show_icon(false),
                                )
                                .on_hover_text("Pick any start date (month and year too)");
                                if self.cal_pick != before {
                                    cal_jump = Some(Some(self.cal_pick));
                                }
                                if ui.small_button("›").on_hover_text("Next 2 weeks after this").clicked() {
                                    cal_jump = Some(Some(base + step));
                                }
                                if self.cal_rx.is_some() {
                                    ui.spinner();
                                }
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    let browsing = self.cal_start.is_some();
                                    if ui
                                        .add_enabled(browsing, egui::Button::new(RichText::new("Reset").size(12.0)))
                                        .on_hover_text("Back to the next 2 weeks from today")
                                        .on_disabled_hover_text("Already showing the next 2 weeks")
                                        .clicked()
                                    {
                                        cal_jump = Some(None);
                                    }
                                });
                            });
                            egui::ScrollArea::vertical()
                                .id_salt("cal")
                                .max_height((fill_h - 84.0).max(40.0))
                                .auto_shrink([false, false])
                                .show(ui, |ui| match &self.live.events {
                                    None if !google::is_connected() => {
                                        if ui.link("Connect Google in Settings").clicked() {
                                            open_settings = true;
                                        }
                                    }
                                    None => {
                                        ui.label(RichText::new("Loading…").color(MUTED));
                                    }
                                    Some(Err(e)) => {
                                        ui.label(RichText::new(e).color(RED));
                                    }
                                    Some(Ok(list)) if list.is_empty() => {
                                        let msg = if self.cal_start.is_some() {
                                            "Nothing on your calendar for these 2 weeks"
                                        } else {
                                            "Nothing on your calendar for the next 2 weeks"
                                        };
                                        ui.label(RichText::new(msg).color(MUTED));
                                    }
                                    Some(Ok(list)) => {
                                        ui.spacing_mut().item_spacing.y = 6.0;
                                        let mut last_day = String::new();
                                        for ev in list {
                                            let start = ev["start"].as_str().unwrap_or("");
                                            let all_day = ev["all_day"].as_bool().unwrap_or(false);
                                            let day = panel::day_label(start);
                                            if day != last_day {
                                                ui.add_space(4.0);
                                                let color = if day == "Today" { ACCENT } else { SOFT };
                                                ui.label(RichText::new(&day).size(12.5).strong().color(color));
                                                last_day = day;
                                            }
                                            ui.horizontal_top(|ui| {
                                                let (rect, _) = ui.allocate_exact_size(egui::vec2(3.0, 32.0), egui::Sense::hover());
                                                let bar = ev["color"]
                                                    .as_str()
                                                    .and_then(hex_color)
                                                    .unwrap_or(if all_day { GREEN } else { ACCENT });
                                                ui.painter().rect_filled(rect, CornerRadius::same(2), bar);
                                                ui.vertical(|ui| {
                                                    ui.spacing_mut().item_spacing.y = 1.0;
                                                    ui.add(
                                                        egui::Label::new(
                                                            RichText::new(ev["title"].as_str().unwrap_or("(no title)")).color(TEXT),
                                                        )
                                                        .wrap(),
                                                    );
                                                    let mut when = panel::time_label(start, all_day);
                                                    if !ev["main_calendar"].as_bool().unwrap_or(true) {
                                                        if let Some(c) = ev["calendar"].as_str() {
                                                            when.push_str(" · ");
                                                            when.push_str(c);
                                                        }
                                                    }
                                                    if let Some(loc) = ev["location"].as_str().filter(|l| !l.is_empty()) {
                                                        when.push_str(" · ");
                                                        when.push_str(&loc.chars().take(40).collect::<String>());
                                                    }
                                                    ui.label(RichText::new(when).size(12.0).color(MUTED));
                                                });
                                            });
                                        }
                                    }
                                });
                        });
                    },
                );

                // Pinned group: sits right below the calendar, which was sized so
                // this group ends exactly at the bottom of the panel.
                let y0 = ui.cursor().top();
                {
                    for (title, rows, list, hint) in [
                        ("Crypto", &self.live.crypto, &self.watch_crypto, "Add crypto symbols in Settings"),
                        ("Stocks", &self.live.stocks, &self.watch_stocks, "Add stock symbols in Settings"),
                    ] {
                        pinned_card(ui, |ui| {
                            caption(ui, title);
                            if rows.is_empty() {
                                if list.trim().is_empty() {
                                    if ui.link(hint).clicked() {
                                        open_settings = true;
                                    }
                                } else {
                                    ui.label(RichText::new("Loading…").color(MUTED));
                                }
                            }
                            for w in rows.iter() {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(&w.symbol).strong().color(TEXT));
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        match w.change_pct {
                                            Some(p) => {
                                                let c = if p >= 0.0 { GREEN } else { RED };
                                                ui.label(RichText::new(format!("{p:+.2}%")).color(c));
                                            }
                                            None => {
                                                ui.label(RichText::new("—").color(MUTED));
                                            }
                                        }
                                        let price = w.price.map(panel::money).unwrap_or_else(|| "n/a".into());
                                        ui.label(RichText::new(price).color(SOFT));
                                    });
                                });
                            }
                        });
                    }

                }
                let measured = ui.cursor().top() - y0;
                if (measured - self.pinned_h).abs() > 1.0 {
                    self.pinned_h = measured;
                    ctx.request_repaint();
                }
            });
        if refresh {
            self.live_at = None;
            self.refresh_live(ctx);
            self.sync_usage_in_background(ctx);
        }
        if let Some(window) = cal_jump {
            self.set_calendar_window(ctx, window);
        }
        if open_settings {
            self.show_settings = true;
        }
    }

    fn header(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("header")
            .frame(egui::Frame::new().fill(BG).inner_margin(Margin::symmetric(22, 12)).stroke(Stroke::new(1.0_f32, BORDER)))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(self.current_title()).size(15.5).strong().color(TEXT));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let busy = self.is_busy() || self.briefing_rx.is_some();
                        if ui
                            .add_enabled(!busy && self.model_ready(), egui::Button::new("Briefing"))
                            .on_hover_text("Make today's briefing now")
                            .clicked()
                        {
                            self.start_briefing_fetch(ctx);
                        }
                        let label = if self.show_panel { "Hide live panel" } else { "Show live panel" };
                        if ui.button(label).clicked() {
                            self.show_panel = !self.show_panel;
                            self.set("show_panel", if self.show_panel { "1" } else { "0" });
                        }
                        if web::search_enabled() {
                            let left = self.usage.remaining();
                            let dot = if self.usage.percent() >= 90 { RED } else if self.usage.percent() >= 75 { AMBER } else { GREEN };
                            chip(ui, &format!("Web searches: {} left", fmt_num(left)), Some(dot));
                        }
                        let before = self.model.clone();
                        let ok = self.models.contains(&self.model);
                        egui::ComboBox::from_id_salt("model")
                            .selected_text(RichText::new(self.model.clone()).color(if ok { GREEN } else { AMBER }))
                            .width(210.0)
                            .show_ui(ui, |ui| {
                                for m in &self.models {
                                    ui.selectable_value(&mut self.model, m.clone(), m);
                                }
                                ui.separator();
                                if ui.button("Refresh model list").clicked() {
                                    self.refresh_models();
                                }
                            });
                        if self.model != before {
                            self.set("model", &self.model);
                            self.status = "Ready".into();
                        }
                    });
                });
            });
    }

    fn input_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::bottom("input")
            .frame(egui::Frame::new().fill(BG).inner_margin(Margin { left: 22, right: 22, top: 6, bottom: 16 }))
            .show(ctx, |ui| {
                let side = ((ui.available_width() - CHAT_WIDTH) / 2.0).max(0.0);
                ui.horizontal(|ui| {
                    ui.add_space(side);
                    ui.vertical(|ui| {
                        ui.set_width(ui.available_width().min(CHAT_WIDTH).max(240.0));
                        let input_id = egui::Id::new("chat_input");
                        let focused = ui.memory(|m| m.has_focus(input_id));
                        let enter = focused && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
                        let mut clicked = false;
                        let mut toggle_voice = false;
                        if let Some(fact) = self.suggested.clone() {
                            let mut save = false;
                            let mut dismiss = false;
                            egui::Frame::new()
                                .fill(Color32::from_rgb(0x14, 0x22, 0x3D))
                                .stroke(Stroke::new(1.0_f32, ACCENT.gamma_multiply(0.6)))
                                .corner_radius(CornerRadius::same(12))
                                .inner_margin(Margin::symmetric(14, 8))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.horizontal(|ui| {
                                        ui.label(RichText::new("Remember this?").strong().color(TEXT));
                                        ui.label(RichText::new(format!("“{fact}”")).color(SOFT));
                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                            dismiss = ui.button("Not now").clicked();
                                            save = ui
                                                .add(egui::Button::new(RichText::new("Save").color(Color32::WHITE)).fill(ACCENT))
                                                .clicked();
                                        });
                                    });
                                });
                            ui.add_space(6.0);
                            if save {
                                let _ = self.db.add_fact(&fact);
                                self.facts = self.db.facts().unwrap_or_default();
                                self.status = format!("Saved to memory: {fact}");
                                self.suggested = None;
                            } else if dismiss {
                                self.suggested = None;
                            }
                        }
                        egui::Frame::new()
                            .fill(CARD)
                            .stroke(Stroke::new(1.0_f32, BORDER_STRONG))
                            .corner_radius(CornerRadius::same(16))
                            .inner_margin(Margin { left: 16, right: 10, top: 10, bottom: 10 })
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                let hint = format!("Ask {} anything…   (Enter to send, Shift+Enter for a new line)", self.assistant_name);
                                let r = ui.add(
                                    egui::TextEdit::multiline(&mut self.input)
                                        .id(input_id)
                                        .hint_text(hint)
                                        .desired_rows(2)
                                        .frame(false)
                                        .desired_width(f32::INFINITY),
                                );
                                if !r.has_focus() && !self.show_settings && !self.show_memory && self.usage_alert.is_none() && !ctx.wants_keyboard_input() {
                                    r.request_focus();
                                }
                                ui.horizontal(|ui| {
                                    if ui
                                        .selectable_label(self.use_tools, if self.use_tools { "Live tools on" } else { "Live tools off" })
                                        .on_hover_text("Web search, weather, prices, calendar and contacts")
                                        .clicked()
                                    {
                                        self.use_tools = !self.use_tools;
                                        self.set("use_tools", if self.use_tools { "1" } else { "0" });
                                    }
                                    // Voice activation switch: OFF closes the microphone completely,
                                    // so the headset is free for games, calls and so on.
                                    let state = self.listener.as_ref().map(|l| l.state()).unwrap_or(voice::ListenState::Off);
                                    let on = self.wake_on;
                                    let switch = egui::Button::new(
                                        RichText::new(if on { "Voice ON" } else { "Voice OFF" }).strong().size(12.5).color(if on { Color32::WHITE } else { SOFT }),
                                    )
                                    .fill(if on { Color32::from_rgb(0x1F, 0x7A, 0x56) } else { HOVER })
                                    .stroke(egui::Stroke::new(1.0_f32, if on { GREEN } else { BORDER_STRONG }))
                                    .corner_radius(CornerRadius::same(12))
                                    .min_size(egui::vec2(86.0, 26.0));
                                    let switch = ui.add(switch).on_hover_text(if on {
                                        "Voice activation is on: the microphone is listening for the wake word.\nClick to turn it off and free your headset (Ctrl+Shift+M)."
                                    } else {
                                        "Voice activation is off: the microphone is closed.\nClick to turn it back on (Ctrl+Shift+M)."
                                    });
                                    if switch.clicked() {
                                        toggle_voice = true;
                                    }
                                    if toggle_voice {
                                        self.toggle_voice(ctx);
                                    }
                                    if on {
                                        let (dot, label) = match state {
                                            voice::ListenState::Off => (AMBER, "Needs setup in Settings".to_string()),
                                            voice::ListenState::Waiting => (GREEN, format!("Say \"Hey {}\"", self.assistant_name)),
                                            voice::ListenState::Hearing => (GREEN, "Hearing you…".to_string()),
                                            voice::ListenState::Transcribing => (ACCENT, "Understanding…".to_string()),
                                            voice::ListenState::Awake => (ACCENT, "Listening — go ahead".to_string()),
                                        };
                                        ui.label(RichText::new(label).size(12.0).color(dot));
                                    } else {
                                        ui.label(RichText::new("Mic closed").size(12.0).color(MUTED));
                                    }
                                    ui.label(RichText::new(&self.status).size(12.0).color(MUTED));
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        let busy = self.is_busy();
                                        let send = egui::Button::new(RichText::new(if busy { "Working…" } else { "Send" }).strong().color(Color32::WHITE))
                                            .fill(ACCENT)
                                            .min_size(egui::vec2(84.0, 36.0))
                                            .corner_radius(CornerRadius::same(10));
                                        clicked = ui.add_enabled(!busy, send).clicked();
                                        if self.utter.is_some() {
                                            let stop = egui::Button::new(RichText::new("■  Stop talking").color(Color32::WHITE))
                                                .fill(RED.gamma_multiply(0.8))
                                                .min_size(egui::vec2(0.0, 36.0))
                                                .corner_radius(CornerRadius::same(10));
                                            if ui.add(stop).on_hover_text("Or press Esc, or say \"Hey Jarvis, stop\"").clicked() {
                                                self.stop_speaking();
                                            }
                                        }
                                    });
                                });
                            });
                        if enter || clicked {
                            self.send(ctx);
                        }
                    });
                });
            });
    }

    fn chat_area(&mut self, ctx: &egui::Context) {
        let mut starter: Option<String> = None;
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(BG).inner_margin(Margin::symmetric(22, 0)))
            .show(ctx, |ui| {
                let jump = std::mem::take(&mut self.scroll_to_bottom);
                let area = egui::ScrollArea::vertical().stick_to_bottom(true).auto_shrink([false, false]);
                area.show(ui, |ui| {
                    let side = ((ui.available_width() - CHAT_WIDTH) / 2.0).max(0.0);
                    ui.horizontal(|ui| {
                        ui.add_space(side);
                        ui.vertical(|ui| {
                            let width = ui.available_width().min(CHAT_WIDTH).max(240.0);
                            ui.set_width(width);
                            ui.add_space(24.0);
                            if self.messages.is_empty() && !self.is_busy() {
                                starter = self.welcome(ui);
                                return;
                            }
                            let name = self.assistant_name.clone();
                            for (i, m) in self.messages.iter().enumerate() {
                                if m.role == "user" {
                                    user_bubble(ui, &m.content, width);
                                } else {
                                    assistant_message(ui, &mut self.md_cache, i, &name, &m.content, &m.tools, false);
                                }
                                ui.add_space(14.0);
                            }
                            if self.is_busy() {
                                let tools = self.partial_tools.join(",");
                                assistant_message(ui, &mut self.md_cache, usize::MAX, &name, &self.partial, &tools, true);
                            }
                            ui.add_space(16.0);
                            if jump {
                                ui.scroll_to_cursor(Some(Align::BOTTOM));
                            }
                        });
                    });
                });
            });
        if let Some(s) = starter {
            self.input = s;
            self.send(ctx);
        }
    }

    /// Empty-chat greeting with one-click starters. Returns a starter if clicked.
    fn welcome(&self, ui: &mut egui::Ui) -> Option<String> {
        let mut picked = None;
        ui.add_space(40.0);
        let hour = chrono::Local::now().format("%H").to_string().parse::<u32>().unwrap_or(12);
        let part = if hour < 12 { "Good morning" } else if hour < 17 { "Good afternoon" } else { "Good evening" };
        let greet = if self.user_name.trim().is_empty() {
            format!("{part}.")
        } else {
            format!("{part}, {}.", self.user_name.trim())
        };
        ui.label(RichText::new(greet).size(28.0).strong().color(TEXT));
        ui.label(
            RichText::new(format!(
                "{} · Running privately on your PC",
                chrono::Local::now().format("%A, %B %-d")
            ))
            .color(MUTED),
        );
        ui.add_space(18.0);
        let mut starters = vec!["What's my day look like?", "Check my watchlist", "What's the weather this week?"];
        if web::search_enabled() {
            starters.push("Research a topic for me: ");
        }
        ui.horizontal_wrapped(|ui| {
            for s in starters {
                let b = egui::Button::new(RichText::new(s.trim_end_matches(": ")).color(TEXT))
                    .corner_radius(CornerRadius::same(18))
                    .min_size(egui::vec2(0.0, 36.0));
                if ui.add(b).clicked() {
                    picked = Some(s.to_string());
                }
            }
        });
        // "Research…" should let the user finish the sentence instead of sending.
        if picked.as_deref() == Some("Research a topic for me: ") {
            return None.or_else(|| {
                ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("prefill"), "Research ".to_string()));
                None
            });
        }
        picked
    }

    // ------------------------------------------------------------ windows

    fn usage_window(&mut self, ctx: &egui::Context) {
        let Some(level) = self.usage_alert else { return };
        let u = self.usage.clone();
        let (title, msg) = match level {
            100 => (
                "Web search limit reached",
                format!(
                    "You've used all {} of your web searches for this month.\n\n\
                     Jarvis will stop searching the web until the allowance resets on the 1st. \
                     Everything else still works.",
                    u.limit
                ),
            ),
            90 => (
                "Almost out of web searches",
                format!("Heads up: you've used {} of {} web searches this month. Only {} left until the 1st.", u.used, u.limit, u.remaining()),
            ),
            _ => (
                "Web search usage",
                format!("You've used {} of your {} free web searches this month ({} left). They reset on the 1st.", u.used, u.limit, u.remaining()),
            ),
        };
        let mut close = false;
        egui::Window::new(title)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.set_max_width(380.0);
                ui.label(msg);
                ui.add_space(8.0);
                ui.add(egui::ProgressBar::new((u.percent().min(100) as f32) / 100.0).show_percentage());
                ui.add_space(8.0);
                if ui.button("OK").clicked() {
                    close = true;
                }
            });
        if close {
            web::mark_warned(level);
            self.usage = web::usage();
            self.usage_alert = self.usage.pending_alert();
        }
    }

    fn memory_window(&mut self, ctx: &egui::Context) {
        let mut open = self.show_memory;
        let mut delete: Option<i64> = None;
        egui::Window::new("Memory").open(&mut open).default_width(440.0).show(ctx, |ui| {
            ui.label(RichText::new("Facts the assistant always knows. Tip: type /remember <fact> in chat.").color(MUTED));
            ui.separator();
            egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                if self.facts.is_empty() {
                    ui.label(RichText::new("Nothing saved yet.").color(MUTED));
                }
                for f in &self.facts {
                    ui.horizontal(|ui| {
                        if ui.small_button("🗑").on_hover_text("Forget").clicked() {
                            delete = Some(f.id);
                        }
                        ui.label(&f.text);
                    });
                }
            });
            ui.separator();
            ui.horizontal(|ui| {
                let r = ui.add(egui::TextEdit::singleline(&mut self.new_fact).hint_text("Add a fact…").desired_width(300.0));
                let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if (ui.button("Add").clicked() || enter) && !self.new_fact.trim().is_empty() {
                    let _ = self.db.add_fact(self.new_fact.trim());
                    self.new_fact.clear();
                    self.facts = self.db.facts().unwrap_or_default();
                }
            });
        });
        if let Some(id) = delete {
            let _ = self.db.delete_fact(id);
            self.facts = self.db.facts().unwrap_or_default();
        }
        self.show_memory = open;
    }

    fn settings_window(&mut self, ctx: &egui::Context) {
        let mut open = self.show_settings;
        let mut live_changed = false;
        egui::Window::new("Settings").open(&mut open).default_width(480.0).show(ctx, |ui| {
            egui::ScrollArea::vertical().max_height(560.0).show(ui, |ui| {
                caption(ui, "You");
                egui::Grid::new("you").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
                    ui.label("Your name");
                    if ui.add(egui::TextEdit::singleline(&mut self.user_name).hint_text("e.g. Don")).lost_focus() {
                        self.set("user_name", &self.user_name);
                    }
                    ui.end_row();
                    ui.label("Home town");
                    if ui.add(egui::TextEdit::singleline(&mut self.home).hint_text("City, ST")).lost_focus() {
                        self.set("home_location", &self.home);
                        live_changed = true;
                    }
                    ui.end_row();
                    ui.label("Assistant name");
                    if ui.text_edit_singleline(&mut self.assistant_name).lost_focus() {
                        self.set("assistant_name", &self.assistant_name);
                        self.restart_listener(ctx); // the wake word follows the name
                    }
                    ui.end_row();
                });

                ui.add_space(8.0);
                caption(ui, "Live panel watchlist");
                egui::Grid::new("watch").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
                    ui.label("Crypto");
                    if ui.add(egui::TextEdit::singleline(&mut self.watch_crypto).hint_text("BTC, ETH, SOL")).lost_focus() {
                        self.set("watch_crypto", &self.watch_crypto);
                        live_changed = true;
                    }
                    ui.end_row();
                    ui.label("Stocks");
                    if ui.add(egui::TextEdit::singleline(&mut self.watch_stocks).hint_text("AAPL, MSFT, ^GSPC")).lost_focus() {
                        self.set("watch_stocks", &self.watch_stocks);
                        live_changed = true;
                    }
                    ui.end_row();
                });

                ui.add_space(8.0);
                caption(ui, "Answers");
                if ui
                    .checkbox(&mut self.think_typed, "Let the model think before typed answers")
                    .on_hover_text("Slower (often 10+ seconds before the answer starts) but sometimes better on hard questions. Voice questions always get a quick answer.")
                    .changed()
                {
                    self.set("think_typed", if self.think_typed { "1" } else { "0" });
                }

                ui.add_space(8.0);
                caption(ui, "Morning briefing");
                if ui.checkbox(&mut self.briefing_on, "Show a briefing the first time Jarvis starts each day").changed() {
                    self.set("briefing_on", if self.briefing_on { "1" } else { "0" });
                }
                ui.horizontal(|ui| {
                    ui.label("News topics");
                    if ui
                        .add(egui::TextEdit::singleline(&mut self.news_topics).hint_text("e.g. Central Texas, VA benefits, Bitcoin").desired_width(280.0))
                        .on_hover_text("Up to 3 topics. Each uses one web search per briefing. Leave empty for no news.")
                        .lost_focus()
                    {
                        self.set("news_topics", &self.news_topics);
                    }
                });
                ui.label(RichText::new("Includes weather, today's and tomorrow's events, and your watchlist. Use the Briefing button any time.").size(12.0).color(MUTED));

                ui.add_space(8.0);
                caption(ui, "Market rundown (Portfolio Management + Crypto Forecaster)");
                if ui
                    .checkbox(&mut self.market_on, "Let Jarvis update and summarize my two apps")
                    .on_hover_text("Ask \"Hey Jarvis, give me the rundown\". Jarvis runs both apps' update-only mode (no windows), then reads their status files.")
                    .changed()
                {
                    self.set("market_on", if self.market_on { "1" } else { "0" });
                    self.apply_market();
                }
                let mut market_changed = false;
                for (label, key, hint, value) in [
                    ("Portfolio Management .exe", "market_portfolio_exe", market::DEFAULT_PORTFOLIO_EXE, &mut self.market_portfolio_exe),
                    ("Forecaster run_auto.py", "market_forecaster", market::DEFAULT_FORECASTER, &mut self.market_forecaster),
                    ("Status files folder", "market_status_dir", market::DEFAULT_STATUS_DIR, &mut self.market_status_dir),
                ] {
                    ui.horizontal(|ui| {
                        ui.label(label);
                        let r = ui.add(egui::TextEdit::singleline(value).hint_text(hint).desired_width(420.0));
                        if r.lost_focus() {
                            self.db.set_setting(key, value.trim());
                            market_changed = true;
                        }
                    });
                }
                if market_changed {
                    self.apply_market();
                }
                ui.label(RichText::new("Only these two programs are ever run. Prices younger than 10 minutes are reused, to save your 25 Alpha Vantage requests a day. The morning briefing includes the last saved data.").size(12.0).color(MUTED));

                ui.add_space(8.0);
                caption(ui, "Search past chats by meaning");
                if self.recall_ready {
                    let (done, total) = self.recall_counts;
                    ui.colored_label(GREEN, format!("On — {done} of {total} messages indexed"));
                    ui.label(RichText::new("Type in the chat search and press Enter, or ask Jarvis \"what did we say about…\".").size(12.0).color(MUTED));
                } else if self.pull_rx.is_some() {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(format!("Downloading the search model ({})…", recall::EMBED_SIZE));
                    });
                } else if self.models.is_empty() {
                    ui.label(RichText::new("Start Ollama first.").color(MUTED));
                } else {
                    ui.label(format!(
                        "Needs a small search model ({}, runs on your PC).",
                        recall::EMBED_SIZE
                    ));
                    if ui.button(format!("Download {}", recall::EMBED_MODEL)).clicked() {
                        let (tx, rx) = channel();
                        self.pull_rx = Some(rx);
                        let ctx2 = ctx.clone();
                        std::thread::spawn(move || {
                            let _ = tx.send(ollama::pull(OLLAMA_URL, recall::EMBED_MODEL));
                            ctx2.request_repaint();
                        });
                    }
                }

                ui.add_space(8.0);
                caption(ui, "Suggested memories");
                if ui
                    .checkbox(&mut self.suggest_on, "Offer to remember lasting facts I mention")
                    .on_hover_text("After a reply, Jarvis may ask \"Remember this?\". Nothing is saved unless you click Save.")
                    .changed()
                {
                    self.set("suggest_memories", if self.suggest_on { "1" } else { "0" });
                }

                ui.add_space(8.0);
                caption(ui, "Startup");
                if ui
                    .checkbox(&mut self.autostart, "Start Jarvis when Windows starts")
                    .on_hover_text("Adds Jarvis to your Windows startup apps (no admin needed)")
                    .changed()
                {
                    match autostart::set(self.autostart) {
                        Ok(()) => {
                            self.status = if self.autostart {
                                "Jarvis will start with Windows".into()
                            } else {
                                "Jarvis won't start with Windows".into()
                            };
                        }
                        Err(e) => {
                            self.autostart = autostart::is_enabled();
                            self.status = format!("Couldn't change startup setting: {e}");
                        }
                    }
                }

                ui.add_space(8.0);
                caption(ui, "Phone access (through Tailscale)");
                if ui
                    .checkbox(&mut self.phone_on, "Let my phone use Jarvis")
                    .on_hover_text("Serves a phone-friendly chat page on this PC only. Tailscale makes it reachable from your own devices.")
                    .changed()
                {
                    self.set("phone_on", if self.phone_on { "1" } else { "0" });
                    self.push_phone_snapshot();
                }
                egui::Grid::new("phone").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
                    ui.label("PIN (optional)");
                    if ui
                        .add(egui::TextEdit::singleline(&mut self.phone_pin).password(true).hint_text("e.g. 4–8 digits"))
                        .on_hover_text("If set, the phone asks for it once. Leave empty to rely on Tailscale alone.")
                        .lost_focus()
                    {
                        let pin = self.phone_pin.trim().to_string();
                        self.phone_pin = pin.clone();
                        self.set("phone_pin", &pin);
                        self.push_phone_snapshot();
                    }
                    ui.end_row();
                });
                if let Some(e) = &self.phone_error {
                    ui.colored_label(RED, e);
                } else {
                    ui.label(
                        RichText::new(format!(
                            "One-time setup: install Tailscale on this PC and your phone (same account), then run \
                             in Command Prompt:  {}  It prints your private https:// address; open it on your phone \
                             and choose Add to Home Screen.",
                            phone::serve_command()
                        ))
                        .small()
                        .color(MUTED),
                    );
                    if ui.small_button("Copy command").clicked() {
                        ui.ctx().copy_text(phone::serve_command());
                        self.status = "Copied. Paste it into Command Prompt".into();
                    }
                }

                ui.add_space(8.0);
                caption(ui, "Tools");
                if ui.checkbox(&mut self.use_tools, "Live tools (web, weather, stocks, crypto, Google)").changed() {
                    self.set("use_tools", if self.use_tools { "1" } else { "0" });
                }
                ui.horizontal(|ui| {
                    ui.label("Model (manual)");
                    if ui.text_edit_singleline(&mut self.model).lost_focus() {
                        self.set("model", &self.model);
                    }
                });

                ui.add_space(8.0);
                caption(ui, "Web search (Tavily key, free at app.tavily.com)");
                ui.horizontal(|ui| {
                    let r = ui.add(egui::TextEdit::singleline(&mut self.tavily_key).password(true).hint_text("tvly-…").desired_width(260.0));
                    if r.lost_focus() || ui.button("Save").clicked() {
                        web::set_api_key(&self.tavily_key);
                        self.sync_usage_in_background(ctx);
                        self.status = if web::search_enabled() { "Web search is on".into() } else { "Web search key removed".into() };
                    }
                    if web::search_enabled() {
                        ui.colored_label(GREEN, "on");
                    }
                });
                if web::search_enabled() {
                    let u = self.usage.clone();
                    ui.horizontal(|ui| {
                        ui.label(format!(
                            "This month: {} of {} used ({} left){}",
                            u.used, u.limit, u.remaining(),
                            if u.official { "" } else { " — counted by Jarvis" }
                        ));
                        if ui.small_button("Refresh").clicked() {
                            self.sync_usage_in_background(ctx);
                        }
                    });
                    ui.add(egui::ProgressBar::new((u.percent().min(100) as f32) / 100.0).desired_width(320.0));
                    ui.label(RichText::new("Alerts at 75%, 90% and 100%. Resets on the 1st of each month.").size(12.0).color(MUTED));
                }

                ui.add_space(8.0);
                caption(ui, "Google Calendar & Contacts");
                ui.horizontal(|ui| {
                    if self.google_rx.is_some() {
                        ui.spinner();
                        ui.label("Waiting for sign-in in your browser…");
                    } else if google::is_connected() {
                        ui.colored_label(GREEN, "Connected (read-only)");
                        if ui.button("Disconnect").clicked() {
                            google::disconnect();
                            self.status = "Google disconnected".into();
                            live_changed = true;
                        }
                    } else if ui.button("Connect Google…").clicked() {
                        let (tx, rx) = channel();
                        self.google_rx = Some(rx);
                        let ctx2 = ctx.clone();
                        std::thread::spawn(move || {
                            let _ = tx.send(google::connect());
                            ctx2.request_repaint();
                        });
                    }
                });

                if google::is_connected() {
                    ui.horizontal(|ui| {
                        ui.label("Also show these calendars");
                        let r = ui
                            .add(egui::TextEdit::singleline(&mut self.extra_calendars).hint_text("home, Family").desired_width(200.0))
                            .on_hover_text("Names of calendars from \"Other calendars\" in Google, separated by commas");
                        if r.lost_focus() {
                            self.set("extra_calendars", &self.extra_calendars);
                            google::set_extra_calendars(&self.extra_calendars);
                            live_changed = true;
                        }
                    });
                    ui.horizontal(|ui| {
                        if self.cal_names_rx.is_some() {
                            ui.spinner();
                        } else if ui.small_button("Show my calendar names").clicked() {
                            let (tx, rx) = channel();
                            self.cal_names_rx = Some(rx);
                            let ctx2 = ctx.clone();
                            std::thread::spawn(move || {
                                let r = google::calendar_list().map(|l| l.into_iter().map(|c| c.name).collect());
                                let _ = tx.send(r);
                                ctx2.request_repaint();
                            });
                        }
                        match &self.cal_names {
                            Some(Ok(names)) => {
                                ui.label(RichText::new(names.join(", ")).size(12.0).color(MUTED));
                            }
                            Some(Err(e)) => {
                                ui.label(RichText::new(e).size(12.0).color(RED));
                            }
                            None => {}
                        }
                    });
                }

                ui.add_space(8.0);
                caption(ui, "Voice");
                ui.label(RichText::new(format!("Say \"Hey {0}\" and your request (\"Hey {0}, what's on my calendar?\"), or just \"Hey {0}\", wait for the beep, then ask. Speech is turned into text on this PC; nothing is recorded or sent anywhere.", self.assistant_name)).size(12.0).color(MUTED));
                let mut voice_changed = false;
                if ui.checkbox(&mut self.wake_on, format!("Listen for \"Hey {}\"", self.assistant_name)).changed() {
                    self.set("wake_on", if self.wake_on { "1" } else { "0" });
                    voice_changed = true;
                }
                if self.mic_list.is_empty() {
                    self.mic_list = voice::input_devices();
                }
                ui.horizontal(|ui| {
                    ui.label("Microphone");
                    let shown = if self.mic_device.is_empty() { "Windows default".to_string() } else { self.mic_device.clone() };
                    let mut picked: Option<String> = None;
                    egui::ComboBox::from_id_salt("mic_device").selected_text(shown).width(280.0).show_ui(ui, |ui| {
                        if ui.selectable_label(self.mic_device.is_empty(), "Windows default").clicked() {
                            picked = Some(String::new());
                        }
                        for name in &self.mic_list {
                            if ui.selectable_label(&self.mic_device == name, name).clicked() {
                                picked = Some(name.clone());
                            }
                        }
                    });
                    if let Some(p) = picked {
                        self.mic_device = p;
                        self.set("mic_device", &self.mic_device);
                        voice_changed = true;
                    }
                    if ui.small_button("↻").on_hover_text("Look for microphones again (e.g. after plugging in a headset)").clicked() {
                        self.mic_list = voice::input_devices();
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Speech model");
                    let current = voice::model_info(&self.speech_model).label;
                    let mut picked: Option<&'static str> = None;
                    ui.add_enabled_ui(self.speech_dl.is_none(), |ui| {
                        egui::ComboBox::from_id_salt("speech_model").selected_text(current).width(280.0).show_ui(ui, |ui| {
                            for m in voice::MODELS {
                                if ui.selectable_label(self.speech_model == m.id, format!("{}  ({} MB)", m.label, m.mb)).clicked() {
                                    picked = Some(m.id);
                                }
                            }
                        });
                    });
                    if let Some(id) = picked {
                        self.speech_model = id.to_string();
                        self.set("speech_model", id);
                        voice_changed = true;
                    }
                });
                if let Some((done, total, _)) = &self.speech_dl {
                    let got = done.load(Ordering::Relaxed);
                    ui.add(egui::ProgressBar::new((got as f32 / *total as f32).min(1.0)).text(format!("Downloading… {} of {} MB", got / 1_000_000, total / 1_000_000)));
                } else if voice::model_installed(&self.speech_model) {
                    ui.colored_label(GREEN, "Ready");
                } else {
                    let mb = voice::model_info(&self.speech_model).mb;
                    if ui.button(format!("Download speech model ({mb} MB, one time)")).clicked() {
                        self.start_speech_download(ctx);
                    }
                }
                if let Some(e) = &self.speech_dl_error {
                    ui.label(RichText::new(e).size(12.0).color(RED));
                }
                if voice_changed {
                    self.restart_listener(ctx);
                }

                ui.add_space(6.0);
                ui.label(RichText::new("Spoken replies").strong());
                ui.horizontal(|ui| {
                    ui.label("Read replies aloud");
                    let modes = [("voice", "When I ask by voice"), ("always", "Always"), ("off", "Off")];
                    let current = modes.iter().find(|m| m.0 == self.speak_mode).map(|m| m.1).unwrap_or(modes[0].1);
                    let mut picked: Option<&str> = None;
                    egui::ComboBox::from_id_salt("speak_mode").selected_text(current).show_ui(ui, |ui| {
                        for (id, label) in modes {
                            if ui.selectable_label(self.speak_mode == id, label).clicked() {
                                picked = Some(id);
                            }
                        }
                    });
                    if let Some(id) = picked {
                        self.speak_mode = id.to_string();
                        self.set("speak_mode", id);
                    }
                });
                if self.speaker_list.is_empty() {
                    self.speaker_list = tts::output_devices();
                }
                ui.horizontal(|ui| {
                    ui.label("Speaker / headphones");
                    let shown = if self.speaker_device.is_empty() { "Windows default".to_string() } else { self.speaker_device.clone() };
                    let mut picked: Option<String> = None;
                    egui::ComboBox::from_id_salt("speaker_device").selected_text(shown).width(260.0).show_ui(ui, |ui| {
                        if ui.selectable_label(self.speaker_device.is_empty(), "Windows default").clicked() {
                            picked = Some(String::new());
                        }
                        for name in &self.speaker_list {
                            if ui.selectable_label(&self.speaker_device == name, name).clicked() {
                                picked = Some(name.clone());
                            }
                        }
                    });
                    if let Some(p) = picked {
                        self.speaker_device = p;
                        self.set("speaker_device", &self.speaker_device);
                        tts::set_output_device(&self.speaker_device);
                    }
                    if ui.small_button("↻").on_hover_text("Look for speakers/headphones again").clicked() {
                        self.speaker_list = tts::output_devices();
                        tts::log_devices();
                    }
                });
                ui.label(RichText::new("Bluetooth headset? Pick the one named \"Headset\" or \"Hands-Free\"; the stereo \"Headphones\" one goes silent while the mic is in use.").size(12.0).color(MUTED));
                ui.horizontal(|ui| {
                    ui.label("Voice");
                    let mut picked: Option<&'static str> = None;
                    ui.add_enabled_ui(self.tts_dl.is_none(), |ui| {
                        egui::ComboBox::from_id_salt("tts_voice").selected_text(tts::voice_info(&self.tts_voice).label).width(220.0).show_ui(ui, |ui| {
                            for v in tts::VOICES {
                                if ui.selectable_label(self.tts_voice == v.id, v.label).clicked() {
                                    picked = Some(v.id);
                                }
                            }
                        });
                    });
                    if let Some(id) = picked {
                        self.tts_voice = id.to_string();
                        self.set("tts_voice", id);
                    }
                    ui.label("Speed");
                    if ui.add(egui::Slider::new(&mut self.tts_speed, 0.8..=1.5).step_by(0.05)).changed() {
                        self.set("tts_speed", &format!("{:.2}", self.tts_speed));
                    }
                });
                if let Some((done, total, _)) = &self.tts_dl {
                    let got = done.load(Ordering::Relaxed);
                    ui.add(egui::ProgressBar::new((got as f32 / *total as f32).min(1.0)).text(format!("Downloading voice… {} of {} MB", got / 1_000_000, total / 1_000_000)));
                } else if tts::installed(&self.tts_voice) {
                    ui.horizontal(|ui| {
                        ui.colored_label(GREEN, "Ready");
                        if ui.button("Test voice").clicked() {
                            self.test_voice();
                        }
                    });
                } else if ui.button(format!("Download voice ({} MB, one time)", tts::download_size(&self.tts_voice))).clicked() {
                    self.start_tts_download(ctx);
                }
                if let Some(e) = &self.tts_dl_error {
                    ui.label(RichText::new(e).size(12.0).color(RED));
                }

                ui.separator();
                ui.label(RichText::new(format!("Database: {}", db::db_path().display())).size(12.0).color(MUTED));
                ui.label(RichText::new("© 2026 V-tech Software LLC. Licensed under the MIT License.").size(12.0).color(MUTED));
            });
        });
        self.show_settings = open;
        if live_changed {
            self.live_at = None;
            self.live = panel::LiveData::default();
        }
    }
}

/// "#2BAF64" -> colour
fn hex_color(s: &str) -> Option<Color32> {
    let h = s.trim().trim_start_matches('#');
    if h.len() != 6 {
        return None;
    }
    let v = u32::from_str_radix(h, 16).ok()?;
    Some(Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8))
}

/// 1234 -> "1,234"
fn fmt_num(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn user_bubble(ui: &mut egui::Ui, text: &str, width: f32) {
    ui.with_layout(Layout::right_to_left(Align::TOP), |ui| {
        egui::Frame::new()
            .fill(ACCENT)
            .corner_radius(CornerRadius { nw: 16, ne: 16, sw: 16, se: 4 })
            .inner_margin(Margin::symmetric(15, 11))
            .show(ui, |ui| {
                ui.set_max_width(width * 0.75);
                ui.with_layout(Layout::top_down(Align::Min), |ui| {
                    ui.add(egui::Label::new(RichText::new(text).color(Color32::WHITE)).selectable(true).wrap());
                });
            });
    });
}

fn assistant_message(
    ui: &mut egui::Ui,
    cache: &mut CommonMarkCache,
    index: usize,
    name: &str,
    text: &str,
    tools: &str,
    streaming: bool,
) {
    ui.horizontal_top(|ui| {
        logo(ui, 28.0);
        ui.vertical(|ui| {
            ui.set_width(ui.available_width().max(200.0));
            ui.label(RichText::new(name).size(12.0).strong().color(MUTED));
            let labels = tool_labels(tools);
            if !labels.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    for l in &labels {
                        chip(ui, l, None);
                    }
                });
            }
            if text.trim().is_empty() {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(RichText::new("Thinking…").color(MUTED));
                });
            } else {
                CommonMarkViewer::new().show(ui, cache, text);
            }
            if !streaming {
                ui.horizontal(|ui| {
                    let copy = egui::Button::new(RichText::new("Copy").size(12.0).color(MUTED)).frame(false);
                    if ui.add(copy).on_hover_text("Copy this answer").clicked() {
                        ui.ctx().copy_text(text.to_string());
                    }
                    let _ = index;
                });
            }
        });
    });
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_background(ctx);
        self.poll_voice(ctx);
        self.poll_sleep();
        self.poll_phone();
        self.poll_gpu(ctx);
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::CTRL | egui::Modifiers::SHIFT, egui::Key::M)) {
            self.toggle_voice(ctx);
        }
        if self.utter.is_some() && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.stop_speaking();
        }
        // A "Research…" starter fills the box instead of sending.
        if let Some(p) = ctx.data_mut(|d| d.remove_temp::<String>(egui::Id::new("prefill"))) {
            self.input = p;
        }
        self.footer(ctx);
        self.sidebar(ctx);
        self.live_panel(ctx);
        self.header(ctx);
        self.input_bar(ctx);
        self.chat_area(ctx);
        self.usage_window(ctx);
        self.memory_window(ctx);
        self.settings_window(ctx);
    }
}

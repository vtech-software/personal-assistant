// Personal Assistant — local chat window for Ollama with SQLite memory.
// © 2026 V-tech Software LLC. All rights reserved.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod db;
mod google;
mod ollama;
mod tools;

use db::{Conversation, Db, Fact, Message};
use eframe::egui;
use ollama::{ChatMsg, Event};
use std::sync::mpsc::{channel, Receiver};

const OLLAMA_URL: &str = "http://localhost:11434";
const DEFAULT_MODEL: &str = "qwen3.5:27b";
const DEFAULT_NAME: &str = "Jarvis";
/// How many recent messages from the current chat are sent to the model.
const HISTORY_LIMIT: usize = 40;

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Personal Assistant")
            .with_inner_size([1100.0, 760.0])
            .with_min_inner_size([640.0, 420.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Personal Assistant",
        options,
        Box::new(|cc| Ok(Box::new(App::new(cc)?))),
    )
}

struct App {
    db: Db,
    conversations: Vec<Conversation>,
    current: Option<i64>,
    messages: Vec<Message>,
    input: String,
    model: String,
    models: Vec<String>,
    assistant_name: String,
    status: String,
    rx: Option<Receiver<Event>>,
    partial: String,
    show_memory: bool,
    show_settings: bool,
    facts: Vec<Fact>,
    new_fact: String,
    use_tools: bool,
    google_rx: Option<Receiver<Result<(), String>>>,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        cc.egui_ctx.set_zoom_factor(1.15);
        let db = Db::open().map_err(|e| format!("Could not open database: {e}"))?;
        let model = db.get_setting("model").unwrap_or_else(|| DEFAULT_MODEL.to_string());
        let assistant_name = db
            .get_setting("assistant_name")
            .unwrap_or_else(|| DEFAULT_NAME.to_string());
        let mut app = Self {
            conversations: db.conversations().unwrap_or_default(),
            facts: db.facts().unwrap_or_default(),
            db,
            current: None,
            messages: Vec::new(),
            input: String::new(),
            model,
            models: Vec::new(),
            assistant_name,
            status: String::new(),
            rx: None,
            partial: String::new(),
            show_memory: false,
            show_settings: false,
            new_fact: String::new(),
            use_tools: true,
            google_rx: None,
        };
        app.use_tools = app.db.get_setting("use_tools").as_deref() != Some("0");
        app.refresh_models();
        if let Some(first) = app.conversations.first().map(|c| c.id) {
            app.open_conversation(first);
        }
        Ok(app)
    }

    fn is_busy(&self) -> bool {
        self.rx.is_some()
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
    }

    fn open_conversation(&mut self, id: i64) {
        self.current = Some(id);
        self.messages = self.db.messages(id).unwrap_or_default();
    }

    fn new_chat(&mut self) {
        self.current = None;
        self.messages.clear();
        self.partial.clear();
    }

    fn system_prompt(&self) -> String {
        let now = chrono::Local::now().format("%A, %B %-d, %Y %-I:%M %p");
        let facts = if self.facts.is_empty() {
            "(nothing saved yet)".to_string()
        } else {
            self.facts
                .iter()
                .map(|f| format!("- {}", f.text))
                .collect::<Vec<_>>()
                .join("\n")
        };
        let google = if google::is_connected() {
            " You can also read the user's Google Calendar (get_calendar_events) and Google Contacts \
             (search_contacts); use them for questions about their schedule or people they know."
        } else {
            ""
        };
        format!(
            "You are {name}, a helpful personal assistant running locally on the user's own PC. \
             Be friendly, clear and concise. The current date and time is {now}.\n\n\
             Long-term memory — things the user asked you to remember:\n{facts}\n\n\
             {tools}{google}\n\n\
             If the user wants you to remember something permanently, tell them to start a message \
             with /remember followed by the fact.",
            name = self.assistant_name,
            google = google,
            tools = if self.use_tools {
                "You have live tools: get_weather, get_stock_quote and get_crypto_price. \
                 Always call the matching tool for questions about current weather or prices; never guess \
                 or use old numbers. If no location is given for weather, use the user's home location from \
                 memory. Mention the time the data is from when it matters."
            } else {
                "You have no internet access, so say so if asked for live information."
            }
        )
    }

    fn send(&mut self, ctx: &egui::Context) {
        let text = self.input.trim().to_string();
        if text.is_empty() || self.is_busy() {
            return;
        }
        self.input.clear();

        // Memory command: /remember <fact>
        let lower = text.to_lowercase();
        if lower.starts_with("/remember") {
            let fact = text["/remember".len()..].trim().trim_start_matches(':').trim();
            if fact.is_empty() {
                self.status = "Type a fact after /remember".into();
            } else if self.db.add_fact(fact).is_ok() {
                self.facts = self.db.facts().unwrap_or_default();
                self.status = format!("Saved to memory: {fact}");
            }
            return;
        }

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
        let _ = self.db.add_message(conv_id, "user", &text);
        self.messages = self.db.messages(conv_id).unwrap_or_default();

        let mut payload = vec![ChatMsg {
            role: "system".into(),
            content: self.system_prompt(),
        }];
        let start = self.messages.len().saturating_sub(HISTORY_LIMIT);
        payload.extend(self.messages[start..].iter().map(|m| ChatMsg {
            role: m.role.clone(),
            content: m.content.clone(),
        }));

        let (tx, rx) = channel();
        self.rx = Some(rx);
        self.partial.clear();
        self.status = "Thinking…".into();
        ollama::stream_chat(OLLAMA_URL.into(), self.model.clone(), payload, self.use_tools, tx, ctx.clone());
    }

    fn poll_stream(&mut self) {
        let events: Vec<Event> = match &self.rx {
            Some(rx) => rx.try_iter().collect(),
            None => return,
        };
        for ev in events {
            match ev {
                Event::Chunk(t) => self.partial.push_str(&t),
                Event::Clear => self.partial.clear(),
                Event::Status(s) => self.status = s,
                Event::Done => {
                    if let Some(id) = self.current {
                        let reply = self.partial.trim().to_string();
                        if !reply.is_empty() {
                            let _ = self.db.add_message(id, "assistant", &reply);
                        }
                        self.messages = self.db.messages(id).unwrap_or_default();
                    }
                    self.partial.clear();
                    self.rx = None;
                    self.status = "Ready".into();
                }
                Event::Error(e) => {
                    self.partial.clear();
                    self.rx = None;
                    self.status = if e.contains("does not support tools") {
                        "This model can't use tools. Pick another model or turn off live tools in Settings".into()
                    } else {
                        format!("Error: {e}")
                    };
                }
            }
        }
    }

    fn bubble(ui: &mut egui::Ui, who: &str, text: &str, is_user: bool) {
        let fill = if is_user {
            ui.visuals().faint_bg_color
        } else {
            ui.visuals().extreme_bg_color
        };
        egui::Frame::new()
            .fill(fill)
            .corner_radius(8.0)
            .inner_margin(10.0)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(egui::RichText::new(who).strong());
                ui.add(egui::Label::new(text).selectable(true).wrap());
            });
        ui.add_space(6.0);
    }

    fn memory_window(&mut self, ctx: &egui::Context) {
        let mut open = self.show_memory;
        let mut delete: Option<i64> = None;
        egui::Window::new("Memory")
            .open(&mut open)
            .default_width(420.0)
            .show(ctx, |ui| {
                ui.label("Facts the assistant always knows. Tip: type /remember <fact> in chat.");
                ui.separator();
                egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                    if self.facts.is_empty() {
                        ui.weak("Nothing saved yet.");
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
                    let r = ui.text_edit_singleline(&mut self.new_fact);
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
        egui::Window::new("Settings")
            .open(&mut open)
            .default_width(380.0)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Assistant name:");
                    if ui.text_edit_singleline(&mut self.assistant_name).lost_focus() {
                        self.db.set_setting("assistant_name", self.assistant_name.trim());
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Model (manual):");
                    if ui.text_edit_singleline(&mut self.model).lost_focus() {
                        self.db.set_setting("model", self.model.trim());
                    }
                });
                if ui
                    .checkbox(&mut self.use_tools, "Live tools (weather, stocks, crypto)")
                    .changed()
                {
                    self.db.set_setting("use_tools", if self.use_tools { "1" } else { "0" });
                }
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label("Google Calendar & Contacts:");
                    if self.google_rx.is_some() {
                        ui.spinner();
                        ui.label("waiting for sign-in in your browser…");
                    } else if google::is_connected() {
                        ui.colored_label(egui::Color32::from_rgb(60, 170, 90), "connected (read-only)");
                        if ui.button("Disconnect").clicked() {
                            google::disconnect();
                            self.status = "Google disconnected".into();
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
                ui.separator();
                ui.weak(format!("Database: {}", db::db_path().display()));
                ui.add_space(8.0);
                ui.weak("© 2026 V-tech Software LLC. All rights reserved.");
            });
        self.show_settings = open;
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_stream();
        if let Some(rx) = &self.google_rx {
            if let Ok(res) = rx.try_recv() {
                self.status = match res {
                    Ok(()) => "Google connected — try asking about your calendar".into(),
                    Err(e) => format!("Google: {e}"),
                };
                self.google_rx = None;
            }
        }

        // ---- top bar ----
        egui::TopBottomPanel::top("top").show(ctx, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.heading(&self.assistant_name);
                ui.separator();
                ui.label("Model:");
                let before = self.model.clone();
                egui::ComboBox::from_id_salt("model")
                    .selected_text(&self.model)
                    .width(220.0)
                    .show_ui(ui, |ui| {
                        for m in &self.models {
                            ui.selectable_value(&mut self.model, m.clone(), m);
                        }
                    });
                if self.model != before {
                    self.db.set_setting("model", &self.model);
                    self.status = "Ready".into();
                }
                if ui.button("🔄").on_hover_text("Refresh model list").clicked() {
                    self.refresh_models();
                }
                ui.separator();
                if ui.button("🧠 Memory").clicked() {
                    self.show_memory = !self.show_memory;
                }
                if ui.button("⚙ Settings").clicked() {
                    self.show_settings = !self.show_settings;
                }
                ui.separator();
                ui.weak(&self.status);
            });
            ui.add_space(4.0);
        });

        // ---- chat list ----
        let mut open_id: Option<i64> = None;
        let mut delete_id: Option<i64> = None;
        let mut start_new = false;
        egui::SidePanel::left("chats")
            .resizable(true)
            .default_width(220.0)
            .show(ctx, |ui| {
                ui.add_space(6.0);
                if ui
                    .add_sized([ui.available_width(), 30.0], egui::Button::new("➕ New chat"))
                    .clicked()
                {
                    start_new = true;
                }
                ui.separator();
                egui::ScrollArea::vertical().show(ui, |ui| {
                    for c in &self.conversations {
                        let selected = self.current == Some(c.id);
                        let r = ui.selectable_label(selected, &c.title);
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

        // ---- input ----
        egui::TopBottomPanel::bottom("input").show(ctx, |ui| {
            ui.add_space(6.0);
            let enter = ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
            let mut clicked = false;
            ui.horizontal(|ui| {
                let edit = egui::TextEdit::multiline(&mut self.input)
                    .hint_text("Message… (Enter to send, Shift+Enter for a new line)")
                    .desired_rows(3)
                    .desired_width(ui.available_width() - 80.0);
                let r = ui.add(edit);
                if self.current.is_none() && self.messages.is_empty() && !r.has_focus() {
                    r.request_focus();
                }
                let label = if self.is_busy() { "…" } else { "Send" };
                clicked = ui
                    .add_enabled(!self.is_busy(), egui::Button::new(label).min_size([70.0, 60.0].into()))
                    .clicked();
            });
            if enter || clicked {
                self.send(ctx);
            }
            ui.add_space(6.0);
        });

        // ---- messages ----
        egui::CentralPanel::default().show(ctx, |ui| {
            egui::ScrollArea::vertical()
                .stick_to_bottom(true)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if self.messages.is_empty() && self.partial.is_empty() && !self.is_busy() {
                        ui.add_space(40.0);
                        ui.vertical_centered(|ui| {
                            ui.heading(format!("Hi, I'm {}.", self.assistant_name));
                            ui.weak("Ask me anything. Everything stays on this PC.");
                        });
                    }
                    let name = self.assistant_name.clone();
                    for m in &self.messages {
                        let is_user = m.role == "user";
                        Self::bubble(ui, if is_user { "You" } else { &name }, &m.content, is_user);
                    }
                    if self.is_busy() {
                        let shown = if self.partial.is_empty() { "…" } else { &self.partial };
                        Self::bubble(ui, &name, shown, false);
                    }
                });
        });

        self.memory_window(ctx);
        self.settings_window(ctx);
    }
}

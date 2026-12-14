// Voice input: microphone capture (cpal) + local speech-to-text (whisper.cpp via whisper-rs).
// Everything runs on this PC; no audio leaves the machine.
// © 2026 V-tech Software LLC. Licensed under the MIT License.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SizedSample};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

/// Whisper's expected input rate.
const RATE: u32 = 16_000;
/// Most audio buffered between reads (seconds); anything past this is dropped.
const MAX_SECONDS: usize = 120;

pub struct SpeechModel {
    pub id: &'static str,
    pub label: &'static str,
    pub file: &'static str,
    pub mb: u64,
}

pub const MODELS: &[SpeechModel] = &[
    SpeechModel { id: "base.en", label: "Base (English) – fastest", file: "ggml-base.en.bin", mb: 148 },
    SpeechModel { id: "small.en", label: "Small (English) – more accurate", file: "ggml-small.en.bin", mb: 488 },
];
pub const DEFAULT_MODEL: &str = "small.en";

pub fn model_info(id: &str) -> &'static SpeechModel {
    MODELS.iter().find(|m| m.id == id).unwrap_or(&MODELS[1])
}

fn model_dir() -> PathBuf {
    let base = std::env::var("APPDATA").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from("."));
    let dir = base.join("PersonalAssistant").join("whisper");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

pub fn model_path(id: &str) -> PathBuf {
    model_dir().join(model_info(id).file)
}

pub fn model_installed(id: &str) -> bool {
    std::fs::metadata(model_path(id)).map(|m| m.len() > 50_000_000).unwrap_or(false)
}

/// Downloads a Whisper model from Hugging Face (one time). `done` counts bytes for a progress bar.
pub fn download_model(id: &str, done: Arc<AtomicU64>) -> Result<(), String> {
    let info = model_info(id);
    let url = format!("https://huggingface.co/ggerganov/whisper.cpp/resolve/main/{}", info.file);
    let client = reqwest::blocking::Client::builder()
        .timeout(None)
        .build()
        .map_err(|e| e.to_string())?;
    let mut resp = client.get(&url).send().map_err(|e| format!("Download failed: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("Download failed: HTTP {}", resp.status()));
    }
    let final_path = model_path(id);
    let part = final_path.with_extension("part");
    let mut out = std::fs::File::create(&part).map_err(|e| format!("Could not save the model: {e}"))?;
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = resp.read(&mut buf).map_err(|e| format!("Download interrupted: {e}"))?;
        if n == 0 {
            break;
        }
        out.write_all(&buf[..n]).map_err(|e| format!("Could not save the model: {e}"))?;
        done.fetch_add(n as u64, Ordering::Relaxed);
    }
    drop(out);
    std::fs::rename(&part, &final_path).map_err(|e| format!("Could not save the model: {e}"))?;
    Ok(())
}

/// Names of the microphones Windows knows about.
pub fn input_devices() -> Vec<String> {
    let host = cpal::default_host();
    let mut names: Vec<String> = host
        .input_devices()
        .map(|it| it.filter_map(|d| d.description().ok().map(|x| x.name().to_string())).collect())
        .unwrap_or_default();
    names.sort();
    names.dedup();
    names
}

/// An open microphone. Recording stops when it is dropped.
pub struct Recorder {
    _stream: cpal::Stream,
    buf: Arc<Mutex<Vec<f32>>>,
    rate: u32,
}

impl Recorder {
    /// `device` empty = the Windows default microphone.
    pub fn start(device: &str) -> Result<Self, String> {
        let host = cpal::default_host();
        let chosen = if device.is_empty() {
            None
        } else {
            host.input_devices().ok().and_then(|mut it| {
                it.find(|d| d.description().map(|x| x.name() == device).unwrap_or(false))
            })
        };
        let dev = chosen
            .or_else(|| host.default_input_device())
            .ok_or("No microphone found. Plug in your headset and pick it in Settings → Voice.")?;
        let cfg = dev.default_input_config().map_err(|e| format!("Microphone not usable: {e}"))?;
        let channels = cfg.channels() as usize;
        let rate = cfg.sample_rate();
        let buf = Arc::new(Mutex::new(Vec::with_capacity(rate as usize * 20)));
        let fmt = cfg.sample_format();
        let config: cpal::StreamConfig = cfg.into();
        let stream = match fmt {
            cpal::SampleFormat::F32 => build::<f32>(&dev, &config, channels, rate, &buf),
            cpal::SampleFormat::I16 => build::<i16>(&dev, &config, channels, rate, &buf),
            cpal::SampleFormat::I32 => build::<i32>(&dev, &config, channels, rate, &buf),
            cpal::SampleFormat::U16 => build::<u16>(&dev, &config, channels, rate, &buf),
            cpal::SampleFormat::U8 => build::<u8>(&dev, &config, channels, rate, &buf),
            other => Err(format!("Unsupported microphone format: {other}")),
        }?;
        stream.play().map_err(|e| format!("Could not start the microphone: {e}"))?;
        Ok(Self { _stream: stream, buf, rate })
    }

    /// Takes the audio captured so far (at the microphone's own rate).
    pub fn take_samples(&self) -> Vec<f32> {
        std::mem::take(&mut *self.buf.lock().unwrap_or_else(|e| e.into_inner()))
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }
}

fn build<T>(
    dev: &cpal::Device,
    config: &cpal::StreamConfig,
    channels: usize,
    rate: u32,
    buf: &Arc<Mutex<Vec<f32>>>,
) -> Result<cpal::Stream, String>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let buf = buf.clone();
    let max = rate as usize * MAX_SECONDS;
    let channels = channels.max(1);
    dev.build_input_stream(
        config.clone(),
        move |data: &[T], _: &cpal::InputCallbackInfo| {
            if let Ok(mut b) = buf.lock() {
                for frame in data.chunks(channels) {
                    let s: f32 = frame.iter().map(|x| x.to_sample::<f32>()).sum::<f32>() / frame.len() as f32;
                    if b.len() < max {
                        b.push(s);
                    }
                }
            }
        },
        |_err| {},
        None,
    )
    .map_err(|e| format!("Could not open the microphone: {e}"))
}

/// Simple linear resampler (plenty for speech).
fn resample(input: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to || input.is_empty() {
        return input.to_vec();
    }
    let ratio = from as f64 / to as f64;
    let out_len = (input.len() as f64 / ratio) as usize;
    (0..out_len)
        .map(|i| {
            let pos = i as f64 * ratio;
            let idx = pos as usize;
            let frac = (pos - idx as f64) as f32;
            let a = input[idx.min(input.len() - 1)];
            let b = input[(idx + 1).min(input.len() - 1)];
            a + (b - a) * frac
        })
        .collect()
}

/// The loaded model stays in memory between uses, so only the first transcription waits for it.
static LOADED: Mutex<Option<(String, WhisperContext)>> = Mutex::new(None);

/// Turns 16 kHz mono audio into text. Runs on the CPU, leaving the GPU to Ollama.
pub fn transcribe(model_id: &str, audio: &[f32]) -> Result<String, String> {
    // Under a quarter second: nothing was said.
    if audio.len() < (RATE / 4) as usize {
        return Ok(String::new());
    }
    // Too quiet to be speech.
    let peak = audio.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    if peak < 0.01 {
        return Ok(String::new());
    }
    if !model_installed(model_id) {
        return Err("The speech model isn't downloaded yet (Settings → Voice).".into());
    }
    let mut guard = LOADED.lock().unwrap_or_else(|e| e.into_inner());
    if guard.as_ref().map(|(id, _)| id != model_id).unwrap_or(true) {
        *guard = None;
        whisper_rs::install_logging_hooks();
        let path = model_path(model_id);
        let ctx = WhisperContext::new_with_params(&path, WhisperContextParameters::default())
            .map_err(|e| format!("Could not load the speech model: {e}"))?;
        *guard = Some((model_id.to_string(), ctx));
        crate::tts::log(&format!("Speech model {model_id} loaded. CPU features: {}", whisper_rs::print_system_info().trim()));
    }
    let (_, ctx) = guard.as_ref().ok_or("Speech model not loaded")?;
    let mut state = ctx.create_state().map_err(|e| format!("Speech model error: {e}"))?;

    // Whisper wants at least about a second of audio; pad short clips with silence.
    let mut samples = audio.to_vec();
    let min = RATE as usize + RATE as usize / 5;
    if samples.len() < min {
        samples.resize(min, 0.0);
    }

    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(1, 12) as i32;
    let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
    // Whisper normally processes a full 30-second window even for a 2-second command.
    // Sizing the window to the actual clip (50 steps per second, plus headroom) makes it many times faster.
    let secs = samples.len() as f32 / RATE as f32;
    let audio_ctx = ((secs * 50.0).ceil() as i32 + 64).min(1500);
    params.set_audio_ctx(audio_ctx);
    params.set_language(Some("en"));
    params.set_n_threads(threads);
    params.set_no_context(true);
    params.set_no_timestamps(true);
    params.set_suppress_blank(true);
    params.set_suppress_nst(true);
    params.set_print_special(false);
    params.set_print_progress(false);
    params.set_print_realtime(false);
    params.set_print_timestamps(false);
    state.full(params, &samples).map_err(|e| format!("Speech recognition failed: {e}"))?;

    let text: Vec<String> = state.as_iter().map(|seg| seg.to_string()).collect();
    Ok(clean(&text.join(" ")))
}

/// Removes Whisper's non-speech markers such as "[BLANK_AUDIO]" or "(wind blowing)".
fn clean(s: &str) -> String {
    let mut out = String::new();
    let mut depth = 0;
    for c in s.chars() {
        match c {
            '[' | '(' => depth += 1,
            ']' | ')' if depth > 0 => depth -= 1,
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

// ------------------------------------------------------------ "Hey Jarvis" listener

/// What the listener tells the app.
pub enum Heard {
    /// Wake word heard on its own: waiting for the request.
    Awake,
    /// Woke but nothing followed in time.
    Asleep,
    /// A request to send to Jarvis.
    Command(String),
    Error(String),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ListenState {
    Off,
    /// Waiting for "Hey Jarvis".
    Waiting,
    /// Someone is talking; recording it.
    Hearing,
    /// Turning the speech into text.
    Transcribing,
    /// Heard "Hey Jarvis", waiting for the request.
    Awake,
}

impl ListenState {
    fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Waiting,
            2 => Self::Hearing,
            3 => Self::Transcribing,
            4 => Self::Awake,
            _ => Self::Off,
        }
    }
}

/// How long Jarvis waits for the request after a bare "Hey Jarvis".
const AWAKE_FOR: Duration = Duration::from_secs(8);
/// Audio frame for the speech detector.
const FRAME_MS: usize = 30;
/// Silence that ends a sentence.
const END_SILENCE_MS: usize = 700;
/// Audio kept from just before speech starts, so the first word isn't clipped.
const PRE_ROLL_MS: usize = 400;
/// Longest single utterance.
const MAX_UTTERANCE_S: usize = 20;

/// Always-on microphone that waits for the wake word. Stops when dropped.
pub struct Listener {
    stop: Arc<AtomicBool>,
    state: Arc<AtomicU8>,
    pub rx: Receiver<Heard>,
}

impl Listener {
    /// `wake_names`: words that count as the assistant's name ("jarvis", …).
    /// `repaint` is called whenever something changes so the window can update.
    pub fn start(device: String, model: String, wake_names: Vec<String>, repaint: impl Fn() + Send + 'static) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let state = Arc::new(AtomicU8::new(ListenState::Waiting as u8));
        let (tx, rx) = channel();
        let (stop2, state2) = (stop.clone(), state.clone());
        std::thread::spawn(move || {
            listen_loop(&device, &model, &wake_names, &stop2, &state2, &tx, &repaint);
            state2.store(ListenState::Off as u8, Ordering::Relaxed);
            repaint();
        });
        Self { stop, state, rx }
    }

    pub fn state(&self) -> ListenState {
        ListenState::from_u8(self.state.load(Ordering::Relaxed))
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn listen_loop(
    device: &str,
    model: &str,
    wake_names: &[String],
    stop: &AtomicBool,
    state: &AtomicU8,
    tx: &Sender<Heard>,
    repaint: &dyn Fn(),
) {
    // The microphone is opened (and closed) on this thread.
    let rec = match Recorder::start(device) {
        Ok(r) => r,
        Err(e) => {
            let _ = tx.send(Heard::Error(e));
            return;
        }
    };
    let rate = rec.rate() as usize;
    let frame = (rate * FRAME_MS / 1000).max(1);
    let end_frames = END_SILENCE_MS / FRAME_MS;
    let pre_len = rate * PRE_ROLL_MS / 1000;
    let max_len = rate * MAX_UTTERANCE_S;

    let set = |s: ListenState| {
        state.store(s as u8, Ordering::Relaxed);
        repaint();
    };

    let mut pending: Vec<f32> = Vec::new();
    let mut pre: VecDeque<f32> = VecDeque::with_capacity(pre_len + frame);
    let mut utt: Vec<f32> = Vec::new();
    let mut in_speech = false;
    let mut loud_run = 0usize;
    let mut quiet_run = 0usize;
    let mut noise = 0.004f32;
    let mut awake_until: Option<Instant> = None;
    set(ListenState::Waiting);

    while !stop.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(20));
        pending.extend(rec.take_samples());

        if let Some(t) = awake_until {
            if !in_speech && Instant::now() > t {
                awake_until = None;
                let _ = tx.send(Heard::Asleep);
                set(ListenState::Waiting);
            }
        }

        let mut used = 0;
        while pending.len() - used >= frame {
            let f = &pending[used..used + frame];
            used += frame;
            let rms = (f.iter().map(|x| x * x).sum::<f32>() / frame as f32).sqrt();
            let loud = rms > (noise * 3.0).max(0.006);

            if !in_speech {
                pre.extend(f.iter().copied());
                while pre.len() > pre_len {
                    pre.pop_front();
                }
                if loud {
                    loud_run += 1;
                    // Very slowly follow steady background noise (a fan) so it can't hold the detector open.
                    noise = noise * 0.998 + rms * 0.002;
                    if loud_run >= 3 {
                        in_speech = true;
                        quiet_run = 0;
                        utt = pre.drain(..).collect();
                        set(ListenState::Hearing);
                    }
                } else {
                    loud_run = 0;
                    noise = noise * 0.95 + rms * 0.05;
                }
                continue;
            }

            utt.extend_from_slice(f);
            quiet_run = if loud { 0 } else { quiet_run + 1 };
            if quiet_run < end_frames && utt.len() < max_len {
                continue;
            }

            // End of a sentence: turn it into text and decide what it was.
            in_speech = false;
            loud_run = 0;
            set(ListenState::Transcribing);
            let audio = resample(&utt, rate as u32, RATE);
            utt.clear();
            let started = Instant::now();
            let heard = transcribe(model, &audio);
            // Timing only: what was said is never written to the log.
            crate::tts::log(&format!(
                "Heard {:.1}s of speech, understood in {:.1}s ({} threads)",
                audio.len() as f32 / RATE as f32,
                started.elapsed().as_secs_f32(),
                std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(1, 12)
            ));
            match heard {
                Ok(text) if !text.is_empty() => {
                    let awake = awake_until.is_some();
                    match split_wake(&text, wake_names) {
                        Some(rest) if !rest.is_empty() => {
                            awake_until = None;
                            let _ = tx.send(Heard::Command(rest));
                        }
                        Some(_) => {
                            awake_until = Some(Instant::now() + AWAKE_FOR);
                            beep(880.0, 140);
                            let _ = tx.send(Heard::Awake);
                        }
                        None if awake => {
                            awake_until = None;
                            let _ = tx.send(Heard::Command(tidy(&text)));
                        }
                        None => {} // ordinary talk, not for Jarvis
                    }
                }
                Ok(_) => {}
                Err(e) => {
                    let _ = tx.send(Heard::Error(e));
                }
            }
            set(if awake_until.is_some() { ListenState::Awake } else { ListenState::Waiting });
        }
        pending.drain(..used);
    }
}

/// If the sentence starts with the wake word ("Hey Jarvis, …", "Jarvis …"), returns what came after it.
pub fn split_wake(text: &str, names: &[String]) -> Option<String> {
    let words: Vec<&str> = text.split_whitespace().collect();
    for (i, w) in words.iter().take(3).enumerate() {
        let norm: String = w.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase();
        if names.iter().any(|n| *n == norm) {
            return Some(tidy(&words[i + 1..].join(" ")));
        }
    }
    None
}

/// Wake words for an assistant name, including common mis-hearings of "Jarvis".
pub fn wake_names(assistant_name: &str) -> Vec<String> {
    let mut v: Vec<String> = ["jarvis", "jervis", "javis", "jarvas", "jarvus"].iter().map(|s| s.to_string()).collect();
    let own: String = assistant_name.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase();
    if !own.is_empty() && !v.contains(&own) {
        v.push(own);
    }
    v
}

/// "  , what's the weather" -> "What's the weather"
fn tidy(s: &str) -> String {
    let t = s.trim_start_matches(|c: char| c.is_whitespace() || ",.!?;:-".contains(c)).trim();
    let mut c = t.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

/// Short tone on the chosen speakers/headphones ("I'm listening").
pub fn beep(freq: f32, ms: u64) {
    std::thread::spawn(move || {
        let Some(dev) = crate::tts::output_device() else { return };
        let Ok(cfg) = dev.default_output_config() else { return };
        if cfg.sample_format() != cpal::SampleFormat::F32 {
            return;
        }
        let ch = cfg.channels() as usize;
        let rate = cfg.sample_rate() as f32;
        let total = (rate * ms as f32 / 1000.0) as usize;
        let fade = (rate * 0.01) as usize;
        let mut n = 0usize;
        let stream = dev.build_output_stream(
            cfg.into(),
            move |data: &mut [f32], _: &cpal::OutputCallbackInfo| {
                for frame in data.chunks_mut(ch.max(1)) {
                    let v = if n < total {
                        let env = (n.min(total - n) as f32 / fade.max(1) as f32).min(1.0);
                        (n as f32 / rate * freq * std::f32::consts::TAU).sin() * 0.18 * env
                    } else {
                        0.0
                    };
                    n += 1;
                    for s in frame.iter_mut() {
                        *s = v;
                    }
                }
            },
            |_| {},
            None,
        );
        if let Ok(s) = stream {
            if s.play().is_ok() {
                std::thread::sleep(Duration::from_millis(ms + 200));
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleans_markers() {
        assert_eq!(clean(" [BLANK_AUDIO] Hey Jarvis (wind blowing)  what's the weather? "), "Hey Jarvis what's the weather?");
    }

    #[test]
    fn finds_wake_word() {
        let n = wake_names("Jarvis");
        assert_eq!(split_wake("Hey Jarvis, what's the weather?", &n), Some("What's the weather?".into()));
        assert_eq!(split_wake("Hey, Jarvis.", &n), Some(String::new()));
        assert_eq!(split_wake("Jarvis lock the doors", &n), Some("Lock the doors".into()));
        assert_eq!(split_wake("I told Bob about the game", &n), None);
        assert_eq!(split_wake("so what did you think Jarvis", &n), None);
    }

    #[test]
    fn resamples_48k_to_16k() {
        let input = vec![0.5f32; 48_000];
        let out = resample(&input, 48_000, 16_000);
        assert_eq!(out.len(), 16_000);
        assert!((out[100] - 0.5).abs() < 1e-6);
    }
}

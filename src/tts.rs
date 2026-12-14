// Spoken replies: Piper text-to-speech (local, runs on this PC) played through the default output.
// Sentences are spoken as soon as the model writes them, so Jarvis starts talking quickly.
// © 2026 V-tech Software LLC. Licensed under the MIT License.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SizedSample};
use std::collections::VecDeque;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const PIPER_ZIP: &str = "https://github.com/rhasspy/piper/releases/download/2023.11.14-2/piper_windows_amd64.zip";
const VOICE_BASE: &str = "https://huggingface.co/rhasspy/piper-voices/resolve/main";

pub struct Voice {
    pub id: &'static str,
    pub label: &'static str,
    /// Folder under the voice library, e.g. "en/en_GB/alan/medium".
    path: &'static str,
    pub mb: u64,
}

pub const VOICES: &[Voice] = &[
    Voice { id: "en_GB-cori-high", label: "Cori – British female (high quality)", path: "en/en_GB/cori/high", mb: 115 },
    Voice { id: "en_US-ryan-high", label: "Ryan – American male", path: "en/en_US/ryan/high", mb: 116 },
];
pub const DEFAULT_VOICE: &str = "en_GB-cori-high";

/// A saved voice choice that's no longer offered falls back to the default.
pub fn known_voice(id: &str) -> String {
    if VOICES.iter().any(|v| v.id == id) { id.to_string() } else { DEFAULT_VOICE.to_string() }
}

/// Deletes downloaded voices that are no longer in the list above (frees disk space).
pub fn remove_unlisted_voices() {
    let dir = base_dir().join("voices");
    let Ok(entries) = std::fs::read_dir(&dir) else { return };
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        let id = name.trim_end_matches(".json").trim_end_matches(".onnx").trim_end_matches(".part");
        if (name.ends_with(".onnx") || name.ends_with(".onnx.json")) && !VOICES.iter().any(|v| v.id == id) {
            if std::fs::remove_file(e.path()).is_ok() {
                log(&format!("Removed voice file {name}"));
            }
        }
    }
}
/// Size of the Piper program download, for the progress bar.
pub const PIPER_MB: u64 = 22;

pub fn voice_info(id: &str) -> &'static Voice {
    VOICES.iter().find(|v| v.id == id).unwrap_or(&VOICES[0])
}

fn base_dir() -> PathBuf {
    let base = std::env::var("APPDATA").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from("."));
    let dir = base.join("PersonalAssistant").join("piper");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

fn voice_file(id: &str) -> PathBuf {
    base_dir().join("voices").join(format!("{id}.onnx"))
}

/// piper.exe, wherever the zip put it.
fn piper_exe() -> Option<PathBuf> {
    let dir = base_dir();
    for p in [dir.join("piper").join("piper.exe"), dir.join("piper.exe")] {
        if p.exists() {
            return Some(p);
        }
    }
    None
}

pub fn installed(voice: &str) -> bool {
    piper_exe().is_some() && voice_file(voice).exists() && voice_file(voice).with_extension("onnx.json").exists()
}

/// MB still to download for this voice (program + voice), for the button label.
pub fn download_size(voice: &str) -> u64 {
    let mut mb = 0;
    if piper_exe().is_none() {
        mb += PIPER_MB;
    }
    if !voice_file(voice).exists() {
        mb += voice_info(voice).mb;
    }
    mb
}

fn fetch(url: &str, to: &Path, done: &AtomicU64) -> Result<(), String> {
    let client = reqwest::blocking::Client::builder().timeout(None).build().map_err(|e| e.to_string())?;
    let mut resp = client.get(url).send().map_err(|e| format!("Download failed: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("Download failed: HTTP {} for {url}", resp.status()));
    }
    let part = to.with_extension("part");
    let mut out = std::fs::File::create(&part).map_err(|e| format!("Could not save: {e}"))?;
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = resp.read(&mut buf).map_err(|e| format!("Download interrupted: {e}"))?;
        if n == 0 {
            break;
        }
        out.write_all(&buf[..n]).map_err(|e| format!("Could not save: {e}"))?;
        done.fetch_add(n as u64, Ordering::Relaxed);
    }
    drop(out);
    std::fs::rename(&part, to).map_err(|e| format!("Could not save: {e}"))
}

fn hidden(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW: no console flashing up
    }
    cmd
}

/// One-time download of the Piper program and the chosen voice.
pub fn download(voice: &str, done: Arc<AtomicU64>) -> Result<(), String> {
    let dir = base_dir();
    if piper_exe().is_none() {
        let zip = dir.join("piper_windows_amd64.zip");
        fetch(PIPER_ZIP, &zip, &done)?;
        // Windows 10/11 include tar.exe, which can unpack .zip files.
        let ok = hidden(Command::new("tar").arg("-xf").arg(&zip).arg("-C").arg(&dir))
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        let _ = std::fs::remove_file(&zip);
        if !ok || piper_exe().is_none() {
            return Err("Could not unpack Piper. Try the download again.".into());
        }
    }
    let info = voice_info(voice);
    let model = voice_file(voice);
    let _ = std::fs::create_dir_all(model.parent().unwrap_or(&dir));
    let json = model.with_extension("onnx.json");
    if !json.exists() {
        fetch(&format!("{VOICE_BASE}/{}/{}.onnx.json", info.path, info.id), &json, &done)?;
    }
    if !model.exists() {
        fetch(&format!("{VOICE_BASE}/{}/{}.onnx", info.path, info.id), &model, &done)?;
    }
    Ok(())
}

/// Newer voice files list multi-letter sounds (like "aɪ") that this Piper version rejects, and then
/// it says nothing. It never produces those sounds anyway, so drop them from the voice's settings file.
fn fix_voice_config(voice: &str) {
    let path = voice_file(voice).with_extension("onnx.json");
    let Ok(text) = std::fs::read_to_string(&path) else { return };
    let Ok(mut v) = serde_json::from_str::<serde_json::Value>(&text) else { return };
    let Some(map) = v.get_mut("phoneme_id_map").and_then(|m| m.as_object_mut()) else { return };
    let before = map.len();
    map.retain(|k, _| k.chars().count() == 1);
    if map.len() == before {
        return;
    }
    let removed = before - map.len();
    if let Ok(out) = serde_json::to_string_pretty(&v) {
        if std::fs::write(&path, out).is_ok() {
            log(&format!("Fixed {voice} settings for this Piper version ({removed} entries removed)"));
        }
    }
}

fn voice_rate(voice: &str) -> u32 {
    std::fs::read_to_string(voice_file(voice).with_extension("onnx.json"))
        .ok()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        .and_then(|v| v["audio"]["sample_rate"].as_u64())
        .unwrap_or(22_050) as u32
}

// ------------------------------------------------------------ output device + log

/// The speaker/headphones chosen in Settings ("" = Windows default). Also used for the wake beep.
static OUTPUT: Mutex<String> = Mutex::new(String::new());

pub fn set_output_device(name: &str) {
    *OUTPUT.lock().unwrap_or_else(|e| e.into_inner()) = name.to_string();
}

/// Names of the speakers/headphones Windows knows about.
pub fn output_devices() -> Vec<String> {
    let host = cpal::default_host();
    let mut names: Vec<String> = host
        .output_devices()
        .map(|it| it.filter_map(|d| d.description().ok().map(|x| x.name().to_string())).collect())
        .unwrap_or_default();
    names.sort();
    names.dedup();
    names
}

/// The chosen output device, falling back to the Windows default.
pub fn output_device() -> Option<cpal::Device> {
    let host = cpal::default_host();
    let want = OUTPUT.lock().map(|s| s.clone()).unwrap_or_default();
    if !want.is_empty() {
        if let Ok(mut it) = host.output_devices() {
            if let Some(d) = it.find(|d| d.description().map(|x| x.name() == want).unwrap_or(false)) {
                return Some(d);
            }
        }
        log(&format!("Output \"{want}\" not found; using the Windows default"));
    }
    host.default_output_device()
}

fn log_path() -> PathBuf {
    base_dir().join("voice_log.txt")
}

/// Appends a line to %APPDATA%\PersonalAssistant\piper\voice_log.txt (kept small).
pub fn log(line: &str) {
    let path = log_path();
    if std::fs::metadata(&path).map(|m| m.len() > 200_000).unwrap_or(false) {
        let _ = std::fs::remove_file(&path);
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(f, "{} {line}", chrono::Local::now().format("%Y-%m-%d %H:%M:%S"));
    }
}

/// Writes the audio devices Windows reports to the log (for troubleshooting).
pub fn log_devices() {
    let host = cpal::default_host();
    let name = |d: &cpal::Device| d.description().map(|x| x.name().to_string()).unwrap_or_else(|_| "?".into());
    log(&format!("Default output: {:?}", host.default_output_device().as_ref().map(name)));
    log(&format!("Default input: {:?}", host.default_input_device().as_ref().map(name)));
    log(&format!("Outputs: {:?}", output_devices()));
}

// ------------------------------------------------------------ speaking

/// One spoken reply. Feed it sentences with `say`, then `finish`. `stop` cuts it off.
pub struct Utterance {
    child: Child,
    stdin: Option<ChildStdin>,
    stop: Arc<AtomicBool>,
    done: Arc<AtomicBool>,
    filter: SpeechFilter,
}

impl Utterance {
    /// `speed`: 1.0 normal, 1.2 = 20% faster.
    pub fn start(voice: &str, speed: f32) -> Result<Self, String> {
        let exe = piper_exe().ok_or("The voice isn't downloaded yet (Settings → Voice).")?;
        fix_voice_config(voice);
        let model = voice_file(voice);
        let length_scale = (1.0 / speed.clamp(0.5, 2.0)).to_string();
        let mut child = hidden(
            Command::new(&exe)
                .current_dir(exe.parent().unwrap_or(Path::new(".")))
                .arg("--model")
                .arg(&model)
                .arg("--output_raw")
                .arg("--length_scale")
                .arg(length_scale)
                .arg("--sentence_silence")
                .arg("0.15")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(
                    std::fs::OpenOptions::new()
                        .create(true)
                        .append(true)
                        .open(log_path())
                        .map(Stdio::from)
                        .unwrap_or_else(|_| Stdio::null()),
                ),
        )
        .spawn()
        .map_err(|e| {
            log(&format!("Could not start Piper: {e}"));
            format!("Could not start the voice: {e}")
        })?;
        log(&format!("Speaking with {voice}"));
        let stdin = child.stdin.take();
        let mut stdout = child.stdout.take().ok_or("Voice output unavailable")?;

        let queue: Arc<Mutex<VecDeque<f32>>> = Arc::new(Mutex::new(VecDeque::new()));
        let reading = Arc::new(AtomicBool::new(true));
        let stop = Arc::new(AtomicBool::new(false));
        let done = Arc::new(AtomicBool::new(false));

        // Piper writes 16-bit mono samples as it finishes each sentence.
        {
            let (queue, reading) = (queue.clone(), reading.clone());
            std::thread::spawn(move || {
                let mut buf = [0u8; 8192];
                let mut carry: Option<u8> = None;
                while let Ok(n) = stdout.read(&mut buf) {
                    if n == 0 {
                        break;
                    }
                    let mut bytes: Vec<u8> = carry.take().into_iter().collect();
                    bytes.extend_from_slice(&buf[..n]);
                    if bytes.len() % 2 == 1 {
                        carry = bytes.pop();
                    }
                    if let Ok(mut q) = queue.lock() {
                        q.extend(bytes.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0));
                    }
                }
                let left = queue.lock().map(|q| q.len()).unwrap_or(0);
                log(&format!("Piper finished ({left} samples still queued)"));
                reading.store(false, Ordering::Relaxed);
            });
        }

        // Playback runs on its own thread (the audio stream lives there).
        {
            let (queue, reading, stop, done) = (queue, reading, stop.clone(), done.clone());
            let src_rate = voice_rate(voice);
            std::thread::spawn(move || {
                play(&queue, &reading, &stop, src_rate);
                done.store(true, Ordering::Relaxed);
            });
        }

        Ok(Self { child, stdin, stop, done, filter: SpeechFilter::default() })
    }

    /// Speaks this text (markdown is cleaned up first). Returns false if the voice has stopped.
    pub fn say(&mut self, text: &str) -> bool {
        let clean = self.filter.feed(text);
        if clean.trim().is_empty() {
            return true;
        }
        match self.stdin.as_mut() {
            Some(w) => w.write_all(format!("{clean}\n").as_bytes()).and_then(|_| w.flush()).is_ok(),
            None => false,
        }
    }

    /// No more text: Piper finishes the last sentence and exits.
    pub fn finish(&mut self) {
        self.stdin = None;
    }

    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.stdin = None;
        let _ = self.child.kill();
    }

    pub fn is_done(&self) -> bool {
        self.done.load(Ordering::Relaxed)
    }
}

impl Drop for Utterance {
    fn drop(&mut self) {
        if !self.is_done() {
            self.stop();
        }
        let _ = self.child.wait();
    }
}

fn play(queue: &Arc<Mutex<VecDeque<f32>>>, reading: &Arc<AtomicBool>, stop: &Arc<AtomicBool>, src_rate: u32) {
    let Some(dev) = output_device() else {
        log("No speaker/headphones found");
        return;
    };
    let dev_name = dev.description().map(|d| d.name().to_string()).unwrap_or_default();
    let cfg = match dev.default_output_config() {
        Ok(c) => c,
        Err(e) => {
            log(&format!("Output \"{dev_name}\" unusable: {e}"));
            return;
        }
    };
    log(&format!("Playing on \"{dev_name}\" ({:?}, {} Hz, {} ch)", cfg.sample_format(), cfg.sample_rate(), cfg.channels()));
    let channels = cfg.channels() as usize;
    let step = src_rate as f64 / cfg.sample_rate() as f64;
    let fmt = cfg.sample_format();
    let config: cpal::StreamConfig = cfg.into();
    let stream = match fmt {
        cpal::SampleFormat::F32 => build::<f32>(&dev, &config, channels, step, queue, stop),
        cpal::SampleFormat::I16 => build::<i16>(&dev, &config, channels, step, queue, stop),
        cpal::SampleFormat::I32 => build::<i32>(&dev, &config, channels, step, queue, stop),
        cpal::SampleFormat::U16 => build::<u16>(&dev, &config, channels, step, queue, stop),
        other => {
            log(&format!("Unsupported output format {other:?}"));
            None
        }
    };
    let Some(stream) = stream else { return };
    if let Err(e) = stream.play() {
        log(&format!("Could not start playback: {e}"));
        return;
    }
    loop {
        std::thread::sleep(Duration::from_millis(30));
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let empty = queue.lock().map(|q| q.is_empty()).unwrap_or(true);
        if empty && !reading.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(150)); // let the last samples play out
            break;
        }
    }
}

fn build<T>(
    dev: &cpal::Device,
    config: &cpal::StreamConfig,
    channels: usize,
    step: f64,
    queue: &Arc<Mutex<VecDeque<f32>>>,
    stop: &Arc<AtomicBool>,
) -> Option<cpal::Stream>
where
    T: SizedSample + FromSample<f32>,
{
    let (queue, stop) = (queue.clone(), stop.clone());
    let mut pos = 0.0f64; // fractional read position into the queue (for resampling)
    dev.build_output_stream(
        config.clone(),
        move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
            let mut q = match queue.lock() {
                Ok(q) => q,
                Err(_) => return,
            };
            for frame in data.chunks_mut(channels.max(1)) {
                let mut v = 0.0f32;
                if !stop.load(Ordering::Relaxed) && q.len() >= 2 {
                    let i = pos as usize;
                    let frac = (pos - i as f64) as f32;
                    v = q[i] + (q[i + 1] - q[i]) * frac;
                    pos += step;
                    let whole = (pos as usize).min(q.len() - 1);
                    q.drain(..whole);
                    pos -= whole as f64;
                }
                let out = T::from_sample(v * 0.9);
                for s in frame.iter_mut() {
                    *s = out;
                }
            }
        },
        |e| log(&format!("Playback error: {e}")),
        None,
    )
    .map_err(|e| log(&format!("Could not open the output: {e}")))
    .ok()
}

// ------------------------------------------------------------ text clean-up

/// Turns streamed markdown into something worth saying out loud: drops code blocks, tables,
/// links' addresses and formatting symbols. Keeps state between pieces of a streamed reply.
#[derive(Default)]
pub struct SpeechFilter {
    in_code: bool,
}

impl SpeechFilter {
    pub fn feed(&mut self, text: &str) -> String {
        let mut out = Vec::new();
        for line in text.lines() {
            let t = line.trim();
            if t.starts_with("```") {
                self.in_code = !self.in_code;
                continue;
            }
            if self.in_code || t.starts_with('|') || t.chars().all(|c| "-=*_ ".contains(c)) {
                continue;
            }
            out.push(clean_line(t));
        }
        out.join(" ").split_whitespace().collect::<Vec<_>>().join(" ")
    }
}

fn clean_line(line: &str) -> String {
    let mut s = line.trim_start_matches(|c: char| c == '#' || c == '>' || c.is_whitespace()).to_string();
    // list bullets
    for b in ["- ", "* ", "+ "] {
        if let Some(rest) = s.strip_prefix(b) {
            s = rest.to_string();
        }
    }
    // [text](url) -> text
    let mut out = String::new();
    let mut rest = s.as_str();
    while let Some(open) = rest.find('[') {
        match (rest[open..].find("]("), rest[open..].find(')')) {
            (Some(mid), Some(close)) if mid < close => {
                out.push_str(&rest[..open]);
                out.push_str(&rest[open + 1..open + mid]);
                rest = &rest[open + close + 1..];
            }
            _ => {
                out.push_str(&rest[..=open]);
                rest = &rest[open + 1..];
            }
        }
    }
    out.push_str(rest);
    // bare web addresses
    let out: Vec<String> = out
        .split_whitespace()
        .map(|w| if w.starts_with("http://") || w.starts_with("https://") { "(link)".to_string() } else { w.to_string() })
        .collect();
    out.join(" ").replace(['*', '`', '_', '#'], "").replace("°F", " degrees").replace("°C", " degrees Celsius").replace('°', " degrees")
}

/// Splits off the complete sentences at the start of `text` (up to the last sentence end),
/// leaving the unfinished rest for later. Returns the byte length taken.
pub fn complete_sentences(text: &str) -> usize {
    let bytes = text.as_bytes();
    let mut end = 0;
    for (i, c) in text.char_indices() {
        let next = bytes.get(i + c.len_utf8()).copied();
        let boundary = match c {
            '\n' => true,
            '.' | '!' | '?' | ':' => matches!(next, Some(b' ') | Some(b'\n')),
            _ => false,
        };
        if boundary {
            end = i + c.len_utf8();
        }
    }
    end
}

/// "stop", "be quiet", … said to Jarvis while it's talking.
pub fn is_stop_command(text: &str) -> bool {
    let t: String = text.chars().filter(|c| c.is_alphanumeric() || c.is_whitespace()).collect::<String>().to_lowercase();
    matches!(
        t.trim(),
        "stop" | "stop talking" | "stop it" | "be quiet" | "quiet" | "shut up" | "cancel" | "never mind" | "nevermind" | "thats enough" | "enough"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleans_markdown() {
        let mut f = SpeechFilter::default();
        assert_eq!(f.feed("## Weather\n- **High:** 72°F, see [NWS](https://weather.gov)"), "Weather High: 72 degrees, see NWS");
        assert_eq!(f.feed("```rust\nfn x() {}\n```\nDone."), "Done.");
        assert_eq!(f.feed("| a | b |\n|---|---|\nok"), "ok");
    }

    #[test]
    fn finds_sentence_ends() {
        let t = "It's 72 degrees. Tomorrow will be wa";
        assert_eq!(&t[..complete_sentences(t)], "It's 72 degrees.");
        assert_eq!(complete_sentences("Version 1.5 is"), 0);
    }

    #[test]
    fn fixes_multi_letter_phonemes() {
        let dir = std::env::temp_dir().join("jarvis_tts_test");
        let _ = std::fs::create_dir_all(dir.join("PersonalAssistant/piper/voices"));
        std::env::set_var("APPDATA", &dir);
        let json = voice_file("en_US-amy-medium").with_extension("onnx.json");
        std::fs::write(&json, r#"{"audio":{"sample_rate":22050},"phoneme_id_map":{"a":[14],"aɪ":[161],"ɪ":[74]}}"#).unwrap();
        fix_voice_config("en_US-amy-medium");
        let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&json).unwrap()).unwrap();
        let map = v["phoneme_id_map"].as_object().unwrap();
        assert!(map.contains_key("a") && map.contains_key("ɪ") && !map.contains_key("aɪ"));
        assert_eq!(voice_rate("en_US-amy-medium"), 22050);
    }

    #[test]
    fn stop_words() {
        assert!(is_stop_command("Stop."));
        assert!(is_stop_command("Be quiet!"));
        assert!(!is_stop_command("Stop the garage door"));
    }
}

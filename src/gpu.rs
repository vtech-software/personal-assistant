// Video card memory meter: total/used from nvidia-smi, and what each Ollama model holds.
// © 2026 V-tech Software LLC. Licensed under the MIT License.

use serde_json::Value;
use std::process::Command;
use std::time::Duration;

#[derive(Clone, Default)]
pub struct GpuInfo {
    pub name: String,
    pub used_mb: u64,
    pub total_mb: u64,
    /// GPU busy %, 0–100.
    pub busy: u64,
    /// Ollama models loaded right now: (name, MB on the video card, total MB).
    pub models: Vec<(String, u64, u64)>,
    /// Why nothing could be read, if so.
    pub error: Option<String>,
}

impl GpuInfo {
    pub fn fraction(&self) -> f32 {
        if self.total_mb == 0 {
            0.0
        } else {
            (self.used_mb as f32 / self.total_mb as f32).clamp(0.0, 1.0)
        }
    }
}

/// Reads the current numbers (takes a fraction of a second; call off the UI thread).
pub fn read(ollama_base: &str) -> GpuInfo {
    let mut info = GpuInfo::default();
    let mut cmd = Command::new("nvidia-smi");
    cmd.args(["--query-gpu=name,memory.used,memory.total,utilization.gpu", "--format=csv,noheader,nounits"]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // no console window
    }
    match cmd.output() {
        Ok(out) if out.status.success() => {
            let text = String::from_utf8_lossy(&out.stdout);
            // First card only.
            if let Some(line) = text.lines().next() {
                parse_smi_line(line, &mut info);
            }
        }
        _ => info.error = Some("Couldn't read the video card (nvidia-smi not found)".into()),
    }
    info.models = ollama_models(ollama_base);
    info
}

fn parse_smi_line(line: &str, info: &mut GpuInfo) {
    let parts: Vec<&str> = line.split(',').map(|p| p.trim()).collect();
    if parts.len() >= 4 {
        info.name = parts[0].to_string();
        info.used_mb = parts[1].parse().unwrap_or(0);
        info.total_mb = parts[2].parse().unwrap_or(0);
        info.busy = parts[3].parse().unwrap_or(0);
    }
}

/// Models Ollama has loaded, from its /api/ps endpoint.
fn ollama_models(base: &str) -> Vec<(String, u64, u64)> {
    let Ok(client) = reqwest::blocking::Client::builder().timeout(Duration::from_secs(2)).build() else {
        return Vec::new();
    };
    let Ok(v) = client.get(format!("{base}/api/ps")).send().and_then(|r| r.json::<Value>()) else {
        return Vec::new();
    };
    v["models"]
        .as_array()
        .map(|list| {
            list.iter()
                .map(|m| {
                    (
                        m["name"].as_str().unwrap_or("?").to_string(),
                        m["size_vram"].as_u64().unwrap_or(0) / 1_048_576,
                        m["size"].as_u64().unwrap_or(0) / 1_048_576,
                    )
                })
                .collect()
        })
        .unwrap_or_default()
}

/// 19876 MB -> "19.4 GB"
pub fn gb(mb: u64) -> String {
    format!("{:.1} GB", mb as f64 / 1024.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_nvidia_smi() {
        let mut i = GpuInfo::default();
        parse_smi_line("NVIDIA GeForce RTX 4090, 19876, 24564, 37", &mut i);
        assert_eq!(i.name, "NVIDIA GeForce RTX 4090");
        assert_eq!((i.used_mb, i.total_mb, i.busy), (19876, 24564, 37));
        assert_eq!(gb(i.used_mb), "19.4 GB");
        assert!((i.fraction() - 0.809).abs() < 0.01);
    }
}

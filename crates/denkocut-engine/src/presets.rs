// SPDX-License-Identifier: AGPL-3.0-only

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use serde::Serialize;

use crate::error::{invalid, tool_missing, Result};
use crate::project::Project;
use crate::tools::Tools;
use crate::util::{command, run};

/// Sound-only presets have no size or codec.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Preset {
    pub id: String,
    pub label: String,
    /// A short line such as "16:9 · 1080p · H.264".
    pub spec: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
    /// "16x9", "9x16", "1x1", "4x5", "audio", or "custom" for the Custom preset,
    /// whose size is any width × height.
    pub aspect: String,
    /// "mp4", "mov", "mp3" or "wav".
    pub format: String,
    /// "h264", "h265" or "prores"; None for sound only.
    pub codec: Option<String>,
    /// Frames per second; None keeps the footage's rate.
    pub fps: Option<u32>,
    /// "high", "balanced" or "small".
    pub quality: String,
    /// "burn", "srt", "both" or "none".
    pub captions: String,
    /// Sound bitrate in kbit/s for AAC or MP3; None for uncompressed sound
    /// (WAV, and ProRes in MOV).
    pub audio_bitrate: Option<u32>,
    /// Sound samples per second: 48000 (the default) or 44100.
    pub sample_rate: u32,
    /// Sound channels: 2 (stereo, the default) or 1 (mono).
    pub channels: u32,
    /// Ticked when the export dialog opens.
    pub default: bool,
}

pub const IDS: [&str; 9] = [
    "youtube",
    "vertical",
    "square",
    "instagram-feed",
    "youtube-4k",
    "master",
    "audio-mp3",
    "audio-wav",
    "custom",
];

/// Older ids that still work, and the preset each now means: Shorts, Reels
/// and TikTok made the same file, so one Vertical preset replaced them.
const ALIASES: [(&str, &str); 3] = [
    ("shorts", "vertical"),
    ("reels", "vertical"),
    ("tiktok", "vertical"),
];

pub fn canonical(id: &str) -> &str {
    ALIASES
        .iter()
        .find(|(old, _)| *old == id)
        .map_or(id, |&(_, new)| new)
}

#[allow(clippy::too_many_arguments)]
fn video(
    id: &str,
    label: &str,
    (width, height): (u32, u32),
    aspect: &str,
    format: &str,
    codec: &str,
    quality: &str,
    captions: &str,
    default: bool,
) -> Preset {
    let mut p = Preset {
        id: id.into(),
        label: label.into(),
        spec: String::new(),
        width: Some(width),
        height: Some(height),
        aspect: aspect.into(),
        format: format.into(),
        codec: Some(codec.into()),
        fps: None,
        quality: quality.into(),
        captions: captions.into(),
        audio_bitrate: None,
        sample_rate: 48000,
        channels: 2,
        default,
    };
    p.finish(None);
    p
}

fn audio(id: &str, label: &str, format: &str) -> Preset {
    let mut p = Preset {
        id: id.into(),
        label: label.into(),
        spec: String::new(),
        width: None,
        height: None,
        aspect: "audio".into(),
        format: format.into(),
        codec: None,
        fps: None,
        quality: "high".into(),
        captions: "none".into(),
        audio_bitrate: None,
        sample_rate: 48000,
        channels: 2,
        default: false,
    };
    p.finish(None);
    p
}

/// The master's frame: 16:9 at the main video's size (its short side),
/// at most 2160 lines, or 1080 when there's no video.
fn master_size(project: &Project) -> (u32, u32) {
    let edit = project.edit().ok();
    let first = edit.iter().flat_map(|e| e.clips.iter()).find(|c| c.enabled);
    let short = first
        .and_then(|c| project.media(&c.media_id).ok())
        .and_then(|m| m.info.width.zip(m.info.height))
        .map(|(w, h)| w.min(h))
        .unwrap_or(1080);
    let h = even(short.clamp(360, 2160));
    (even(h * 16 / 9), h)
}

fn even(x: u32) -> u32 {
    (x / 2) * 2
}

/// A sample rate in kHz as people write it: "48", "44.1".
fn khz(rate: u32) -> String {
    let k = f64::from(rate) / 1000.0;
    if k.fract() == 0.0 {
        format!("{k:.0}")
    } else {
        format!("{k}")
    }
}

pub fn list(project: &Project) -> Vec<Preset> {
    vec![
        video(
            "youtube",
            "YouTube",
            (1920, 1080),
            "16x9",
            "mp4",
            "h264",
            "high",
            "both",
            true,
        ),
        // YouTube Shorts, Instagram Reels and TikTok take the same file.
        video(
            "vertical",
            "Vertical",
            (1080, 1920),
            "9x16",
            "mp4",
            "h264",
            "balanced",
            "burn",
            true,
        ),
        // LinkedIn's and X's feeds: square fills the most of a phone's
        // screen there that a landscape player would leave empty.
        video(
            "square",
            "Square",
            (1080, 1080),
            "1x1",
            "mp4",
            "h264",
            "balanced",
            "burn",
            false,
        ),
        video(
            "instagram-feed",
            "Instagram feed",
            (1080, 1350),
            "4x5",
            "mp4",
            "h264",
            "balanced",
            "burn",
            false,
        ),
        video(
            "youtube-4k",
            "YouTube 4K",
            (3840, 2160),
            "16x9",
            "mp4",
            "h265",
            "high",
            "both",
            false,
        ),
        video(
            "master",
            "Master",
            master_size(project),
            "16x9",
            "mov",
            "prores",
            "high",
            "none",
            false,
        ),
        audio("audio-mp3", "Audio (MP3)", "mp3"),
        audio("audio-wav", "Audio (WAV)", "wav"),
        // A starting point for any other requirement: any width × height
        // (cropped to fill, as for 4:5), and every setting can change.
        video(
            "custom",
            "Custom",
            (1920, 1080),
            "custom",
            "mp4",
            "h264",
            "high",
            "both",
            false,
        ),
    ]
}

/// An older id finds what it became: `shorts` finds `vertical`.
pub fn find(project: &Project, id: &str) -> Result<Preset> {
    let wanted = canonical(id);
    list(project)
        .into_iter()
        .find(|p| p.id == wanted)
        .ok_or_else(|| {
            invalid(format!(
                "unknown preset '{id}'. Presets: {}",
                IDS.join(", ")
            ))
        })
}

impl Preset {
    pub fn is_audio(&self) -> bool {
        self.aspect == "audio"
    }

    /// Uncompressed sound: WAV, and ProRes masters (PCM in MOV).
    fn pcm_sound(&self) -> bool {
        self.format == "wav" || self.codec.as_deref() == Some("prores")
    }

    pub fn extension(&self) -> &str {
        &self.format
    }

    fn finish(&mut self, audio_bitrate: Option<u32>) {
        let by_quality = |high, balanced, small| match self.quality.as_str() {
            "high" => high,
            "small" => small,
            _ => balanced,
        };
        self.audio_bitrate = if self.pcm_sound() {
            None
        } else if self.format == "mp3" {
            Some(audio_bitrate.unwrap_or(by_quality(320, 192, 128)))
        } else {
            Some(audio_bitrate.unwrap_or(by_quality(256, 192, 128)))
        };
        self.spec = self.spec_line();
    }

    fn spec_line(&self) -> String {
        if self.is_audio() {
            let sound = match self.audio_bitrate {
                Some(kbps) => format!("{kbps} kbps"),
                None => format!("{} kHz 16-bit", khz(self.sample_rate)),
            };
            let mut line = format!("Audio · {} · {sound}", self.format.to_uppercase());
            if self.audio_bitrate.is_some() && self.sample_rate != 48000 {
                line.push_str(&format!(" · {} kHz", khz(self.sample_rate)));
            }
            if self.channels == 1 {
                line.push_str(" · mono");
            }
            return line;
        }
        let (w, h) = (self.width.unwrap_or(0), self.height.unwrap_or(0));
        let size = match (self.aspect.as_str(), h) {
            ("16x9", 2160) => "4K".to_string(),
            ("16x9", h) if w * 9 == h * 16 => format!("{h}p"),
            _ => format!("{w}×{h}"),
        };
        let codec = match self.codec.as_deref() {
            Some("h265") => "H.265",
            Some("prores") => "ProRes 422 HQ",
            _ => "H.264",
        };
        let mut line = if self.aspect == "custom" {
            format!("{size} · {codec}")
        } else {
            format!("{} · {size} · {codec}", self.aspect.replace('x', ":"))
        };
        if let Some(fps) = self.fps {
            line.push_str(&format!(" · {fps} fps"));
        }
        if self.sample_rate != 48000 {
            line.push_str(&format!(" · {} kHz", khz(self.sample_rate)));
        }
        if self.channels == 1 {
            line.push_str(" · mono");
        }
        line
    }

    fn set(&mut self, key: &str, value: &str, bitrate: &mut Option<u32>) -> Result<()> {
        let id = self.id.clone();
        let bad = |what: &str| invalid(format!("--set {id}.{key}={value}: {what}"));
        match key {
            "format" => match value {
                "mp4" | "mov" if self.is_audio() => {
                    return Err(bad("this preset makes sound only (mp3 or wav)"))
                }
                "mp4" | "mov" => self.format = value.into(),
                "mp3" | "wav" => {
                    self.format = value.into();
                    self.aspect = "audio".into();
                    (self.width, self.height, self.codec) = (None, None, None);
                    if matches!(self.captions.as_str(), "burn" | "both") {
                        self.captions = "none".into();
                    }
                }
                _ => return Err(bad("the format is mp4, mov, mp3 or wav")),
            },
            "codec" => match value {
                _ if self.is_audio() => return Err(bad("sound-only presets have no video codec")),
                "h264" | "h265" | "prores" => self.codec = Some(value.into()),
                _ => return Err(bad("the codec is h264, h265 or prores")),
            },
            "width" | "height" => {
                if self.is_audio() {
                    return Err(bad("sound-only presets have no picture"));
                }
                let n: u32 = value
                    .parse()
                    .ok()
                    .filter(|n| (16..=7680).contains(n))
                    .ok_or_else(|| bad("give a number of pixels from 16 to 7680"))?;
                if key == "width" {
                    self.width = Some(even(n));
                } else {
                    self.height = Some(even(n));
                }
            }
            "fps" => {
                self.fps = match value {
                    "source" => None,
                    _ => Some(
                        value
                            .parse()
                            .ok()
                            .filter(|n| [24, 25, 30, 50, 60].contains(n))
                            .ok_or_else(|| bad("the frame rate is 24, 25, 30, 50, 60 or source"))?,
                    ),
                }
            }
            "quality" => match value {
                "high" | "balanced" | "small" => self.quality = value.into(),
                _ => return Err(bad("the quality is high, balanced or small")),
            },
            "captions" => match value {
                "burn" | "both" if self.is_audio() => {
                    return Err(bad("captions can't be burned into sound: use srt or none"))
                }
                "burn" | "srt" | "both" | "none" => self.captions = value.into(),
                _ => return Err(bad("captions are burn, srt, both or none")),
            },
            "sample_rate" => {
                self.sample_rate = match value {
                    "48000" | "48k" => 48000,
                    "44100" | "44.1k" => 44100,
                    _ => return Err(bad("the sample rate is 48000 or 44100")),
                }
            }
            "channels" => {
                self.channels = match value {
                    "2" | "stereo" => 2,
                    "1" | "mono" => 1,
                    _ => return Err(bad("channels are 2 (stereo) or 1 (mono)")),
                }
            }
            "audio_bitrate" => {
                let n: u32 = value
                    .trim_end_matches(['k', 'K'])
                    .parse()
                    .ok()
                    .filter(|n| (32..=512).contains(n))
                    .ok_or_else(|| bad("give kbit/s from 32 to 512, e.g. 192k"))?;
                *bitrate = Some(n);
            }
            _ => {
                return Err(bad(
                    "the settings are format, codec, width, height, fps, quality, captions, audio_bitrate, sample_rate and channels",
                ))
            }
        }
        Ok(())
    }
}

pub fn apply_overrides(presets: &mut [Preset], sets: &[String]) -> Result<()> {
    let mut bitrates: HashMap<String, u32> = HashMap::new();
    for set in sets {
        let parsed = set
            .split_once('=')
            .and_then(|(k, v)| k.split_once('.').map(|(p, k)| (p, k, v)));
        let Some((id, key, value)) = parsed else {
            return Err(invalid(format!(
                "--set {set}: write it as <preset>.<setting>=<value>, e.g. vertical.quality=high"
            )));
        };
        let id = canonical(id);
        let preset = presets.iter_mut().find(|p| p.id == id).ok_or_else(|| {
            invalid(format!(
                "--set {set}: '{id}' isn't one of the presets being exported (add --preset {id})"
            ))
        })?;
        let mut bitrate = bitrates.get(id).copied();
        preset.set(key.trim(), value.trim(), &mut bitrate)?;
        if let Some(b) = bitrate {
            bitrates.insert(id.to_string(), b);
        }
    }
    for p in presets.iter_mut() {
        let bitrate = bitrates.get(&p.id).copied();
        if bitrate.is_some() && p.pcm_sound() {
            return Err(invalid(format!(
                "--set {}.audio_bitrate: {} sound is uncompressed, so it has no bitrate",
                p.id,
                if p.format == "wav" { "WAV" } else { "ProRes" }
            )));
        }
        if p.codec.as_deref() == Some("prores") && p.format != "mov" {
            return Err(invalid(format!(
                "{}: ProRes goes in a MOV file (add --set {}.format=mov)",
                p.id, p.id
            )));
        }
        p.finish(bitrate);
    }
    Ok(())
}

/// Which encoders this FFmpeg has. Having one listed doesn't promise the
/// hardware behind it: `hardware_encoder` tries it first.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Encoders {
    pub h264_nvenc: bool,
    pub hevc_nvenc: bool,
    pub h264_qsv: bool,
    pub hevc_qsv: bool,
    pub h264_amf: bool,
    pub hevc_amf: bool,
    pub h264_videotoolbox: bool,
    pub hevc_videotoolbox: bool,
    pub libx264: bool,
    pub libx265: bool,
    pub prores_ks: bool,
    pub libmp3lame: bool,
}

impl Encoders {
    fn parse(text: &str) -> Self {
        let names: Vec<&str> = text
            .lines()
            .filter_map(|l| l.split_whitespace().nth(1))
            .collect();
        let has = |n: &str| names.contains(&n);
        Self {
            h264_nvenc: has("h264_nvenc"),
            hevc_nvenc: has("hevc_nvenc"),
            h264_qsv: has("h264_qsv"),
            hevc_qsv: has("hevc_qsv"),
            h264_amf: has("h264_amf"),
            hevc_amf: has("hevc_amf"),
            h264_videotoolbox: has("h264_videotoolbox"),
            hevc_videotoolbox: has("hevc_videotoolbox"),
            libx264: has("libx264"),
            libx265: has("libx265"),
            prores_ks: has("prores_ks"),
            libmp3lame: has("libmp3lame"),
        }
    }

    fn has(&self, name: &str) -> bool {
        match name {
            "h264_nvenc" => self.h264_nvenc,
            "hevc_nvenc" => self.hevc_nvenc,
            "h264_qsv" => self.h264_qsv,
            "hevc_qsv" => self.hevc_qsv,
            "h264_amf" => self.h264_amf,
            "hevc_amf" => self.hevc_amf,
            "h264_videotoolbox" => self.h264_videotoolbox,
            "hevc_videotoolbox" => self.hevc_videotoolbox,
            "libx264" => self.libx264,
            "libx265" => self.libx265,
            "prores_ks" => self.prores_ks,
            "libmp3lame" => self.libmp3lame,
            _ => false,
        }
    }
}

pub fn encoders(tools: &Tools) -> Result<Encoders> {
    static CACHE: OnceLock<Encoders> = OnceLock::new();
    if let Some(e) = CACHE.get() {
        return Ok(e.clone());
    }
    let out = run(
        command(tools.ffmpeg()?).args(["-hide_banner", "-encoders"]),
        "ffmpeg (list encoders)",
    )?;
    let found = Encoders::parse(&String::from_utf8_lossy(&out.stdout));
    Ok(CACHE.get_or_init(|| found).clone())
}

/// The first hardware encoder for "h264" or "h265" that this computer can
/// run, tried once each per process with a few frames of black.
pub fn hardware_encoder(tools: &Tools, codec: &str) -> Result<Option<&'static str>> {
    static WORKS: OnceLock<Mutex<HashMap<&'static str, bool>>> = OnceLock::new();
    let candidates: &[&'static str] = match codec {
        "h264" => &["h264_nvenc", "h264_qsv", "h264_amf", "h264_videotoolbox"],
        "h265" => &["hevc_nvenc", "hevc_qsv", "hevc_amf", "hevc_videotoolbox"],
        _ => &[],
    };
    let listed = encoders(tools)?;
    let ffmpeg = tools.ffmpeg()?;
    let works = WORKS.get_or_init(|| Mutex::new(HashMap::new()));
    for &name in candidates.iter().filter(|n| listed.has(n)) {
        let known = works.lock().ok().and_then(|m| m.get(name).copied());
        let ok = match known {
            Some(ok) => ok,
            None => {
                let ok = run(
                    command(ffmpeg).args([
                        "-hide_banner",
                        "-loglevel",
                        "error",
                        "-nostdin",
                        "-f",
                        "lavfi",
                        "-i",
                        "color=c=black:s=256x256:r=30",
                        "-frames:v",
                        "5",
                        "-c:v",
                        name,
                        "-pix_fmt",
                        "nv12",
                        "-f",
                        "null",
                        "-",
                    ]),
                    "ffmpeg (hardware encoder test)",
                )
                .is_ok();
                if let Ok(mut m) = works.lock() {
                    m.insert(name, ok);
                }
                ok
            }
        };
        if ok {
            return Ok(Some(name));
        }
    }
    Ok(None)
}

pub fn missing_encoders(presets: &[Preset], encoders: &Encoders) -> Vec<String> {
    presets
        .iter()
        .filter_map(|p| {
            let needs = software_encoder(p)?;
            (!encoders.has(needs)).then(|| {
                format!(
                    "{} needs FFmpeg's {needs} encoder, which this FFmpeg doesn't have.",
                    p.id
                )
            })
        })
        .collect()
}

/// The software encoder a preset uses (None for WAV, which needs none).
fn software_encoder(p: &Preset) -> Option<&'static str> {
    match (p.codec.as_deref(), p.format.as_str()) {
        (Some("h265"), _) => Some("libx265"),
        (Some("prores"), _) => Some("prores_ks"),
        (Some(_), _) => Some("libx264"),
        (None, "mp3") => Some("libmp3lame"),
        (None, _) => None,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Encoding {
    /// The video encoder ("libx264", "h264_nvenc", ...), or the sound one
    /// for sound only.
    pub encoder: String,
    /// FFmpeg options between the stream maps and the output file.
    pub args: Vec<String>,
    /// Expected size per second, in bytes.
    pub bytes_per_second: f64,
}

/// The video bitrate a preset aims for, in kbit/s, at `fps`.
fn video_kbps(p: &Preset, fps: u32) -> f64 {
    let pixels = (p.width.unwrap_or(0) as f64 * p.height.unwrap_or(0) as f64) / (1920.0 * 1080.0);
    let base = match (p.codec.as_deref(), p.quality.as_str()) {
        (Some("prores"), _) => 220_000.0,
        (_, "high") => 12_000.0,
        (_, "small") => 5_000.0,
        _ => 8_000.0,
    };
    let codec = if p.codec.as_deref() == Some("h265") {
        0.6
    } else {
        1.0
    };
    base * codec * pixels * fps as f64 / 30.0
}

fn strings(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|s| s.to_string()).collect()
}

/// `hardware` is a hardware encoder to use for the video (from
/// `hardware_encoder`).
pub fn encoding(p: &Preset, fps: u32, hardware: Option<&str>) -> Result<Encoding> {
    // Uncompressed sound is 16 bits a sample.
    let pcm_kbps = f64::from(p.sample_rate) * f64::from(p.channels) * 16.0 / 1000.0;
    let sound_kbps = p.audio_bitrate.map_or(pcm_kbps, f64::from);
    let sound = match (p.format.as_str(), p.audio_bitrate) {
        ("mp3", Some(k)) => vec![
            "-c:a".into(),
            "libmp3lame".into(),
            "-b:a".into(),
            format!("{k}k"),
        ],
        (_, Some(k)) => vec!["-c:a".into(), "aac".into(), "-b:a".into(), format!("{k}k")],
        (_, None) => strings(&["-c:a", "pcm_s16le"]),
    };
    if p.is_audio() {
        let encoder = if p.format == "mp3" {
            "libmp3lame"
        } else {
            "pcm_s16le"
        };
        return Ok(Encoding {
            encoder: encoder.into(),
            args: sound,
            bytes_per_second: sound_kbps * 1000.0 / 8.0,
        });
    }
    let kbps = video_kbps(p, fps);
    let (encoder, mut args) = match (p.codec.as_deref(), hardware) {
        (Some("prores"), _) => (
            "prores_ks".to_string(),
            strings(&[
                "-c:v",
                "prores_ks",
                "-profile:v",
                "3",
                "-vendor",
                "apl0",
                "-pix_fmt",
                "yuv422p10le",
            ]),
        ),
        (Some(codec), Some(hw)) => {
            let k = kbps.round() as u64;
            let mut a = vec![
                "-c:v".to_string(),
                hw.to_string(),
                "-b:v".into(),
                format!("{k}k"),
                "-maxrate".into(),
                format!("{}k", k * 3 / 2),
                "-bufsize".into(),
                format!("{}k", k * 2),
                "-pix_fmt".into(),
                "nv12".into(),
            ];
            if codec == "h265" {
                a.extend(strings(&["-tag:v", "hvc1"]));
            }
            (hw.to_string(), a)
        }
        (Some("h265"), None) => {
            let crf = match p.quality.as_str() {
                "high" => "20",
                "small" => "27",
                _ => "23",
            };
            (
                "libx265".to_string(),
                strings(&[
                    "-c:v", "libx265", "-preset", "medium", "-crf", crf, "-pix_fmt", "yuv420p",
                    "-tag:v", "hvc1",
                ]),
            )
        }
        (Some(_), None) => {
            let (preset, crf) = match p.quality.as_str() {
                "high" => ("slow", "18"),
                "small" => ("medium", "24"),
                _ => ("medium", "20"),
            };
            (
                "libx264".to_string(),
                strings(&[
                    "-c:v", "libx264", "-preset", preset, "-crf", crf, "-pix_fmt", "yuv420p",
                ]),
            )
        }
        (None, _) => return Err(invalid(format!("{}: a video preset needs a codec", p.id))),
    };
    args.extend(strings(&crate::render::REC709_TAGS));
    args.extend(sound);
    // End with the picture: audio filters and AAC padding can otherwise
    // leave a tail of sound a few frames longer than the video.
    args.push("-shortest".into());
    args.extend(strings(&["-movflags", "+faststart"]));
    Ok(Encoding {
        encoder,
        args,
        bytes_per_second: (kbps + sound_kbps) * 1000.0 / 8.0,
    })
}

pub fn require_encoder(p: &Preset, encoders: &Encoders) -> Result<()> {
    match software_encoder(p) {
        Some(name) if !encoders.has(name) => Err(tool_missing(format!(
            "{} needs FFmpeg's {name} encoder, which this FFmpeg doesn't have. Install a full FFmpeg build.",
            p.id
        ))),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn presets() -> Vec<Preset> {
        let p = Project {
            root: "in-memory".into(),
            dir: "in-memory/.denkocut".into(),
            file: crate::project::ProjectFile {
                format_version: 1,
                name: "t".into(),
                engine_version: String::new(),
                created: String::new(),
                media: Vec::new(),
                targets: crate::model::default_targets(),
                current_version: None,
                default_crossfade_frames: None,
                agents_see_stills: false,
            },
        };
        list(&p)
    }

    fn one(id: &str) -> Preset {
        presets().into_iter().find(|p| p.id == id).unwrap()
    }

    #[test]
    fn every_preset_is_listed_with_its_spec() {
        let all = presets();
        let ids: Vec<&str> = all.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, IDS);
        let defaults: Vec<&str> = all
            .iter()
            .filter(|p| p.default)
            .map(|p| p.id.as_str())
            .collect();
        assert_eq!(defaults, vec!["youtube", "vertical"]);
        assert_eq!(one("youtube").spec, "16:9 · 1080p · H.264");
        assert_eq!(one("youtube-4k").spec, "16:9 · 4K · H.265");
        assert_eq!(one("vertical").spec, "9:16 · 1080×1920 · H.264");
        let square = one("square");
        assert_eq!((square.width, square.height), (Some(1080), Some(1080)));
        assert_eq!(square.spec, "1:1 · 1080×1080 · H.264");
        let feed = one("instagram-feed");
        assert_eq!((feed.width, feed.height), (Some(1080), Some(1350)));
        assert_eq!(feed.aspect, "4x5");
        let master = one("master");
        // No footage: a 1080p master.
        assert_eq!((master.width, master.height), (Some(1920), Some(1080)));
        assert_eq!(master.spec, "16:9 · 1080p · ProRes 422 HQ");
        assert_eq!(
            (master.audio_bitrate, master.captions.as_str()),
            (None, "none")
        );
        let mp3 = one("audio-mp3");
        assert_eq!((mp3.width, mp3.codec.clone()), (None, None));
        assert_eq!(mp3.spec, "Audio · MP3 · 320 kbps");
        assert_eq!(one("audio-wav").spec, "Audio · WAV · 48 kHz 16-bit");
    }

    #[test]
    fn overrides_change_one_preset_and_reject_nonsense() {
        let mut chosen = vec![one("vertical"), one("audio-mp3")];
        let sets: Vec<String> = [
            "vertical.quality=small",
            // An older id still names it.
            "shorts.fps=60",
            "tiktok.audio_bitrate=128k",
            "audio-mp3.quality=balanced",
        ]
        .map(String::from)
        .to_vec();
        apply_overrides(&mut chosen, &sets).unwrap();
        assert_eq!(chosen[0].quality, "small");
        assert_eq!(chosen[0].fps, Some(60));
        assert_eq!(chosen[0].audio_bitrate, Some(128));
        assert_eq!(chosen[0].spec, "9:16 · 1080×1920 · H.264 · 60 fps");
        assert_eq!(chosen[1].audio_bitrate, Some(192), "the quality's bitrate");

        for bad in [
            "shorts",
            "shorts.quality",
            "youtube.quality=high",
            "shorts.colour=red",
            "shorts.quality=best",
            "shorts.fps=29",
            "shorts.width=8",
            "shorts.codec=av1",
            "shorts.codec=prores",
            "audio-mp3.width=100",
            "audio-mp3.captions=burn",
            "audio-mp3.format=mp4",
            "shorts.audio_bitrate=lots",
        ] {
            let mut chosen = vec![one("vertical"), one("audio-mp3")];
            let err = apply_overrides(&mut chosen, &[bad.to_string()]).unwrap_err();
            assert_eq!(err.code(), crate::error::Code::InvalidInput, "{bad}");
        }
        let mut wav = vec![one("audio-wav")];
        assert!(apply_overrides(&mut wav, &["audio-wav.audio_bitrate=192".into()]).is_err());
        let mut yt = vec![one("youtube")];
        apply_overrides(
            &mut yt,
            &["youtube.codec=prores".into(), "youtube.format=mov".into()],
        )
        .unwrap();
        assert_eq!(yt[0].audio_bitrate, None);
        let mut s = vec![one("vertical")];
        apply_overrides(&mut s, &["vertical.format=wav".into()]).unwrap();
        assert!(s[0].is_audio());
        assert_eq!((s[0].captions.as_str(), s[0].width), ("none", None));
    }

    #[test]
    fn custom_takes_any_size_and_any_preset_its_sound() {
        let custom = one("custom");
        assert_eq!((custom.aspect.as_str(), custom.default), ("custom", false));
        assert_eq!(custom.spec, "1920×1080 · H.264");
        let mut chosen = vec![custom, one("audio-wav")];
        let sets: Vec<String> = [
            "custom.width=1080",
            "custom.height=1081",
            "custom.sample_rate=44100",
            "custom.channels=mono",
            "audio-wav.sample_rate=44.1k",
            "audio-wav.channels=1",
        ]
        .map(String::from)
        .to_vec();
        apply_overrides(&mut chosen, &sets).unwrap();
        // Sizes are kept even, as the encoders need.
        assert_eq!(
            (chosen[0].width, chosen[0].height),
            (Some(1080), Some(1080))
        );
        assert_eq!((chosen[0].sample_rate, chosen[0].channels), (44100, 1));
        assert_eq!(chosen[0].spec, "1080×1080 · H.264 · 44.1 kHz · mono");
        assert_eq!(chosen[1].spec, "Audio · WAV · 44.1 kHz 16-bit · mono");
        let wav = encoding(&chosen[1], 30, None).unwrap();
        assert!((wav.bytes_per_second - 44100.0 * 2.0).abs() < 1.0);

        for bad in ["custom.sample_rate=96000", "custom.channels=5.1"] {
            let mut chosen = vec![one("custom")];
            let err = apply_overrides(&mut chosen, &[bad.to_string()]).unwrap_err();
            assert_eq!(err.code(), crate::error::Code::InvalidInput, "{bad}");
        }
    }

    #[test]
    fn encoding_follows_codec_quality_and_hardware() {
        let has = |args: &[String], part: &[&str]| {
            args.windows(part.len())
                .any(|w| w.iter().map(String::as_str).eq(part.iter().copied()))
        };
        let yt = encoding(&one("youtube"), 30, None).unwrap();
        assert_eq!(yt.encoder, "libx264");
        assert!(
            has(&yt.args, &["-preset", "slow", "-crf", "18"]),
            "{:?}",
            yt.args
        );
        assert!(has(&yt.args, &["-c:a", "aac", "-b:a", "256k"]));
        let k4 = encoding(&one("youtube-4k"), 30, None).unwrap();
        assert!(has(&k4.args, &["-c:v", "libx265"]) && has(&k4.args, &["-tag:v", "hvc1"]));
        let master = encoding(&one("master"), 30, None).unwrap();
        assert!(has(&master.args, &["-c:v", "prores_ks", "-profile:v", "3"]));
        assert!(has(&master.args, &["-c:a", "pcm_s16le"]));
        let hw = encoding(&one("vertical"), 30, Some("h264_nvenc")).unwrap();
        assert_eq!(hw.encoder, "h264_nvenc");
        assert!(
            has(&hw.args, &["-c:v", "h264_nvenc", "-b:v", "8000k"]),
            "{:?}",
            hw.args
        );
        let mp3 = encoding(&one("audio-mp3"), 30, None).unwrap();
        assert_eq!(mp3.args, strings(&["-c:a", "libmp3lame", "-b:a", "320k"]));
        assert_eq!(mp3.bytes_per_second, 40_000.0);
        let wav = encoding(&one("audio-wav"), 30, None).unwrap();
        assert_eq!(wav.args, strings(&["-c:a", "pcm_s16le"]));
        let shorts = encoding(&one("vertical"), 30, None).unwrap();
        let sixty = encoding(&one("vertical"), 60, None).unwrap();
        assert!(sixty.bytes_per_second > shorts.bytes_per_second);
        assert!(k4.bytes_per_second > yt.bytes_per_second);
    }

    #[test]
    fn encoders_are_read_from_ffmpegs_list() {
        let text = " V....D libx264              libx264 H.264\n V....D h264_nvenc           NVIDIA NVENC H.264 encoder\n A....D aac                  AAC\n";
        let e = Encoders::parse(text);
        assert!(e.libx264 && e.h264_nvenc);
        assert!(!e.libx265 && !e.prores_ks);
        let warnings = missing_encoders(&[one("youtube-4k"), one("youtube")], &e);
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].starts_with("youtube-4k needs FFmpeg's libx265"));
        assert!(require_encoder(&one("audio-wav"), &e).is_ok());
        assert!(require_encoder(&one("master"), &e).is_err());
    }
}

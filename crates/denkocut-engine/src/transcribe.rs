//! Whisper's word timings come from its DTW token alignment (much more
//! accurate than its segment timestamps, which drift late around pauses).
//! Each token's DTW time marks roughly where it ends. Parakeet times every
//! token itself, but needs long audio split at pauses into short pieces.
//! Pauses measured in the audio then correct word starts (see
//! `analyze::refine_words`).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use clap::ValueEnum;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::analyze;
use crate::error::{failed, invalid, Result};
use crate::model::{Transcript, Word};
use crate::project::Project;
use crate::speech_cloud;
use crate::tools::{Tools, PARAKEET_FILES};
use crate::util::{command_with, round3, run};

/// A speech-to-text engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
#[schemars(inline)]
pub enum SpeechEngine {
    /// whisper.cpp on this computer (large-v3 turbo): about 100 languages, detected by itself.
    Whisper,
    /// NVIDIA Parakeet TDT 0.6B v2 on this computer: English only.
    #[serde(rename = "parakeet-v2")]
    ParakeetV2,
    /// NVIDIA Parakeet TDT 0.6B v3 on this computer: 25 European languages.
    #[serde(rename = "parakeet-v3")]
    ParakeetV3,
    /// Deepgram Nova-3, in the cloud with the person's own key.
    Deepgram,
    /// AssemblyAI, in the cloud with the person's own key.
    Assemblyai,
    /// ElevenLabs Scribe, in the cloud with the person's own key.
    Elevenlabs,
    /// DenkoCut's speech service in the cloud, paid in DenkoCut AI credits.
    Denkocut,
}

impl SpeechEngine {
    pub const ALL: [SpeechEngine; 7] = [
        SpeechEngine::Whisper,
        SpeechEngine::ParakeetV2,
        SpeechEngine::ParakeetV3,
        SpeechEngine::Deepgram,
        SpeechEngine::Assemblyai,
        SpeechEngine::Elevenlabs,
        SpeechEngine::Denkocut,
    ];

    pub fn name(self) -> &'static str {
        match self {
            SpeechEngine::Whisper => "whisper",
            SpeechEngine::ParakeetV2 => "parakeet-v2",
            SpeechEngine::ParakeetV3 => "parakeet-v3",
            SpeechEngine::Deepgram => "deepgram",
            SpeechEngine::Assemblyai => "assemblyai",
            SpeechEngine::Elevenlabs => "elevenlabs",
            SpeechEngine::Denkocut => "denkocut",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            SpeechEngine::Whisper => "Whisper",
            SpeechEngine::ParakeetV2 => "Parakeet v2",
            SpeechEngine::ParakeetV3 => "Parakeet v3",
            SpeechEngine::Deepgram => "Deepgram",
            SpeechEngine::Assemblyai => "AssemblyAI",
            SpeechEngine::Elevenlabs => "ElevenLabs",
            SpeechEngine::Denkocut => "DenkoCut AI",
        }
    }

    /// Whether the clip's sound leaves this computer.
    pub fn is_cloud(self) -> bool {
        !matches!(
            self,
            SpeechEngine::Whisper | SpeechEngine::ParakeetV2 | SpeechEngine::ParakeetV3
        )
    }

    pub fn ready(self, tools: &Tools) -> std::result::Result<(), String> {
        match self {
            SpeechEngine::Whisper => tools.whisper().map(drop).map_err(|e| e.to_string()),
            SpeechEngine::ParakeetV2 | SpeechEngine::ParakeetV3 => tools
                .parakeet(self == SpeechEngine::ParakeetV3)
                .map(drop)
                .map_err(|e| e.to_string()),
            SpeechEngine::Denkocut => speech_cloud::session()
                .map(drop)
                .ok_or_else(|| "not signed in to DenkoCut".to_string()),
            _ => match speech_cloud::api_key(self) {
                Some(_) => Ok(()),
                None => Err(format!("no {} key is saved", self.label())),
            },
        }
    }
}

/// 16 kHz mono, 16-bit.
const RATE: u32 = 16_000;

/// `--speech-only` leaves out clips with less speech than this, in seconds:
/// music, background sound, a word in passing.
pub const SPEECH_MIN: f64 = 1.0;

/// Kept in the index so a clip is checked once. `None` when the check isn't
/// on this computer.
pub fn speech_seconds(
    tools: &Tools,
    project: &Project,
    media_id: &str,
    low_priority: bool,
) -> Result<Option<f64>> {
    if let Some(seconds) = project.speech(media_id)? {
        return Ok(Some(seconds));
    }
    let Some((program, model)) = tools.speech_check() else {
        return Ok(None);
    };
    if !project.media(media_id)?.info.has_audio {
        return Ok(Some(0.0));
    }
    let audio = extract(tools, project, media_id, "wav", "pcm_s16le", low_priority)?;
    let out = run(
        command_with(program, low_priority)
            .args(["-np", "-vm"])
            .arg(model)
            .arg("-f")
            .arg(&audio),
        "the speech check (whisper-vad-speech-segments)",
    );
    let _ = std::fs::remove_file(&audio);
    let seconds = speech_in(&String::from_utf8_lossy(&out?.stdout));
    project.save_speech(media_id, seconds)?;
    Ok(Some(seconds))
}

/// Lines read "Speech segment 0: start = 10.00, end = 182.00" in hundredths.
fn speech_in(report: &str) -> f64 {
    let number = |line: &str, key: &str| -> Option<f64> {
        let rest = &line[line.find(key)? + key.len()..];
        rest.split(|c: char| c == ',' || c.is_whitespace())
            .find(|t| !t.is_empty())?
            .parse()
            .ok()
    };
    let total: f64 = report
        .lines()
        .filter(|l| l.trim_start().starts_with("Speech segment"))
        .filter_map(|l| Some((number(l, "end =")? - number(l, "start =")?).max(0.0)))
        // Not `sum`: an empty f64 sum is -0.0, which JSON shows as such.
        .fold(0.0, |a, b| a + b);
    round3(total / 100.0)
}

/// A file of its own, since the app and an agent can work on one clip at once.
fn extract(
    tools: &Tools,
    project: &Project,
    media_id: &str,
    ext: &str,
    codec: &str,
    low_priority: bool,
) -> Result<PathBuf> {
    let item = project.media(media_id)?;
    let cache = project.dir.join("cache");
    std::fs::create_dir_all(&cache)?;
    let audio = cache.join(format!("audio-{media_id}-{}.{ext}", run_id()));
    run(
        command_with(tools.ffmpeg()?, low_priority)
            .args(["-y", "-hide_banner", "-loglevel", "error", "-nostdin", "-i"])
            .arg(project.media_path(item))
            .args(["-vn", "-ac", "1", "-ar", "16000", "-c:a", codec])
            .arg(&audio),
        "ffmpeg (audio extraction)",
    )?;
    Ok(audio)
}

/// `terms` are names and words to spell right, for engines that take them.
pub fn transcribe(
    tools: &Tools,
    project: &Project,
    media_id: &str,
    language: Option<&str>,
    engine: SpeechEngine,
    terms: &[String],
    low_priority: bool,
) -> Result<Transcript> {
    let item = project.media(media_id)?;
    if !item.info.has_audio {
        return Err(invalid(format!(
            "clip {media_id} has no audio to transcribe"
        )));
    }
    tools.ffmpeg()?;
    // Check the engine is there before spending time on the audio.
    match engine {
        SpeechEngine::ParakeetV2 | SpeechEngine::ParakeetV3 => {
            let v3 = engine == SpeechEngine::ParakeetV3;
            tools.parakeet(v3)?;
            check_parakeet_language(v3, language)?;
        }
        SpeechEngine::Whisper => {
            tools.whisper()?;
        }
        SpeechEngine::Denkocut => {
            let session = speech_cloud::require_session()?;
            let transcript = denkocut(
                tools,
                project,
                &session,
                media_id,
                language,
                terms,
                low_priority,
            )?;
            return finish(tools, project, transcript);
        }
        cloud => {
            speech_cloud::require_key(cloud)?;
        }
    }

    let cache = project.dir.join("cache");
    // Services get FLAC, about half the size of the WAV the local engines read.
    let (ext, codec) = if engine.is_cloud() {
        ("flac", "flac")
    } else {
        ("wav", "pcm_s16le")
    };
    let audio = extract(tools, project, media_id, ext, codec, low_priority)?;
    let transcript = match engine {
        SpeechEngine::Whisper => whisper(
            tools,
            &cache,
            &audio,
            media_id,
            language,
            terms,
            low_priority,
        ),
        SpeechEngine::ParakeetV2 | SpeechEngine::ParakeetV3 => {
            let v3 = engine == SpeechEngine::ParakeetV3;
            let at = (cache.as_path(), audio.as_path(), media_id);
            parakeet(tools, v3, project, at, language, low_priority)
        }
        cloud => speech_cloud::transcribe(cloud, &audio, media_id, language, terms).map(|heard| {
            Transcript {
                media_id: media_id.to_string(),
                language: heard.language,
                model: heard.model,
                words: heard.words,
            }
        }),
    };
    let _ = std::fs::remove_file(&audio);
    finish(tools, project, transcript?)
}

fn finish(tools: &Tools, project: &Project, mut transcript: Transcript) -> Result<Transcript> {
    let media_id = transcript.media_id.clone();
    let media_id = media_id.as_str();
    // Engines can "hear" words in silence (whisper writes "Thank you." on a
    // silent clip); words wholly inside a measured pause were never said.
    let silences = match project.silences(media_id)? {
        Some(silences) => silences,
        None => analyze::analyze_pauses(tools, project, media_id)?,
    };
    transcript.words = drop_words_in_silence(transcript.words, &silences, media_id);
    project.save_transcript(&transcript)?;
    Ok(transcript)
}

/// DenkoCut's cloud takes pieces of at most this long: a request holds about
/// 36 minutes of the sound sent (`denkocut`).
const CLOUD_PIECE_MAX: f64 = 30.0 * 60.0;

/// 16 kbps Opus: about 120 KB a minute, a sixth of FLAC, and plenty for
/// speech.
fn denkocut(
    tools: &Tools,
    project: &Project,
    session: &speech_cloud::Session,
    media_id: &str,
    language: Option<&str>,
    terms: &[String],
    low_priority: bool,
) -> Result<Transcript> {
    let item = project.media(media_id)?;
    let silences = match project.silences(media_id)? {
        Some(s) => s,
        None => analyze::analyze_pauses(tools, project, media_id)?,
    };
    let cache = project.dir.join("cache");
    std::fs::create_dir_all(&cache)?;
    let mut words = Vec::new();
    let mut heard_language = None;
    for (from, to) in piece_bounds(item.info.duration, &silences, CLOUD_PIECE_MAX) {
        let sound = cache.join(format!("speech-{media_id}-{}.ogg", run_id()));
        let made = run(
            command_with(tools.ffmpeg()?, low_priority)
                .args(["-y", "-hide_banner", "-loglevel", "error", "-nostdin"])
                .args([
                    "-ss",
                    &format!("{from:.3}"),
                    "-t",
                    &format!("{:.3}", to - from),
                ])
                .arg("-i")
                .arg(project.media_path(item))
                .args(["-vn", "-ac", "1", "-ar", "16000", "-c:a", "libopus"])
                .args(["-b:a", "16k", "-application", "voip"])
                .arg(&sound),
            "ffmpeg (sound for cloud transcription)",
        );
        let heard =
            made.and_then(|_| speech_cloud::denkocut(session, &sound, to - from, language, terms));
        let _ = std::fs::remove_file(&sound);
        let heard = heard?;
        heard_language = heard_language.or(heard.language);
        words.extend(heard.words.into_iter().map(|mut w| {
            w.start = round3(w.start + from);
            w.end = round3(w.end + from);
            w
        }));
    }
    for (i, w) in words.iter_mut().enumerate() {
        w.id = format!("{media_id}.w{i}");
    }
    Ok(Transcript {
        media_id: media_id.to_string(),
        language: heard_language.or(language.map(String::from)),
        model: "denkocut".into(),
        words,
    })
}

/// Seconds. A quieter speaker's words can measure as shorter silences.
const NO_ONE_SPOKE: f64 = 1.0;

fn drop_words_in_silence(words: Vec<Word>, silences: &[(f64, f64)], media_id: &str) -> Vec<Word> {
    words
        .into_iter()
        .filter(|w| {
            !silences
                .iter()
                .any(|&(s, e)| e - s >= NO_ONE_SPOKE && w.start >= s && w.end <= e)
        })
        .enumerate()
        .map(|(i, mut w)| {
            w.id = format!("{media_id}.w{i}");
            w
        })
        .collect()
}

fn whisper(
    tools: &Tools,
    cache: &Path,
    wav: &Path,
    media_id: &str,
    language: Option<&str>,
    terms: &[String],
    low_priority: bool,
) -> Result<Transcript> {
    let (whisper, model) = tools.whisper()?;
    let out_base = cache.join(format!("whisper-{}", file_stem(wav)));
    let mut cmd = command_with(whisper, low_priority);
    cmd.arg("-m").arg(model).arg("-f").arg(wav).args([
        "-l",
        language.unwrap_or("auto"),
        "-ojf",
        "-np",
        "-t",
        &threads(),
    ]);
    if let Some(preset) = dtw_preset(model) {
        // DTW needs attention weights, which flash attention doesn't expose.
        cmd.args(["-dtw", &preset, "-nfa"]);
    }
    if !terms.is_empty() {
        // whisper reads the prompt as text said just before, so names in it
        // come out spelled the same way.
        cmd.arg("--prompt").arg(format!("{}.", terms.join(", ")));
    }
    cmd.arg("-of").arg(&out_base);
    run(&mut cmd, "whisper-cli")?;

    let json_path = out_base.with_extension("json");
    // whisper can emit broken UTF-8 when a character is split across tokens.
    let text = String::from_utf8_lossy(&std::fs::read(&json_path)?).to_string();
    let _ = std::fs::remove_file(&json_path);
    let value: Value = serde_json::from_str(&text)?;
    Ok(Transcript {
        media_id: media_id.to_string(),
        language: value
            .pointer("/result/language")
            .and_then(Value::as_str)
            .map(String::from),
        model: model_name(model),
        words: parse_whisper_tokens(&value, media_id),
    })
}

/// Unique in this process and across processes.
fn run_id() -> String {
    static RUNS: AtomicU64 = AtomicU64::new(0);
    format!(
        "{}-{}",
        std::process::id(),
        RUNS.fetch_add(1, Ordering::Relaxed)
    )
}

fn file_stem(path: &Path) -> String {
    path.file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default()
}

fn threads() -> String {
    std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .clamp(1, 8)
        .to_string()
}

/// Parakeet degrades on long audio, so it hears pieces of at most this many
/// seconds, split at pauses.
const PIECE_MAX: f64 = 20.0;

/// The languages Parakeet TDT 0.6B v3 knows; v2 knows only English.
const PARAKEET_V3_LANGUAGES: [&str; 25] = [
    "bg", "cs", "da", "de", "el", "en", "es", "et", "fi", "fr", "hr", "hu", "it", "lt", "lv", "mt",
    "nl", "pl", "pt", "ro", "ru", "sk", "sl", "sv", "uk",
];

/// Parakeet can't tell which language it hears, so a language it doesn't
/// know is refused up front rather than transcribed into nonsense.
fn check_parakeet_language(v3: bool, language: Option<&str>) -> Result<()> {
    let Some(lang) = language else {
        return Ok(());
    };
    let known = if v3 {
        PARAKEET_V3_LANGUAGES.contains(&lang)
    } else {
        lang == "en"
    };
    if known {
        return Ok(());
    }
    Err(invalid(format!(
        "Parakeet {} doesn't know the language \"{lang}\". Use --engine whisper.",
        if v3 { "v3" } else { "v2" }
    )))
}

fn parakeet(
    tools: &Tools,
    v3: bool,
    project: &Project,
    (cache, wav, media_id): (&Path, &Path, &str),
    language: Option<&str>,
    low_priority: bool,
) -> Result<Transcript> {
    let (program, model) = tools.parakeet(v3)?;
    let silences = match project.silences(media_id)? {
        Some(s) => s,
        None => analyze::analyze_pauses(tools, project, media_id)?,
    };
    let samples = pcm_samples(&std::fs::read(wav)?)?;
    let duration = samples.len() as f64 / f64::from(RATE);
    let pieces = piece_bounds(duration, &silences, PIECE_MAX);

    let dir = cache.join(format!("parakeet-{}", file_stem(wav)));
    std::fs::create_dir_all(&dir)?;
    let mut files: Vec<PathBuf> = Vec::new();
    for (i, (from, to)) in pieces.iter().enumerate() {
        let a = ((from * f64::from(RATE)) as usize).min(samples.len());
        let b = ((to * f64::from(RATE)) as usize).min(samples.len());
        let file = dir.join(format!("{i:05}.wav"));
        std::fs::write(&file, wav_bytes(&samples[a..b]))?;
        files.push(file);
    }
    let file_arg = |name: &str, file: &str| format!("--{name}={}", model.join(file).display());
    let mut cmd = command_with(program, low_priority);
    cmd.args([
        file_arg("encoder", PARAKEET_FILES[0]),
        file_arg("decoder", PARAKEET_FILES[1]),
        file_arg("joiner", PARAKEET_FILES[2]),
        file_arg("tokens", PARAKEET_FILES[3]),
        "--model-type=nemo_transducer".to_string(),
        format!("--num-threads={}", threads()),
    ])
    .args(&files);
    let out = run(&mut cmd, "sherpa-onnx (Parakeet)");
    let _ = std::fs::remove_dir_all(&dir);
    let out = out?;
    // One JSON line per piece, in the order given.
    let results: Vec<Value> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|l| l.trim_start().starts_with('{'))
        .map(serde_json::from_str)
        .collect::<std::result::Result<_, _>>()?;
    if results.len() != pieces.len() {
        return Err(failed(format!(
            "sherpa-onnx returned {} results for {} pieces of audio",
            results.len(),
            pieces.len()
        )));
    }
    let timed: Vec<(f64, Value)> = pieces.iter().map(|p| p.0).zip(results).collect();
    Ok(Transcript {
        media_id: media_id.to_string(),
        language: language.map(String::from),
        model: model_name(model),
        words: parse_parakeet_pieces(&timed, media_id),
    })
}

fn pcm_samples(bytes: &[u8]) -> Result<Vec<i16>> {
    let bad = || failed("the extracted audio isn't a WAV file DenkoCut can read");
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err(bad());
    }
    let mut at = 12;
    while at + 8 <= bytes.len() {
        let size = u32::from_le_bytes([bytes[at + 4], bytes[at + 5], bytes[at + 6], bytes[at + 7]])
            as usize;
        let body = at + 8;
        if &bytes[at..at + 4] == b"data" {
            let end = body.saturating_add(size).min(bytes.len());
            return Ok(bytes[body..end]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|b| i16::from_le_bytes(*b))
                .collect());
        }
        at = body + size + size % 2;
    }
    Err(bad())
}

fn wav_bytes(samples: &[i16]) -> Vec<u8> {
    let data = (samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes()); // the fmt chunk's size
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&RATE.to_le_bytes());
    out.extend_from_slice(&(RATE * 2).to_le_bytes()); // bytes a second
    out.extend_from_slice(&2u16.to_le_bytes()); // bytes a frame
    out.extend_from_slice(&16u16.to_le_bytes()); // bits a sample
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data.to_le_bytes());
    for s in samples {
        out.extend_from_slice(&s.to_le_bytes());
    }
    out
}

/// Cut at the last pause in reach, but not in a piece's first quarter (a
/// piece that short helps nobody).
pub(crate) fn piece_bounds(duration: f64, silences: &[(f64, f64)], max: f64) -> Vec<(f64, f64)> {
    let mut pieces = Vec::new();
    let mut from = 0.0;
    while duration - from > max {
        let (low, high) = (from + max / 4.0, from + max);
        let cut = silences
            .iter()
            .rfind(|(s, e)| *s < high && *e > low)
            .map(|(s, e)| ((s + e) / 2.0).clamp(s.max(low), e.min(high)))
            .unwrap_or(high);
        pieces.push((from, cut));
        from = cut;
    }
    pieces.push((from, duration));
    pieces
}

/// Punctuation joins the word before it without stretching its end across
/// the pause after it.
pub(crate) fn parse_parakeet_pieces(pieces: &[(f64, Value)], media_id: &str) -> Vec<Word> {
    let mut words: Vec<Word> = Vec::new();
    for (offset, result) in pieces {
        let list = |name: &str| {
            result
                .get(name)
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default()
        };
        let (tokens, starts, lengths) = (list("tokens"), list("timestamps"), list("durations"));
        // A new word starts at the piece's first token, at a token with a
        // leading space, and after the vocabulary's lone word-boundary token
        // (a token that is only a space).
        let mut space = true;
        for (i, tok) in tokens.iter().enumerate() {
            let raw = tok.as_str().unwrap_or("");
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                space = space || !raw.is_empty();
                continue;
            }
            let start = offset + starts.get(i).and_then(Value::as_f64).unwrap_or(0.0);
            let end = start + lengths.get(i).and_then(Value::as_f64).unwrap_or(0.0);
            let new_word = raw.starts_with(' ') || space;
            space = false;
            if is_punctuation(trimmed) {
                if let Some(last) = words.last_mut() {
                    last.text.push_str(trimmed);
                }
                continue;
            }
            match words.last_mut() {
                Some(last) if !new_word => {
                    last.text.push_str(trimmed);
                    last.end = round3(end.max(last.end));
                }
                _ => {
                    let start = start.max(words.last().map_or(0.0, |w| w.end));
                    words.push(Word {
                        id: String::new(),
                        start: round3(start),
                        end: round3(end.max(start + 0.05)),
                        text: trimmed.to_string(),
                    });
                }
            }
        }
    }
    for (i, w) in words.iter_mut().enumerate() {
        w.id = format!("{media_id}.w{i}");
    }
    words
}

fn model_name(model: &Path) -> String {
    model
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default()
}

/// "ggml-small.bin" → "small", "ggml-large-v3-turbo.bin" → "large.v3.turbo".
pub(crate) fn dtw_preset(model: &Path) -> Option<String> {
    let name = model_name(model);
    let core = name.strip_prefix("ggml-")?.strip_suffix(".bin")?;
    // Quantized variants ("ggml-small-q5_1.bin") use the same alignment heads.
    let core = core.split("-q").next().unwrap_or(core);
    let preset = core.replace('-', ".");
    const KNOWN: [&str; 12] = [
        "tiny",
        "tiny.en",
        "base",
        "base.en",
        "small",
        "small.en",
        "medium",
        "medium.en",
        "large.v1",
        "large.v2",
        "large.v3",
        "large.v3.turbo",
    ];
    KNOWN.contains(&preset.as_str()).then_some(preset)
}

fn is_marker(text: &str) -> bool {
    let t = text.trim();
    (t.starts_with('[') && t.ends_with(']'))
        || (t.starts_with('(') && t.ends_with(')'))
        || (t.starts_with('*') && t.ends_with('*'))
}

fn is_punctuation(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|c| !c.is_alphanumeric())
}

struct Pending {
    text: String,
    end: f64,
    first_from: f64,
}

/// Markers ("[BLANK_AUDIO]", "(upbeat music)") can span a few words. An
/// opening bracket with no close within a few words is ordinary text.
fn drop_markers(pending: Vec<Pending>) -> Vec<Pending> {
    const MAX_MARKER_WORDS: usize = 5;
    let mut drop = vec![false; pending.len()];
    let mut i = 0;
    while i < pending.len() {
        let t = pending[i].text.trim();
        if is_marker(t) || is_punctuation(t) {
            drop[i] = true;
        } else if let Some(close) = match t.chars().next() {
            Some('[') => Some(']'),
            Some('(') => Some(')'),
            _ => None,
        } {
            let last = pending.len().min(i + MAX_MARKER_WORDS);
            if let Some(end) = (i + 1..last).find(|&j| pending[j].text.trim().ends_with(close)) {
                drop[i..=end].iter_mut().for_each(|d| *d = true);
                i = end;
            }
        }
        i += 1;
    }
    pending
        .into_iter()
        .zip(drop)
        .filter(|(_, d)| !d)
        .map(|(p, _)| p)
        .collect()
}

/// whisper's full JSON (`-ojf`, tokens with DTW times).
pub(crate) fn parse_whisper_tokens(value: &Value, media_id: &str) -> Vec<Word> {
    let segments = value
        .get("transcription")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut pending: Vec<Pending> = Vec::new();
    for seg in &segments {
        let tokens = seg
            .get("tokens")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut first_in_segment = true;
        for tok in &tokens {
            let raw = tok.get("text").and_then(Value::as_str).unwrap_or("");
            if raw.starts_with("[_") {
                continue; // special tokens: [_BEG_], [_TT_123], ...
            }
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                continue;
            }
            let dtw = tok.get("t_dtw").and_then(Value::as_f64).unwrap_or(-1.0);
            let to = tok
                .pointer("/offsets/to")
                .and_then(Value::as_f64)
                .unwrap_or(0.0)
                / 1000.0;
            let from = tok
                .pointer("/offsets/from")
                .and_then(Value::as_f64)
                .unwrap_or(0.0)
                / 1000.0;
            let t = if dtw >= 0.0 { dtw / 100.0 } else { to };

            if is_punctuation(trimmed) && !pending.is_empty() && !raw.starts_with(' ') {
                if let Some(last) = pending.last_mut() {
                    last.text.push_str(trimmed);
                }
                continue;
            }
            let starts_word = raw.starts_with(' ') || first_in_segment || pending.is_empty();
            first_in_segment = false;
            if starts_word {
                pending.push(Pending {
                    text: trimmed.to_string(),
                    end: t,
                    first_from: from,
                });
            } else if let Some(last) = pending.last_mut() {
                last.text.push_str(trimmed);
                last.end = last.end.max(t);
            }
        }
    }

    let pending = drop_markers(pending);

    let mut words: Vec<Word> = Vec::new();
    let mut prev_end = 0.0f64;
    for p in pending {
        let end = p.end.max(prev_end + 0.05);
        // A word can't plausibly be much longer than its letters allow, so
        // don't let it stretch back across a pause before it.
        let chars = p.text.chars().filter(|c| c.is_alphanumeric()).count() as f64;
        let max_len = 0.25 + 0.12 * chars;
        let start = prev_end.max(end - max_len).max(if words.is_empty() {
            p.first_from.min(end - 0.05)
        } else {
            0.0
        });
        words.push(Word {
            id: String::new(),
            start: round3(start),
            end: round3(end),
            text: p.text,
        });
        prev_end = end;
    }
    for (i, w) in words.iter_mut().enumerate() {
        w.id = format!("{media_id}.w{i}");
    }
    words
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn tok(text: &str, from_ms: u32, to_ms: u32, dtw_cs: i32) -> Value {
        json!({"text": text, "offsets": {"from": from_ms, "to": to_ms}, "t_dtw": dtw_cs})
    }

    #[test]
    fn adds_up_the_speech_checks_segments_in_hundredths() {
        let report = "Detected 2 speech segments:\n\
                      Speech segment 0: start = 10.00, end = 182.00\n\
                      Speech segment 1: start = 448.00, end = 579.50\n";
        assert_eq!(speech_in(report), 3.035);
        // 0.0, not -0.0 (which JSON would show).
        assert!(speech_in("Detected 0 speech segments:\n").is_sign_positive());
    }

    #[test]
    fn builds_words_from_dtw_tokens() {
        let v = json!({
            "result": {"language": "en"},
            "transcription": [
                {"tokens": [
                    tok("[_BEG_]", 0, 0, -1),
                    tok(" Welcome", 0, 400, 40),
                    tok(" to", 400, 600, 64),
                    tok(" Sn", 600, 800, 92),
                    tok("ippy", 800, 900, 108),
                    tok(".", 900, 4300, 368),
                    tok("[_TT_215]", 4300, 4300, -1)
                ]},
                {"tokens": [
                    tok(" Today", 4300, 4800, 470),
                    tok(",", 4800, 4800, 480)
                ]}
            ]
        });
        let words = parse_whisper_tokens(&v, "m1");
        let texts: Vec<&str> = words.iter().map(|w| w.text.as_str()).collect();
        assert_eq!(texts, vec!["Welcome", "to", "Snippy.", "Today,"]);
        // The punctuation token's late DTW time doesn't stretch the word.
        assert_eq!(words[2].end, 1.08);
        // "Today" can't stretch back across the pause before it.
        assert!(words[3].start > 3.5, "start was {}", words[3].start);
        assert_eq!(words[3].end, 4.7);
        assert_eq!(words[0].id, "m1.w0");
    }

    #[test]
    fn markers_are_dropped() {
        let v = json!({"transcription": [{"tokens": [
            tok(" [", 0, 100, 10), tok("BL", 100, 200, 20), tok("ANK", 200, 300, 30),
            tok("_", 300, 400, 40), tok("AUDIO", 400, 500, 50), tok("]", 500, 600, 60)
        ]}]});
        assert!(parse_whisper_tokens(&v, "m1").is_empty());
    }

    #[test]
    fn multi_word_markers_are_dropped_but_unclosed_brackets_kept() {
        let v = json!({"transcription": [{"tokens": [
            tok(" (", 0, 100, 10), tok("up", 100, 200, 20), tok("beat", 200, 300, 30),
            tok(" music", 300, 400, 40), tok(")", 400, 500, 50),
            tok(" Hello", 500, 900, 90), tok(" (", 900, 950, 95), tok("so", 950, 1000, 100),
            tok(" to", 1000, 1100, 110), tok(" speak", 1100, 1200, 120),
            tok(" really", 1200, 1300, 130), tok(" truly", 1300, 1400, 140)
        ]}]});
        let words = parse_whisper_tokens(&v, "m1");
        let texts: Vec<&str> = words.iter().map(|w| w.text.as_str()).collect();
        assert_eq!(
            texts,
            vec!["Hello", "(so", "to", "speak", "really", "truly"]
        );
    }

    #[test]
    fn dtw_presets_from_model_names() {
        assert_eq!(
            dtw_preset(Path::new("models/ggml-small.bin")).as_deref(),
            Some("small")
        );
        assert_eq!(
            dtw_preset(Path::new("ggml-large-v3-turbo.bin")).as_deref(),
            Some("large.v3.turbo")
        );
        assert_eq!(
            dtw_preset(Path::new("ggml-base.en-q5_1.bin")).as_deref(),
            Some("base.en")
        );
        assert_eq!(dtw_preset(Path::new("custom.bin")), None);
    }

    #[test]
    fn words_heard_in_silence_are_dropped_and_ids_renumbered() {
        let word = |i: usize, start: f64, end: f64, text: &str| Word {
            id: format!("m1.w{i}"),
            start,
            end,
            text: text.into(),
        };
        let words = vec![
            word(0, 0.5, 0.9, "Thank"),
            word(1, 0.9, 1.2, "you."),
            word(2, 4.1, 4.5, "Hello"),
            // Overlaps the pause's edge: kept, refine_words trims it later.
            word(3, 5.8, 6.4, "there."),
            word(4, 9.1, 9.4, "Yes."),
        ];
        let kept = drop_words_in_silence(words, &[(0.0, 4.0), (6.0, 8.0), (9.0, 9.5)], "m1");
        let got: Vec<(&str, &str)> = kept
            .iter()
            .map(|w| (w.id.as_str(), w.text.as_str()))
            .collect();
        assert_eq!(
            got,
            [("m1.w0", "Hello"), ("m1.w1", "there."), ("m1.w2", "Yes.")]
        );
    }

    #[test]
    fn short_audio_is_one_piece() {
        assert_eq!(piece_bounds(12.0, &[(3.0, 4.0)], 20.0), vec![(0.0, 12.0)]);
    }

    #[test]
    fn long_audio_is_cut_in_the_last_pause_in_reach() {
        // Pauses at 8–9 s and 16–17 s: the first piece ends in the later one.
        let pieces = piece_bounds(30.0, &[(8.0, 9.0), (16.0, 17.0)], 20.0);
        assert_eq!(pieces, vec![(0.0, 16.5), (16.5, 30.0)]);
    }

    #[test]
    fn a_pause_in_a_pieces_first_quarter_is_passed_over() {
        // Only a pause at 2 s, inside the first 5 s: no pause in reach.
        let pieces = piece_bounds(45.0, &[(1.5, 2.5)], 20.0);
        assert_eq!(pieces, vec![(0.0, 20.0), (20.0, 40.0), (40.0, 45.0)]);
    }

    #[test]
    fn a_long_pause_is_cut_inside_the_piece() {
        // A pause from 15 s to 40 s: its middle is out of reach, so the cut
        // is at 20 s, still inside the pause.
        let pieces = piece_bounds(50.0, &[(15.0, 40.0)], 20.0);
        assert_eq!(pieces[0], (0.0, 20.0));
    }

    #[test]
    fn parakeet_tokens_become_words_at_their_piece_time() {
        let first = json!({
            "tokens": [" W", "el", "come", ".", " to"],
            "timestamps": [0.0, 0.16, 0.24, 0.40, 1.20],
            "durations": [0.16, 0.08, 0.16, 0.48, 0.16],
        });
        let second = json!({
            "tokens": [" Thanks", "!"],
            "timestamps": [0.5, 0.9],
            "durations": [0.3, 0.2],
        });
        let words = parse_parakeet_pieces(&[(0.0, first), (10.0, second)], "m1");
        let got: Vec<(&str, &str, f64, f64)> = words
            .iter()
            .map(|w| (w.id.as_str(), w.text.as_str(), w.start, w.end))
            .collect();
        assert_eq!(
            got,
            vec![
                // The full stop joins "Welcome" but doesn't stretch its end.
                ("m1.w0", "Welcome.", 0.0, 0.4),
                ("m1.w1", "to", 1.2, 1.36),
                ("m1.w2", "Thanks!", 10.5, 10.8),
            ]
        );
    }

    #[test]
    fn a_lone_space_token_starts_the_next_word() {
        // "not utilizing" can come as " not", " ", "util", "izing", and
        // "to 100" as " to", " ", "100".
        let piece = json!({
            "tokens": [" not", " ", "util", "izing", " to", " ", "1", "00", "."],
            "timestamps": [0.0, 0.2, 0.2, 0.4, 0.8, 1.0, 1.0, 1.1, 1.3],
            "durations": [0.2, 0.0, 0.2, 0.3, 0.2, 0.0, 0.1, 0.2, 0.0],
        });
        let words = parse_parakeet_pieces(&[(0.0, piece)], "m1");
        let text: Vec<&str> = words.iter().map(|w| w.text.as_str()).collect();
        assert_eq!(text, ["not", "utilizing", "to", "100."]);
    }

    #[test]
    fn wav_samples_round_trip() {
        let samples = vec![0i16, 1, -1, i16::MAX, i16::MIN];
        assert_eq!(pcm_samples(&wav_bytes(&samples)).unwrap(), samples);
        assert!(pcm_samples(b"not a wav file").is_err());
    }

    #[test]
    fn parakeet_refuses_a_language_it_doesnt_know() {
        assert!(check_parakeet_language(true, Some("de")).is_ok());
        assert!(check_parakeet_language(true, Some("hi")).is_err());
        assert!(check_parakeet_language(false, Some("de")).is_err());
        assert!(check_parakeet_language(false, None).is_ok());
    }
}

//! The treated sound of a whole clip is used in place of the clip's own sound
//! by renders and by its preview copy (proxy.rs), so the preview hears what
//! the export does. The footage itself is never changed.
//!
//! A `light` cleanup mixes the cleaned sound with the original at half each,
//! lined up to the sample, so the room stays. A cleanup without a strength
//! (made before strengths existed) is `strong`.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;

use nnnoiseless::DenoiseState;

use crate::edit::merge;
use crate::error::{failed, invalid, tool_missing, Error, Result};
use crate::model::{Edit, MediaItem, MediaKind, VoiceClean};
use crate::project::Project;
use crate::tools::Tools;
use crate::util::{command, last_lines, temp_beside};

/// Changes when the cleaning changes, so old files aren't reused. 2: the
/// cleaned sound lines up with the picture (RNNoise is one frame late).
pub const RECIPE: u32 = 2;
/// RNNoise works on 48 kHz sound.
const RATE: u32 = 48_000;
/// `voice`: how far the sound goes down between words (-26 dB; light -8 dB).
const BETWEEN_WORDS: f32 = 0.05;
const BETWEEN_WORDS_LIGHT: f32 = 0.4;
/// `light`: how much of the original is mixed back in (-6 dB of noise).
const ORIGINAL_LIGHT: f32 = 0.5;
/// `voice`: seconds kept before and after each word, and the length of the
/// ramps down and up.
const BEFORE: f64 = 0.12;
const AFTER: f64 = 0.2;
const RAMP: f64 = 0.05;
/// `voice`: pauses shorter than this stay up.
const BRIDGE: f64 = 0.35;

pub const MODES: [&str; 2] = ["noise", "voice"];
pub const STRENGTHS: [&str; 2] = ["light", "strong"];
pub const CHANNELS: [&str; 2] = ["left", "right"];

pub fn clean_of<'a>(edit: &'a Edit, media_id: &str) -> Option<&'a VoiceClean> {
    edit.voice.iter().find(|v| v.media_id == media_id)
}

/// "off" counts as none.
pub fn mode_of<'a>(edit: &'a Edit, media_id: &str) -> Option<&'a str> {
    clean_of(edit, media_id)
        .map(|v| v.clean.as_str())
        .filter(|m| *m != "off")
}

/// dB (0 as recorded), added to each piece's volume.
pub fn level_of(edit: &Edit, media_id: &str) -> f64 {
    edit.clip_sound
        .iter()
        .find(|c| c.media_id == media_id)
        .map_or(0.0, |c| c.level_db)
}

pub fn channel_of<'a>(edit: &'a Edit, media_id: &str) -> Option<&'a str> {
    edit.clip_sound
        .iter()
        .find(|c| c.media_id == media_id)
        .and_then(|c| c.channel.as_deref())
}

#[derive(Debug, Clone, PartialEq)]
pub struct Treatment {
    pub media_id: String,
    pub clean: Option<VoiceClean>,
    pub channel: Option<String>,
}

pub fn treatment(edit: &Edit, media_id: &str) -> Option<Treatment> {
    let t = Treatment {
        media_id: media_id.to_string(),
        clean: clean_of(edit, media_id).cloned(),
        channel: channel_of(edit, media_id).map(str::to_string),
    };
    (t.clean.is_some() || t.channel.is_some()).then_some(t)
}

pub fn key(t: &Treatment) -> String {
    let mut key = match &t.clean {
        Some(v) if v.clean == "off" => "recorded".to_string(),
        Some(v) if v.light() => format!("{}-light", v.clean),
        Some(v) => v.clean.clone(),
        None => "recorded".to_string(),
    };
    if let Some(v) = &t.clean {
        if v.tone.is_some() {
            key.push_str("-tone");
        }
        if let Some(e) = &v.even {
            key.push_str("-even-");
            key.push_str(e);
        }
    }
    if let Some(c) = &t.channel {
        key.push('-');
        key.push_str(c);
    }
    key
}

pub fn clean_path(project: &Project, item: &MediaItem, t: &Treatment) -> PathBuf {
    let stamp: String = item
        .fingerprint
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(12)
        .collect();
    project.dir.join("cache").join("voice").join(format!(
        "{}-{stamp}-{}-v{RECIPE}.wav",
        item.id,
        key(t)
    ))
}

pub fn ensure(
    tools: &Tools,
    project: &Project,
    t: &Treatment,
    progress: &dyn Fn(&str),
) -> Result<PathBuf> {
    let media_id = t.media_id.as_str();
    if let Some(v) = &t.clean {
        if v.clean != "off" && !MODES.contains(&v.clean.as_str()) {
            return Err(invalid(format!(
                "there's no voice cleanup called {}",
                v.clean
            )));
        }
        if v.tone
            .as_deref()
            .is_some_and(|x| !crate::voice_shape::TONES.contains(&x))
            || v.even
                .as_deref()
                .is_some_and(|x| !crate::voice_shape::EVENS.contains(&x))
        {
            return Err(invalid("tone is auto, and even out light or medium"));
        }
    }
    if let Some(c) = &t.channel {
        if !CHANNELS.contains(&c.as_str()) {
            return Err(invalid(format!(
                "there's no channel called {c}: left or right"
            )));
        }
    }
    let item = project.media(media_id)?;
    if item.kind == MediaKind::Image || !item.info.has_audio {
        return Err(invalid(format!("{media_id} has no sound to clean up")));
    }
    let target = clean_path(project, item, t);
    if target.is_file() {
        return Ok(target);
    }
    let original = decode(tools, &project.media_path(item), t.channel.as_deref())?;
    let Some(v) = &t.clean else {
        progress(&format!("Taking one channel of {} ...", item.path));
        encode(tools, &original, &target, &[])?;
        return Ok(target);
    };
    progress(&format!("Cleaning up the voice in {} ...", item.path));
    let mut samples = original.clone();
    if v.clean != "off" {
        denoise(&mut samples);
    }
    if v.clean != "off" && v.light() {
        for (s, o) in samples.iter_mut().zip(&original) {
            *s = *s * (1.0 - ORIGINAL_LIGHT) + o * ORIGINAL_LIGHT;
        }
    }
    if v.clean == "voice" {
        if let Some(t) = project.transcript(media_id)? {
            let words: Vec<(f64, f64)> = t.words.iter().map(|w| (w.start, w.end)).collect();
            let low = if v.light() {
                BETWEEN_WORDS_LIGHT
            } else {
                BETWEEN_WORDS
            };
            quiet_between_words(&mut samples, &words, low);
        }
    }
    let mut filters = shape_filters(v, &samples);
    if !filters.is_empty() {
        // Tone and Even out keep the voice's loudness: what they take off
        // (the compressor most) goes back on as a fixed gain, measured.
        if let (Some(before), Some(after)) = (
            loudness(tools, &samples, &[])?,
            loudness(tools, &samples, &filters)?,
        ) {
            let gain = (before - after).clamp(-12.0, 12.0);
            if gain.abs() >= 0.05 {
                filters.push(format!("volume={gain:.2}dB"));
            }
        }
    }
    encode(tools, &samples, &target, &filters)?;
    if !filters.is_empty() {
        std::fs::write(filters_path(&target), filters.join(","))?;
    }
    Ok(target)
}

fn filters_path(target: &Path) -> PathBuf {
    target.with_extension("filters.txt")
}

pub fn chosen_filters(project: &Project, t: &Treatment) -> Result<Option<String>> {
    let item = project.media(&t.media_id)?;
    Ok(std::fs::read_to_string(filters_path(&clean_path(project, item, t))).ok())
}

/// `samples` in the range of 16-bit samples.
pub fn shape_filters(v: &VoiceClean, samples: &[f32]) -> Vec<String> {
    if v.tone.is_none() && v.even.is_none() {
        return Vec::new();
    }
    let full: Vec<f64> = samples.iter().map(|s| *s as f64 / 32768.0).collect();
    let m = crate::voice_shape::measure(&full);
    let mut out = Vec::new();
    if v.tone.is_some() {
        out.extend(crate::voice_shape::tone_filters(m.as_ref()));
    }
    if let Some(e) = &v.even {
        out.extend(crate::voice_shape::even_filters(m.as_ref(), e));
    }
    out
}

/// In the range RNNoise expects (that of 16-bit samples).
fn decode(tools: &Tools, path: &Path, channel: Option<&str>) -> Result<Vec<f32>> {
    // Both channels as FFmpeg mixes them to one, as cleanups always have.
    let mono: &[&str] = match channel {
        Some("left") => &["-af", "pan=mono|c0=c0"],
        Some("right") => &["-af", "pan=mono|c0=c1"],
        _ => &["-ac", "1"],
    };
    let mut child = command(tools.ffmpeg()?)
        .args(["-hide_banner", "-v", "error", "-nostdin", "-i"])
        .arg(path)
        .args(["-map", "0:a:0"])
        .args(mono)
        .arg("-ar")
        .arg(RATE.to_string())
        .args(["-f", "f32le", "-"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| tool_missing(format!("could not start ffmpeg: {e}")))?;
    let mut bytes = Vec::new();
    if let Some(mut stdout) = child.stdout.take() {
        stdout.read_to_end(&mut bytes)?;
    }
    let out = child.wait_with_output()?;
    if !out.status.success() {
        return Err(Error::ToolFailed {
            tool: "ffmpeg (voice)".into(),
            code: out.status.code(),
            stderr: last_lines(&String::from_utf8_lossy(&out.stderr), 15),
        });
    }
    Ok(bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| f32::from_le_bytes(*b) * 32768.0)
        .collect())
}

/// RNNoise's output comes one frame late, so one more frame of silence
/// brings out the end, and the output is moved back a frame to line up with
/// the input.
fn denoise(samples: &mut [f32]) {
    let n = DenoiseState::FRAME_SIZE;
    let mut state = DenoiseState::new();
    let mut out = vec![0f32; n];
    let mut frame = vec![0f32; n];
    let mut cleaned = Vec::with_capacity(samples.len() + 2 * n);
    for chunk in samples.chunks(n).chain([&[][..]]) {
        frame.fill(0.0);
        frame[..chunk.len()].copy_from_slice(chunk);
        state.process_frame(&mut out, &frame);
        cleaned.extend_from_slice(&out);
    }
    let len = samples.len();
    samples.copy_from_slice(&cleaned[n..n + len]);
}

/// `words` in seconds of the file.
fn quiet_between_words(samples: &mut [f32], words: &[(f64, f64)], low: f32) {
    let spans = merge(
        words
            .iter()
            .map(|(a, b)| (a - BEFORE, b + AFTER + BRIDGE))
            .collect(),
    );
    let rate = RATE as f64;
    // Stretches are merged and far apart, so only the next one not yet
    // over can be up: walk them with the samples.
    let mut k = 0;
    for (i, s) in samples.iter_mut().enumerate() {
        let t = i as f64 / rate;
        while k < spans.len() && spans[k].1 - BRIDGE + RAMP < t {
            k += 1;
        }
        // How far inside that stretch of speech, 0 (out) to 1 (in).
        let up = spans.get(k).map_or(0.0, |(a, b)| {
            ((t - (a - RAMP)) / RAMP).clamp(0.0, 1.0)
                * ((b - BRIDGE + RAMP - t) / RAMP).clamp(0.0, 1.0)
        }) as f32;
        *s *= low + (1.0 - low) * up;
    }
}

fn encode(tools: &Tools, samples: &[f32], target: &Path, filters: &[String]) -> Result<()> {
    if let Some(dir) = target.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let partial = temp_beside(target, "wav");
    let out = ffmpeg_on(
        tools,
        samples,
        filters,
        "error",
        &["-c:a".as_ref(), "pcm_s16le".as_ref(), partial.as_os_str()],
    );
    if out.is_err() {
        let _ = std::fs::remove_file(&partial);
    }
    out?;
    std::fs::rename(&partial, target)?;
    Ok(())
}

/// Integrated LUFS; None when it's too quiet to measure.
fn loudness(tools: &Tools, samples: &[f32], filters: &[String]) -> Result<Option<f64>> {
    let mut chain = filters.to_vec();
    chain.push("ebur128".into());
    let printed = ffmpeg_on(
        tools,
        samples,
        &chain,
        "info",
        &["-f".as_ref(), "null".as_ref(), "-".as_ref()],
    )?;
    // The summary comes last: "I:  -20.1 LUFS".
    Ok(printed
        .lines()
        .rev()
        .find_map(|l| l.trim().strip_prefix("I:"))
        .and_then(|v| v.trim().trim_end_matches("LUFS").trim().parse::<f64>().ok())
        .filter(|v| v.is_finite() && *v > -70.0))
}

/// Returns what FFmpeg printed at `level`.
fn ffmpeg_on(
    tools: &Tools,
    samples: &[f32],
    filters: &[String],
    level: &str,
    output: &[&std::ffi::OsStr],
) -> Result<String> {
    let mut child = command(tools.ffmpeg()?)
        .args(["-y", "-hide_banner", "-nostats", "-v", level, "-nostdin"])
        .args(["-f", "f32le", "-ar"])
        .arg(RATE.to_string())
        .args(["-ac", "1", "-i", "-"])
        .args(if filters.is_empty() {
            Vec::new()
        } else {
            vec!["-af".to_string(), filters.join(",")]
        })
        .args(output)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| tool_missing(format!("could not start ffmpeg: {e}")))?;
    let stdin = child.stdin.take();
    let bytes: Vec<u8> = samples
        .iter()
        .flat_map(|s| (s / 32768.0).to_le_bytes())
        .collect();
    // Written on its own thread: on a long clip FFmpeg's log fills its pipe
    // before the samples are all in, and each side would wait for the other.
    let writer = std::thread::spawn(move || match stdin {
        Some(mut stdin) => stdin.write_all(&bytes),
        None => Ok(()),
    });
    let out = child.wait_with_output()?;
    let wrote = writer.join();
    let printed = String::from_utf8_lossy(&out.stderr).into_owned();
    if !out.status.success() {
        return Err(Error::ToolFailed {
            tool: "ffmpeg (voice)".into(),
            code: out.status.code(),
            stderr: last_lines(&printed, 15),
        });
    }
    wrote.map_err(|_| failed("the sound could not be sent to ffmpeg"))??;
    Ok(printed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loudness_of_a_long_clip_is_measured() {
        let tools = Tools::locate();
        // Five minutes: FFmpeg logs a line every 100 ms, far more than a pipe holds.
        let samples: Vec<f32> = (0..RATE as usize * 300)
            .map(|i| (i as f32 * 0.05).sin() * 8000.0)
            .collect();
        let measured = loudness(&tools, &samples, &[]).unwrap();
        assert!(measured.is_some());
    }

    #[test]
    fn a_clip_keeps_its_level_and_channel_and_its_sound_file_says_how_it_was_made() {
        let mut edit = Edit::default();
        let set = |edit: &mut Edit, level_db: f64, channel: Option<&str>| {
            crate::edit::apply_operation(
                edit,
                "p1",
                &crate::model::Operation::SetClipSound {
                    media_id: "m1".into(),
                    level_db,
                    channel: channel.map(str::to_string),
                },
            )
        };
        set(&mut edit, 3.0, Some("left"));
        assert_eq!(
            (level_of(&edit, "m1"), channel_of(&edit, "m1")),
            (3.0, Some("left"))
        );
        assert_eq!(level_of(&edit, "m2"), 0.0);
        assert_eq!(key(&treatment(&edit, "m1").unwrap()), "recorded-left");
        edit.voice.push(VoiceClean {
            media_id: "m1".into(),
            clean: "noise".into(),
            strength: Some("light".into()),
            tone: None,
            even: None,
        });
        assert_eq!(key(&treatment(&edit, "m1").unwrap()), "noise-light-left");
        edit.voice[0].clean = "off".into();
        edit.voice[0].tone = Some("auto".into());
        edit.voice[0].even = Some("light".into());
        assert_eq!(
            key(&treatment(&edit, "m1").unwrap()),
            "recorded-tone-even-light-left"
        );
        assert_eq!(mode_of(&edit, "m1"), None);
        edit.voice[0].clean = "noise".into();
        edit.voice[0].tone = None;
        edit.voice[0].even = None;
        set(&mut edit, 0.0, None);
        assert!(edit.clip_sound.is_empty());
        assert_eq!(key(&treatment(&edit, "m1").unwrap()), "noise-light");
        edit.voice.clear();
        assert!(treatment(&edit, "m1").is_none());
    }

    #[test]
    fn the_sound_goes_down_between_words_and_stays_up_through_short_pauses() {
        // 3 s of a steady level, words at 0.5–1.0 and 1.2–1.5 (a short pause).
        let mut samples = vec![1000f32; RATE as usize * 3];
        quiet_between_words(&mut samples, &[(0.5, 1.0), (1.2, 1.5)], BETWEEN_WORDS);
        let at = |t: f64| samples[(t * RATE as f64) as usize];
        assert_eq!(at(0.1), 1000.0 * BETWEEN_WORDS);
        assert_eq!(at(0.7), 1000.0);
        assert_eq!(at(1.1), 1000.0, "a short pause stays up");
        assert_eq!(at(2.5), 1000.0 * BETWEEN_WORDS);
    }

    #[test]
    fn the_cleaned_sound_lines_up_with_the_original() {
        // A loud sweep (nothing repeats, so only one shift lines it up) in
        // faint noise: the cleaned sound must match it at no shift, as a
        // half-and-half light mix needs.
        let n = RATE as usize * 2;
        let input: Vec<f32> = (0..n)
            .map(|i| {
                let t = i as f32 / RATE as f32 - 0.8;
                if (0.0..0.5).contains(&t) {
                    8000.0 * (std::f32::consts::TAU * (150.0 * t + 1200.0 * t * t)).sin()
                } else {
                    0.0
                }
            })
            .collect();
        let mut out = input.clone();
        denoise(&mut out);
        assert_eq!(out.len(), input.len());
        let shift_matching_best = (0..1000)
            .max_by_key(|&d| {
                (RATE as usize * 9 / 10..RATE as usize * 12 / 10)
                    .map(|i| input[i] as f64 * out[i + d] as f64)
                    .sum::<f64>() as i64
            })
            .unwrap();
        assert_eq!(shift_matching_best, 0);
    }

    #[test]
    fn noise_comes_down_once_it_has_been_heard_and_the_length_stays() {
        // Steady background noise (a simple LCG) at a room's level, about
        // 50 dB under full scale, no speech, for 4 s. RNNoise learns it over
        // the first moments, so measure the last 2 s. (Noise as loud as a
        // voice comes down far less: it's made for background noise.)
        const LEVEL: f32 = 200.0;
        let mut x: u32 = 1;
        let mut samples: Vec<f32> = (0..RATE as usize * 4)
            .map(|_| {
                x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                ((x >> 16) as f32 / 65536.0 - 0.5) * LEVEL
            })
            .collect();
        let tail = |v: &[f32]| v[RATE as usize * 2..].iter().map(|s| s * s).sum::<f32>();
        let before = tail(&samples);
        let len = samples.len();
        denoise(&mut samples);
        let after = tail(&samples);
        assert_eq!(samples.len(), len);
        assert!(after < before / 4.0, "{after} vs {before}");
    }
}

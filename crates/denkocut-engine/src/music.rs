// SPDX-License-Identifier: AGPL-3.0-only
//! Cached in `index/music-<id>-<fingerprint>.json`.
//!
//! The beats follow the classic method (Ellis 2007, as librosa uses): an
//! onset envelope from spectral flux, the tempo from its autocorrelation with
//! a preference around 120 BPM, then dynamic programming for beats that fall
//! on onsets and stay close to that tempo.

use std::io::Read;
use std::process::Stdio;

use rustfft::{num_complex::Complex, FftPlanner};
use serde::{Deserialize, Serialize};

use crate::error::{invalid, tool_missing, Error, Result};
use crate::model::MediaKind;
use crate::project::Project;
use crate::tools::Tools;
use crate::util::{command, last_lines, write_json};

/// Samples per second.
const RATE: u32 = 22050;
const N_FFT: usize = 2048;
const HOP: usize = 512;
pub const ENERGY_PER_SECOND: u32 = 2;
/// Bars are guessed as this many beats (most popular music).
const BEATS_PER_BAR: usize = 4;
/// Changes when the analysis changes, so old caches aren't reused.
const RECIPE: &str = "music-1";
/// A section must change this much (0 to 100) to count as a rise or a drop.
const RISE: f64 = 12.0;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Music {
    pub recipe: String,
    pub duration: f64,
    /// Beats per minute, or null without a steady beat.
    pub tempo: Option<f64>,
    /// How sure the tempo is, 0 to 1.
    pub tempo_confidence: f64,
    /// Every beat, in seconds of the file.
    pub beats: Vec<f64>,
    /// The first beat of each bar (a guess, assuming `beats_per_bar`).
    pub downbeats: Vec<f64>,
    pub beats_per_bar: usize,
    pub energy_per_second: u32,
    /// How loud it is, 0 to 100 (100 is its loud parts), smoothed.
    pub energy: Vec<u8>,
    /// How busy it is (how many notes and hits), 0 to 100, smoothed.
    pub activity: Vec<u8>,
    pub sections: Vec<Section>,
    pub rises: Vec<Change>,
    pub drops: Vec<Change>,
    /// Where it takes off: the first rise into its full sound (or the
    /// biggest rise), or null when it never does.
    pub takes_off: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Section {
    pub from: f64,
    pub to: f64,
    /// Loudness and busyness together, 0 to 100.
    pub intensity: u8,
    /// "quiet", "medium" or "full", against the song's biggest section.
    pub level: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Change {
    pub at: f64,
    pub before: u8,
    pub after: u8,
}

pub fn ensure(
    tools: &Tools,
    project: &Project,
    media_id: &str,
    progress: &dyn Fn(&str),
) -> Result<Music> {
    let item = project.media(media_id)?;
    if item.kind == MediaKind::Image || !item.info.has_audio {
        return Err(invalid(format!("{media_id} has no sound to analyse")));
    }
    let print: String = item
        .fingerprint
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(16)
        .collect();
    let path = project
        .dir
        .join("index")
        .join(format!("music-{media_id}-{print}.json"));
    if let Ok(text) = std::fs::read_to_string(&path) {
        if let Ok(found) = serde_json::from_str::<Music>(&text) {
            if found.recipe == RECIPE {
                return Ok(found);
            }
        }
    }
    progress(&format!("Listening to {} ...", item.path));
    let samples = decode(tools, &project.media_path(item))?;
    let music = analyze(&samples, RATE);
    std::fs::create_dir_all(project.dir.join("index"))?;
    write_json(&path, &music)?;
    Ok(music)
}

/// In seconds of the timeline, for the part of the song it uses. `to` is its
/// whole length; `plays_to` is where the export stops it when sooner.
pub fn on_timeline(m: &Music, r: &crate::layout::Resolved) -> serde_json::Value {
    let p = &r.placed;
    let speed = if p.speed > 0.0 { p.speed } else { 1.0 };
    let end_in_song = p.src_in + (r.full_end - r.out_start) * speed;
    let inside = |t: f64| t >= p.src_in - 1e-6 && t <= end_in_song + 1e-6;
    let at = |t: f64| round3(r.out_start + (t - p.src_in) / speed);
    let times = |v: &[f64]| {
        v.iter()
            .copied()
            .filter(|t| inside(*t))
            .map(at)
            .collect::<Vec<_>>()
    };
    let changes = |v: &[Change]| {
        v.iter()
            .filter(|c| inside(c.at))
            .map(|c| serde_json::json!({ "at": at(c.at), "before": c.before, "after": c.after }))
            .collect::<Vec<_>>()
    };
    let sections: Vec<serde_json::Value> = m
        .sections
        .iter()
        .filter(|s| s.to > p.src_in && s.from < end_in_song)
        .map(|s| {
            serde_json::json!({
                "from": at(s.from.max(p.src_in)),
                "to": at(s.to.min(end_in_song)),
                "intensity": s.intensity,
                "level": s.level,
            })
        })
        .collect();
    let mut out = serde_json::json!({
        "item": p.id,
        "from": round3(r.out_start),
        "to": round3(r.full_end),
        "song_from": round3(p.src_in),
        "song_to": round3(end_in_song),
        "beats": times(&m.beats),
        "downbeats": times(&m.downbeats),
        "sections": sections,
        "rises": changes(&m.rises),
        "drops": changes(&m.drops),
        "takes_off": m.takes_off.filter(|t| inside(*t)).map(at),
    });
    if r.out_end < r.full_end - 1e-3 {
        out["plays_to"] = serde_json::json!(round3(r.out_end));
    }
    out
}

fn decode(tools: &Tools, path: &std::path::Path) -> Result<Vec<f32>> {
    let mut child = command(tools.ffmpeg()?)
        .args(["-hide_banner", "-v", "error", "-nostdin", "-i"])
        .arg(path)
        .args(["-map", "0:a:0", "-ac", "1", "-ar"])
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
            tool: "ffmpeg (music)".into(),
            code: out.status.code(),
            stderr: last_lines(&String::from_utf8_lossy(&out.stderr), 15),
        });
    }
    Ok(bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| f32::from_le_bytes(*b))
        .collect())
}

pub fn analyze(samples: &[f32], rate: u32) -> Music {
    let duration = samples.len() as f64 / rate as f64;
    let fps = rate as f64 / HOP as f64;
    let (onset, low) = onsets(samples, rate);
    let (tempo, confidence, period) = tempo(&onset, fps);
    let beats: Vec<usize> = match period {
        Some(p) if onset.len() as f64 > p * 4.0 => track(&onset, p),
        _ => Vec::new(),
    };
    let downbeat_frames = downbeats(&beats, &onset, &low);
    // A frame's time is its middle: an onset shows in the frame it's centred in.
    let center = (N_FFT / 2) as f64 / rate as f64;
    let at = |f: usize| round3(f as f64 / fps + center);
    let energy = energy_line(samples, rate);
    let activity = activity_line(&onset, fps, energy.len());
    let intensity: Vec<f64> = energy
        .iter()
        .zip(&activity)
        .map(|(e, a)| 0.6 * *e as f64 + 0.4 * *a as f64)
        .collect();
    let candidates: Vec<f64> = if downbeat_frames.len() >= 4 {
        downbeat_frames
            .iter()
            .map(|f| *f as f64 / fps + center)
            .collect()
    } else {
        (1..(duration / 2.0) as usize)
            .map(|i| i as f64 * 2.0)
            .collect()
    };
    let sections = sections(&intensity, &candidates, duration);
    let (rises, drops) = changes(&sections);
    let full = sections.iter().map(|s| s.intensity).max().unwrap_or(0) as f64;
    let takes_off = rises
        .iter()
        .find(|r| r.after as f64 >= 0.8 * full)
        .or_else(|| rises.iter().max_by_key(|r| r.after - r.before))
        .map(|r| r.at);
    Music {
        recipe: RECIPE.into(),
        duration: round3(duration),
        tempo: tempo.map(|t| (t * 10.0).round() / 10.0),
        tempo_confidence: (confidence * 100.0).round() / 100.0,
        beats: beats.iter().map(|f| at(*f)).collect(),
        downbeats: downbeat_frames.iter().map(|f| at(*f)).collect(),
        beats_per_bar: BEATS_PER_BAR,
        energy_per_second: ENERGY_PER_SECOND,
        energy,
        activity,
        sections,
        rises,
        drops,
        takes_off,
    }
}

/// The onset envelope (spectral flux of the log spectrum up to about
/// 8 kHz) and the same for the lows (up to 150 Hz, kicks and bass), one
/// value per hop.
fn onsets(samples: &[f32], rate: u32) -> (Vec<f64>, Vec<f64>) {
    if samples.len() < N_FFT {
        return (Vec::new(), Vec::new());
    }
    let frames = 1 + (samples.len() - N_FFT) / HOP;
    let fft = FftPlanner::<f32>::new().plan_fft_forward(N_FFT);
    let window: Vec<f32> = (0..N_FFT)
        .map(|i| {
            let x = std::f32::consts::PI * 2.0 * i as f32 / N_FFT as f32;
            0.5 - 0.5 * x.cos()
        })
        .collect();
    let top = ((8000.0 * N_FFT as f64 / rate as f64) as usize).min(N_FFT / 2);
    let low_top = ((150.0 * N_FFT as f64 / rate as f64) as usize).max(2);
    let mut prev = vec![0f32; top];
    let mut buf = vec![Complex::new(0f32, 0f32); N_FFT];
    let mut onset = Vec::with_capacity(frames);
    let mut low = Vec::with_capacity(frames);
    for f in 0..frames {
        let start = f * HOP;
        for (i, c) in buf.iter_mut().enumerate() {
            *c = Complex::new(samples[start + i] * window[i], 0.0);
        }
        fft.process(&mut buf);
        let (mut flux, mut low_flux) = (0f64, 0f64);
        for (k, p) in prev.iter_mut().enumerate() {
            let mag = (1.0 + 100.0 * buf[k].norm()).ln();
            let rise = (mag - *p).max(0.0) as f64;
            if f > 0 {
                flux += rise;
                if k < low_top {
                    low_flux += rise;
                }
            }
            *p = mag;
        }
        onset.push(flux / top as f64);
        low.push(low_flux / low_top as f64);
    }
    (onset, low)
}

/// The tempo in BPM, how sure it is (0 to 1) and the beat period in hops.
fn tempo(onset: &[f64], fps: f64) -> (Option<f64>, f64, Option<f64>) {
    let n = onset.len();
    let min_lag = (fps * 60.0 / 220.0).floor().max(1.0) as usize;
    let max_lag = (fps * 60.0 / 40.0).ceil() as usize;
    if n < max_lag * 2 {
        return (None, 0.0, None);
    }
    let mean = onset.iter().sum::<f64>() / n as f64;
    let x: Vec<f64> = onset.iter().map(|v| v - mean).collect();
    let ac = |lag: usize| -> f64 {
        x[..n - lag]
            .iter()
            .zip(&x[lag..])
            .map(|(a, b)| a * b)
            .sum::<f64>()
            / (n - lag) as f64
    };
    let zero = ac(0);
    if zero <= 1e-12 {
        return (None, 0.0, None);
    }
    let values: Vec<f64> = (min_lag..=max_lag + 1).map(ac).collect();
    let weight = |lag: f64| {
        let bpm = 60.0 * fps / lag;
        (-0.5 * (bpm / 120.0).log2().powi(2)).exp()
    };
    let (mut best, mut best_score) = (min_lag, f64::MIN);
    for lag in min_lag..=max_lag {
        let score = values[lag - min_lag] * weight(lag as f64);
        if score > best_score {
            best = lag;
            best_score = score;
        }
    }
    // A fractional period from the peak's neighbours.
    let mut period = best as f64;
    if best > min_lag {
        let (a, b, c) = (
            values[best - 1 - min_lag],
            values[best - min_lag],
            values[best + 1 - min_lag],
        );
        let d = a - 2.0 * b + c;
        if d.abs() > 1e-12 {
            period += (0.5 * (a - c) / d).clamp(-0.5, 0.5);
        }
    }
    let confidence = (values[best - min_lag] / zero * 2.0).clamp(0.0, 1.0);
    if confidence < 0.05 {
        return (None, confidence, None);
    }
    (Some(60.0 * fps / period), confidence, Some(period))
}

/// Beat frames by dynamic programming: each beat on a strong onset, about
/// `period` after the one before.
fn track(onset: &[f64], period: f64) -> Vec<usize> {
    let n = onset.len();
    let sd = {
        let mean = onset.iter().sum::<f64>() / n as f64;
        (onset.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / n as f64)
            .sqrt()
            .max(1e-9)
    };
    let half = period.round() as isize;
    let local: Vec<f64> = (0..n as isize)
        .map(|t| {
            (-half..=half)
                .filter_map(|k| {
                    let i = t + k;
                    (i >= 0 && (i as usize) < n).then(|| {
                        let g = (-0.5 * (k as f64 * 32.0 / period).powi(2)).exp();
                        onset[i as usize] / sd * g
                    })
                })
                .sum()
        })
        .collect();
    let mut cum = vec![0f64; n];
    let mut back = vec![usize::MAX; n];
    let (near, far) = (
        (period / 2.0).round() as usize,
        (period * 2.0).round() as usize,
    );
    for t in 0..n {
        let mut best = f64::MIN;
        let mut from = usize::MAX;
        if t >= near {
            let start = t.saturating_sub(far);
            for (prev, before) in cum.iter().enumerate().take(t - near + 1).skip(start) {
                let gap = (t - prev) as f64 / period;
                let score = before - 100.0 * gap.ln().powi(2);
                if score > best {
                    best = score;
                    from = prev;
                }
            }
        }
        if from == usize::MAX || best < 0.0 {
            cum[t] = local[t];
        } else {
            cum[t] = local[t] + best;
            back[t] = from;
        }
    }
    // The last beat: the last peak of the running score above half the
    // median peak.
    let peaks: Vec<usize> = (1..n.saturating_sub(1))
        .filter(|&t| cum[t] > cum[t - 1] && cum[t] >= cum[t + 1])
        .collect();
    let Some(last) = ({
        let mut values: Vec<f64> = peaks.iter().map(|&t| cum[t]).collect();
        values.sort_by(f64::total_cmp);
        let median = values.get(values.len() / 2).copied().unwrap_or(0.0);
        peaks
            .iter()
            .rev()
            .find(|&&t| cum[t] >= 0.5 * median)
            .copied()
    }) else {
        return Vec::new();
    };
    let mut beats = vec![last];
    let mut t = last;
    while back[t] != usize::MAX {
        t = back[t];
        beats.push(t);
    }
    beats.reverse();
    // Leave out weak beats at the very start and end (silence or a fade).
    let rms = (beats.iter().map(|&b| local[b].powi(2)).sum::<f64>() / beats.len() as f64).sqrt();
    let strong = |b: &usize| local[*b] >= 0.5 * rms;
    let first = beats.iter().position(strong).unwrap_or(0);
    let end = beats.iter().rposition(strong).map(|i| i + 1).unwrap_or(0);
    beats[first..end.max(first)].to_vec()
}

/// The first beat of each bar: of the `BEATS_PER_BAR` ways to group the
/// beats, the one whose first beats hit hardest in the lows.
fn downbeats(beats: &[usize], onset: &[f64], low: &[f64]) -> Vec<usize> {
    if beats.len() < BEATS_PER_BAR * 2 {
        return Vec::new();
    }
    let norm = |v: &[f64]| {
        let m = v.iter().copied().fold(0.0, f64::max).max(1e-9);
        v.iter().map(|x| x / m).collect::<Vec<_>>()
    };
    let (onset, low) = (norm(onset), norm(low));
    let peak = |v: &[f64], f: usize| {
        v[f.saturating_sub(2)..(f + 3).min(v.len())]
            .iter()
            .copied()
            .fold(0.0, f64::max)
    };
    let phase = (0..BEATS_PER_BAR)
        .map(|k| {
            let hits: Vec<f64> = beats
                .iter()
                .skip(k)
                .step_by(BEATS_PER_BAR)
                .map(|&b| peak(&low, b) + 0.5 * peak(&onset, b))
                .collect();
            (k, hits.iter().sum::<f64>() / hits.len().max(1) as f64)
        })
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(k, _)| k)
        .unwrap_or(0);
    beats
        .iter()
        .skip(phase)
        .step_by(BEATS_PER_BAR)
        .copied()
        .collect()
}

/// Loudness per slot (`ENERGY_PER_SECOND`), 0 to 100: 100 at its loud
/// parts, 0 at 40 dB below them, smoothed over 1.5 s.
fn energy_line(samples: &[f32], rate: u32) -> Vec<u8> {
    let per = (rate / ENERGY_PER_SECOND) as usize;
    let db: Vec<f64> = samples
        .chunks(per)
        .map(|c| {
            let ms = c.iter().map(|s| (*s as f64).powi(2)).sum::<f64>() / c.len() as f64;
            10.0 * (ms + 1e-12).log10()
        })
        .collect();
    let top = percentile(&db, 0.95);
    let scaled: Vec<f64> = db
        .iter()
        .map(|d| ((d - (top - 40.0)) / 40.0 * 100.0).clamp(0.0, 100.0))
        .collect();
    smooth(&scaled, 1).iter().map(|v| v.round() as u8).collect()
}

/// How busy each slot is, 0 to 100 (100 at its busiest), smoothed over 2.5 s.
fn activity_line(onset: &[f64], fps: f64, slots: usize) -> Vec<u8> {
    let per = fps / ENERGY_PER_SECOND as f64;
    let raw: Vec<f64> = (0..slots)
        .map(|i| {
            let a = (i as f64 * per) as usize;
            let b = (((i + 1) as f64 * per) as usize).min(onset.len());
            if a >= b {
                0.0
            } else {
                onset[a..b].iter().sum::<f64>() / (b - a) as f64
            }
        })
        .collect();
    let top = percentile(&raw, 0.95).max(1e-9);
    let scaled: Vec<f64> = raw.iter().map(|v| (v / top * 100.0).min(100.0)).collect();
    smooth(&scaled, 2).iter().map(|v| v.round() as u8).collect()
}

/// Sections split where the intensity before and after a candidate time
/// (a bar line) differs most, at least 6 s apart.
fn sections(intensity: &[f64], candidates: &[f64], duration: f64) -> Vec<Section> {
    const WINDOW: f64 = 8.0;
    const GAP: f64 = 6.0;
    let per = ENERGY_PER_SECOND as f64;
    let mean = |from: f64, to: f64| {
        let a = ((from.max(0.0)) * per) as usize;
        let b = ((to * per) as usize).min(intensity.len());
        if a >= b {
            None
        } else {
            Some(intensity[a..b].iter().sum::<f64>() / (b - a) as f64)
        }
    };
    let mut scored: Vec<(f64, f64)> = candidates
        .iter()
        .filter(|&&c| c > 3.0 && c < duration - 3.0)
        .filter_map(|&c| {
            let before = mean(c - WINDOW, c)?;
            let after = mean(c, c + WINDOW)?;
            Some((c, (after - before).abs()))
        })
        .filter(|(_, n)| *n >= RISE * 0.75)
        .collect();
    scored.sort_by(|a, b| b.1.total_cmp(&a.1));
    let mut cuts: Vec<f64> = Vec::new();
    for (c, _) in scored {
        if cuts.len() >= 15 {
            break;
        }
        if cuts.iter().all(|k| (k - c).abs() >= GAP) {
            cuts.push(c);
        }
    }
    cuts.sort_by(f64::total_cmp);
    let mut edges = vec![0.0];
    edges.extend(cuts);
    edges.push(duration);
    let mut out: Vec<Section> = edges
        .windows(2)
        .filter_map(|w| {
            let v = mean(w[0], w[1])?;
            Some(Section {
                from: round3(w[0]),
                to: round3(w[1]),
                intensity: v.round() as u8,
                level: String::new(),
            })
        })
        .collect();
    let top = out.iter().map(|s| s.intensity).max().unwrap_or(0) as f64;
    for s in &mut out {
        let v = s.intensity as f64;
        s.level = if v >= 0.75 * top {
            "full"
        } else if v >= 0.45 * top {
            "medium"
        } else {
            "quiet"
        }
        .into();
    }
    out
}

fn changes(sections: &[Section]) -> (Vec<Change>, Vec<Change>) {
    let mut rises = Vec::new();
    let mut drops = Vec::new();
    for w in sections.windows(2) {
        let (a, b) = (w[0].intensity, w[1].intensity);
        let change = Change {
            at: w[1].from,
            before: a,
            after: b,
        };
        if b as f64 - a as f64 >= RISE {
            rises.push(change);
        } else if a as f64 - b as f64 >= RISE {
            drops.push(change);
        }
    }
    (rises, drops)
}

fn smooth(v: &[f64], radius: usize) -> Vec<f64> {
    (0..v.len())
        .map(|i| {
            let a = i.saturating_sub(radius);
            let b = (i + radius + 1).min(v.len());
            v[a..b].iter().sum::<f64>() / (b - a) as f64
        })
        .collect()
}

fn percentile(v: &[f64], p: f64) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    let mut s = v.to_vec();
    s.sort_by(f64::total_cmp);
    s[((s.len() - 1) as f64 * p).round() as usize]
}

fn round3(x: f64) -> f64 {
    (x * 1000.0).round() / 1000.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clicks(out: &mut [f32], rate: u32, from: f64, to: f64, every: f64, level: f32) {
        let mut t = from;
        while t < to {
            let start = (t * rate as f64) as usize;
            for i in 0..(0.03 * rate as f64) as usize {
                if let Some(s) = out.get_mut(start + i) {
                    let x = i as f32 / rate as f32;
                    *s += level * (2.0 * std::f32::consts::PI * 880.0 * x).sin() * (1.0 - x / 0.03);
                }
            }
            t += every;
        }
    }

    fn song(seconds: f64) -> Vec<f32> {
        vec![0f32; (seconds * RATE as f64) as usize]
    }

    #[test]
    fn a_steady_click_track_has_its_tempo_and_beats() {
        let mut s = song(20.0);
        clicks(&mut s, RATE, 0.25, 20.0, 0.5, 0.8);
        let m = analyze(&s, RATE);
        let tempo = m.tempo.unwrap();
        assert!((tempo - 120.0).abs() < 2.0, "{tempo}");
        assert!(m.beats.len() >= 34, "{:?}", m.beats);
        for w in m.beats.windows(2) {
            assert!((w[1] - w[0] - 0.5).abs() < 0.05, "{:?}", m.beats);
        }
        for b in &m.beats {
            let off = (b - 0.25).rem_euclid(0.5);
            assert!(off < 0.06 || off > 0.44, "{b}");
        }
        // A bar is 4 beats: 2 s at 120 BPM.
        assert!(m.downbeats.len() >= 8);
        for w in m.downbeats.windows(2) {
            assert!((w[1] - w[0] - 2.0).abs() < 0.1, "{:?}", m.downbeats);
        }
    }

    #[test]
    fn a_song_that_starts_quiet_takes_off_where_it_gets_big() {
        let mut s = song(32.0);
        clicks(&mut s, RATE, 0.0, 16.0, 0.5, 0.05);
        clicks(&mut s, RATE, 16.0, 32.0, 0.25, 0.9);
        let m = analyze(&s, RATE);
        let at = m.takes_off.unwrap();
        assert!((at - 16.0).abs() <= 1.0, "{at} {:?}", m.sections);
        assert_eq!(m.sections.first().unwrap().level, "quiet");
        assert_eq!(m.sections.last().unwrap().level, "full");
        assert!(m.energy[4] < 40 && m.energy[50] > 90, "{:?}", m.energy);
    }

    #[test]
    fn silence_has_no_tempo_and_never_takes_off() {
        let m = analyze(&song(10.0), RATE);
        assert_eq!(m.tempo, None);
        assert!(m.beats.is_empty());
        assert_eq!(m.takes_off, None);
    }
}

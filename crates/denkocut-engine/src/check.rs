// SPDX-License-Identifier: AGPL-3.0-only

use std::path::Path;

use serde::Serialize;

use crate::captions::Cue;
use crate::error::Result;
use crate::model::TimelineSegment;
use crate::probe;
use crate::render::target_lufs;
use crate::tools::Tools;
use crate::util::{clock, command, round3, run_ffmpeg_progress, FFMPEG_PROGRESS};

#[derive(Debug, Clone, Serialize)]
pub struct CheckItem {
    pub name: String,
    pub passed: bool,
    /// "error" (blocks shipping) or "warning" (worth a look).
    pub severity: String,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct CheckReport {
    pub file: String,
    /// True when no error-level check failed.
    pub passed: bool,
    pub duration: f64,
    pub integrated_lufs: Option<f64>,
    pub true_peak_dbtp: Option<f64>,
    pub checks: Vec<CheckItem>,
}

#[derive(Debug, Default, PartialEq)]
pub(crate) struct LogFacts {
    pub lufs: Option<f64>,
    pub peak: Option<f64>,
    pub black: Vec<(f64, f64)>,
    pub frozen: Vec<(f64, f64)>,
}

pub(crate) fn number_after(line: &str, key: &str) -> Option<f64> {
    let pos = line.find(key)?;
    line[pos + key.len()..]
        .split_whitespace()
        .next()?
        .parse()
        .ok()
}

pub(crate) fn parse_log(log: &str) -> LogFacts {
    let mut facts = LogFacts::default();
    let mut freeze_start: Option<f64> = None;
    for line in log.lines() {
        let t = line.trim();
        if t.starts_with("I:") && t.ends_with("LUFS") {
            facts.lufs = number_after(t, "I:");
        } else if t.starts_with("Peak:") && t.ends_with("dBFS") {
            facts.peak = number_after(t, "Peak:");
        }
        if line.contains("black_start:") {
            if let (Some(s), Some(e)) = (
                number_after(line, "black_start:"),
                number_after(line, "black_end:"),
            ) {
                facts.black.push((s, e));
            }
        }
        if line.contains("freeze_start:") {
            freeze_start = number_after(line, "freeze_start:");
        } else if line.contains("freeze_end:") {
            if let (Some(s), Some(e)) = (freeze_start.take(), number_after(line, "freeze_end:")) {
                facts.frozen.push((s, e));
            }
        }
    }
    facts
}

fn item(name: &str, passed: bool, severity: &str, detail: String) -> CheckItem {
    CheckItem {
        name: name.into(),
        passed,
        severity: severity.into(),
        detail,
    }
}

impl CheckReport {
    /// Keeps `passed` true only while no error-level check fails.
    pub fn add(&mut self, items: Vec<CheckItem>) {
        self.checks.extend(items);
        self.passed = self
            .checks
            .iter()
            .all(|c| c.passed || c.severity != "error");
    }
}

/// Every cut of the main video lands on the output frame grid, so picture
/// and sound cut on the same frame. Checked on the timeline the render
/// used (times are kept to the millisecond).
pub fn cut_points(segs: &[TimelineSegment], fps: u32) -> CheckItem {
    let f = fps as f64;
    let off_grid: Vec<String> = segs
        .iter()
        .flat_map(|s| [s.out_start, s.out_end])
        .filter(|t| (t * f - (t * f).round()).abs() / f > 0.001)
        .map(clock)
        .collect();
    let detail = if off_grid.is_empty() {
        format!(
            "All {} cut points are on the {fps} fps frame grid.",
            segs.len().saturating_sub(1)
        )
    } else {
        format!(
            "Cut points off the {fps} fps frame grid at {}",
            off_grid.join(", ")
        )
    };
    item("cut_points", off_grid.is_empty(), "error", detail)
}

/// `word_starts` are the kept words' start times on the rendered timeline.
pub fn caption_timing(cues: &[Cue], word_starts: &[f64], duration: f64) -> CheckItem {
    let mut problems = Vec::new();
    for c in cues {
        let off = word_starts
            .iter()
            .map(|w| (w - c.start).abs())
            .fold(f64::INFINITY, f64::min);
        if off > 0.1 {
            problems.push(format!(
                "the caption at {} is {:.0} ms from its word",
                clock(c.start),
                off * 1000.0
            ));
        }
        if c.end > duration + 0.001 {
            problems.push(format!(
                "the caption at {} runs past the end",
                clock(c.start)
            ));
        }
    }
    let detail = if problems.is_empty() {
        format!(
            "All {} captions start within 100 ms of their words and end with the video.",
            cues.len()
        )
    } else {
        format!("Caption timing is off: {}", problems.join("; "))
    };
    item("caption_timing", problems.is_empty(), "error", detail)
}

/// Run the checks on a file, allowing a still picture inside `stills` and
/// black inside `blacks` (a picture blanked on purpose, a dip to black),
/// which are choices, not faults.
#[allow(clippy::too_many_arguments)]
pub fn check(
    tools: &Tools,
    file: &Path,
    expected_duration: Option<f64>,
    expected_fps: Option<u32>,
    segments: usize,
    stills: &[(f64, f64)],
    blacks: &[(f64, f64)],
    progress: &dyn Fn(&str),
) -> Result<CheckReport> {
    let inside = |windows: &[(f64, f64)], s: f64, e: f64| {
        windows.iter().any(|(a, b)| s >= a - 0.25 && e <= b + 0.25)
    };
    let ffmpeg = tools.ffmpeg()?;
    let info = probe::probe(tools, file)?;

    let mut graph = Vec::new();
    let mut maps = Vec::new();
    if info.has_video {
        // Black is under 6% luma: pure blue is about 7% in BT.709, so a blue
        // slide isn't taken for black.
        graph.push("[0:v:0]blackdetect=d=0.5:pix_th=0.06,freezedetect=n=-60dB:d=2[v]".to_string());
        maps.extend(["-map".to_string(), "[v]".to_string()]);
    }
    if info.has_audio {
        // A mono file plays on both speakers, so it's measured as dual mono:
        // as loud as it sounds (EBU R128), the way the render normalized it.
        let dual = if info.channels == Some(1) {
            ":dualmono=true"
        } else {
            ""
        };
        graph.push(format!("[0:a:0]ebur128=peak=true{dual}[a]"));
        maps.extend(["-map".to_string(), "[a]".to_string()]);
    }
    let facts = if graph.is_empty() {
        LogFacts::default()
    } else {
        let out = run_ffmpeg_progress(
            command(ffmpeg)
                .args(FFMPEG_PROGRESS)
                .args(["-hide_banner", "-nostdin", "-i"])
                .arg(file)
                .args(["-filter_complex", &graph.join(";")])
                .args(&maps)
                .args(["-f", "null", "-"]),
            "ffmpeg (quality checks)",
            info.duration,
            "Running quality checks",
            progress,
        )?;
        parse_log(&String::from_utf8_lossy(&out.stderr))
    };

    let mut checks = Vec::new();
    if let (Some(expected), true) = (expected_fps, info.has_video) {
        let rate = info.fps.unwrap_or(0.0);
        checks.push(item(
            "frame_rate",
            (rate - f64::from(expected)).abs() < 0.01,
            "error",
            format!("{rate:.3} fps rendered, {expected} fps planned"),
        ));
    }
    if let Some(expected) = expected_duration {
        let tolerance = 0.1 + 0.01 * segments as f64;
        let diff = (info.duration - expected).abs();
        checks.push(item(
            "duration",
            diff <= tolerance,
            "error",
            format!(
                "{:.2} s rendered, {:.2} s planned (difference {:.2} s)",
                info.duration, expected, diff
            ),
        ));
    }
    if info.has_audio {
        // Sound on its own is levelled for podcasts, quieter than video.
        let (target, for_what) = if info.has_video {
            (target_lufs(false), "social video")
        } else {
            (target_lufs(true), "sound on its own")
        };
        match facts.lufs {
            Some(l) => checks.push(item(
                "loudness",
                (l - target).abs() <= 1.0,
                "error",
                format!("{l:.1} LUFS (target {target:.0} ±1 for {for_what})"),
            )),
            None => checks.push(item(
                "loudness",
                false,
                "warning",
                "Could not measure loudness.".into(),
            )),
        }
        if let Some(p) = facts.peak {
            checks.push(item(
                "true_peak",
                p <= -1.0,
                "warning",
                format!("{p:.1} dBTP (should stay at or below -1)"),
            ));
        }
    } else {
        checks.push(item(
            "audio",
            false,
            "error",
            "The file has no audio track.".into(),
        ));
    }
    if info.has_video {
        let black: Vec<String> = facts
            .black
            .iter()
            .filter(|(s, e)| !inside(blacks, *s, *e))
            .map(|(s, e)| format!("{s:.1}–{e:.1} s"))
            .collect();
        checks.push(item(
            "black_frames",
            black.is_empty(),
            "error",
            if black.is_empty() {
                "No black frames.".into()
            } else {
                format!("Black frames at {}", black.join(", "))
            },
        ));
        let frozen: Vec<String> = facts
            .frozen
            .iter()
            .filter(|(s, e)| !inside(stills, *s, *e) && !inside(blacks, *s, *e))
            .map(|(s, e)| format!("{s:.1}–{e:.1} s"))
            .collect();
        checks.push(item(
            "frozen_video",
            frozen.is_empty(),
            "warning",
            if frozen.is_empty() {
                "No frozen video.".into()
            } else {
                format!(
                    "The picture doesn't change at {} (fine for slides or screen recordings)",
                    frozen.join(", ")
                )
            },
        ));
    }

    let passed = checks.iter().all(|c| c.passed || c.severity != "error");
    Ok(CheckReport {
        file: file.display().to_string(),
        passed,
        duration: round3(info.duration),
        integrated_lufs: facts.lufs,
        true_peak_dbtp: facts.peak,
        checks,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seg(out_start: f64, out_end: f64) -> TimelineSegment {
        TimelineSegment {
            media_id: "m1".into(),
            src_start: out_start,
            src_end: out_end,
            out_start,
            out_end,
            speed: 1.0,
            freeze: false,
        }
    }

    #[test]
    fn cut_points_must_sit_on_the_frame_grid() {
        let on = [seg(0.0, 1.0), seg(1.0, 2.033)];
        assert!(cut_points(&on, 30).passed);
        let off = [seg(0.0, 1.01), seg(1.01, 2.0)];
        let item = cut_points(&off, 30);
        assert!(!item.passed);
        assert_eq!(item.severity, "error");
        assert!(item.detail.contains("0:01.01"), "{}", item.detail);
    }

    #[test]
    fn captions_must_start_on_a_word_and_end_with_the_video() {
        let cue = |start: f64, end: f64| Cue {
            start,
            end,
            text: "hi".into(),
            ..Cue::default()
        };
        let words = [0.5, 1.2, 3.0];
        assert!(caption_timing(&[cue(0.5, 1.1), cue(1.25, 2.0)], &words, 4.0).passed);
        let late = caption_timing(&[cue(0.5, 1.1), cue(1.4, 2.0)], &words, 4.0);
        assert!(!late.passed);
        assert!(late.detail.contains("0:01.40"), "{}", late.detail);
        let long = caption_timing(&[cue(3.0, 4.5)], &words, 4.0);
        assert!(!long.passed);
        assert!(long.detail.contains("past the end"), "{}", long.detail);
    }

    #[test]
    fn parses_ebur128_blackdetect_and_freezedetect() {
        let log = "\
[Parsed_ebur128_0 @ 0x1] t: 1.0 TARGET:-23 LUFS M: -20.0 S:-120.7 I: -20.0 LUFS LRA: 0.0 LU\n\
[blackdetect @ 0x2] black_start:0 black_end:1.2 black_duration:1.2\n\
[freezedetect @ 0x3] lavfi.freezedetect.freeze_start: 5.5\n\
[freezedetect @ 0x3] lavfi.freezedetect.freeze_duration: 2.5\n\
[freezedetect @ 0x3] lavfi.freezedetect.freeze_end: 8\n\
[Parsed_ebur128_0 @ 0x1] Summary:\n\
\n\
  Integrated loudness:\n\
    I:         -14.2 LUFS\n\
    Threshold: -24.5 LUFS\n\
\n\
  True peak:\n\
    Peak:       -1.6 dBFS\n";
        let f = parse_log(log);
        assert_eq!(f.lufs, Some(-14.2));
        assert_eq!(f.peak, Some(-1.6));
        assert_eq!(f.black, vec![(0.0, 1.2)]);
        assert_eq!(f.frozen, vec![(5.5, 8.0)]);
    }
}

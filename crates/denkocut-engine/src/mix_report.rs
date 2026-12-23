//! What the finished mix measures like, for agents, which can't hear it:
//! the voice, the bed and the mix, each metered every 0.1 s while the
//! loudness is measured (render.rs).

use serde::{Deserialize, Serialize};

/// Seconds between meter readings, and the window each covers.
const STEP: f64 = 0.1;
const WINDOW: f64 = 0.4;
/// Readings at or under this are silence (the meter's absolute gate).
const SILENT: f64 = -70.0;
/// A line of words this far (dB) under the talk is hard to follow.
const QUIET: f64 = 6.0;
/// Music less than this far (dB) under the voice while words play
/// competes with them (sound-taste's review).
const UNDER_VOICE: f64 = 15.0;
/// A stretch without words louder than the talk by more than this (LU).
const OVER_TALK: f64 = 1.0;
/// A drop this far (dB) under the room is a hole.
const HOLE: f64 = 15.0;
/// The room stepping this far (dB) at a cut is heard.
const STEP_DB: f64 = 6.0;
/// Lines and stretches shorter than this (seconds) aren't judged.
const SHORTEST: f64 = 1.0;
/// Seconds either side of a cut where its room is measured.
const AROUND_CUT: f64 = 2.0;

/// Something in the mix worth a listen, with where it is (seconds of the
/// finished video) and how far off it measures.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MixFlag {
    /// `quiet_words`, `music_close`, `loud_stretch`, `hole` or `jump_at_cut`.
    pub kind: String,
    pub from: f64,
    pub to: f64,
    /// dB: how far under the talk (quiet_words), how far the music sits
    /// under the voice (music_close), how far over the talk (loud_stretch),
    /// how far under the room (hole), or how far the room steps (jump_at_cut).
    pub db: f64,
}

/// One meter's readings: `[i]` covers the 0.4 s up to i/10 s.
pub type Meter = Vec<f64>;

/// The meter FFmpeg's `ametadata` printed (`pts_time:` then
/// `lavfi.r128.M=`), as readings by time. A reading is placed at the end
/// of its 0.1 s frame; a frame FFmpeg skipped takes the reading before.
/// Silence reads -120.
pub fn parse_meter(text: &str) -> Meter {
    let mut out: Meter = Vec::new();
    let mut at: Option<f64> = None;
    for line in text.lines() {
        if let Some(t) = line.split("pts_time:").nth(1) {
            at = t.trim().parse().ok();
        } else if let (Some(t), Some(m)) = (at, line.trim().strip_prefix("lavfi.r128.M=")) {
            // FFmpeg prints `nan` and `-inf` for silence.
            let m = m
                .parse::<f64>()
                .ok()
                .filter(|m| m.is_finite())
                .unwrap_or(-120.0);
            let slot = (t / STEP).round() as usize + 1;
            while out.len() < slot {
                out.push(out.last().copied().unwrap_or(m));
            }
            if out.len() == slot {
                out.push(m);
            }
        }
    }
    out
}

/// Integrated loudness (LUFS) of meter readings, gated as EBU R128 gates
/// them: readings are its 0.4 s blocks, overlapping by 75 %. None when
/// all are silence.
pub fn integrated(readings: &[f64]) -> Option<f64> {
    let mean = |v: &[f64]| {
        let power: f64 = v.iter().map(|l| 10f64.powf((l + 0.691) / 10.0)).sum();
        -0.691 + 10.0 * (power / v.len() as f64).log10()
    };
    let loud: Vec<f64> = readings.iter().copied().filter(|l| *l > SILENT).collect();
    if loud.is_empty() {
        return None;
    }
    let gate = mean(&loud) - 10.0;
    let kept: Vec<f64> = loud.into_iter().filter(|l| *l > gate).collect();
    (!kept.is_empty()).then(|| mean(&kept))
}

/// Indexes of the readings whose window lies wholly inside `a..b`.
fn inside(meter: &[f64], a: f64, b: f64) -> std::ops::Range<usize> {
    let to = ((b / STEP + 1e-6).floor() as usize + 1).min(meter.len());
    // A placed sound's meter stops when the sound does, so a later span starts past its end.
    let from = (((a + WINDOW) / STEP - 1e-6).ceil().max(0.0) as usize).min(to);
    from..to
}

fn touches(spans: &[(f64, f64)], i: usize) -> bool {
    let (a, b) = (i as f64 * STEP - WINDOW, i as f64 * STEP);
    spans.iter().any(|(x, y)| a < *y && b > *x)
}

fn median(mut v: Vec<f64>) -> Option<f64> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(f64::total_cmp);
    Some(v[v.len() / 2])
}

fn median_in(meter: &[f64], a: f64, b: f64) -> Option<f64> {
    median(meter[inside(meter, a, b)].to_vec())
}

fn tenth(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}

/// The talk's loudness: the mix only where words play (`speech`), gated.
pub fn talk(mix: &[f64], speech: &[(f64, f64)]) -> Option<f64> {
    let blocks: Vec<f64> = speech
        .iter()
        .flat_map(|(a, b)| mix[inside(mix, *a, *b)].to_vec())
        .collect();
    integrated(&blocks)
}

pub struct Stems<'a> {
    pub mix: &'a [f64],
    pub voice: &'a [f64],
    /// None when nothing is placed on a sound track.
    pub bed: Option<&'a [f64]>,
}

/// What a listener would notice in the mix, in time order. `speech` is
/// where words play, `cuts` the main video's real cuts and `end` where it
/// ends (seconds of the finished video).
pub fn flags(stems: &Stems, speech: &[(f64, f64)], cuts: &[f64], end: f64) -> Vec<MixFlag> {
    let mut out = Vec::new();
    let lines: Vec<(f64, f64)> = speech
        .iter()
        .copied()
        .filter(|(a, b)| b - a >= SHORTEST)
        .collect();
    let voice_talk = talk(stems.voice, speech);

    if let Some(talk) = voice_talk {
        for &(a, b) in &lines {
            if let Some(level) = median_in(stems.voice, a, b) {
                if talk - level > QUIET {
                    out.push(flag("quiet_words", a, b, talk - level));
                }
            }
        }
    }

    if let Some(bed) = stems.bed {
        for &(a, b) in &lines {
            if let (Some(v), Some(m)) = (median_in(stems.voice, a, b), median_in(bed, a, b)) {
                if m > SILENT && v - m < UNDER_VOICE {
                    out.push(flag("music_close", a, b, v - m));
                }
            }
        }
    }

    if let Some(talk) = talk(stems.mix, speech) {
        let mut from = 0.0;
        let mut quiet: Vec<(f64, f64)> = Vec::new();
        for &(a, b) in speech {
            quiet.push((from, a));
            from = b;
        }
        quiet.push((from, end));
        for (a, b) in quiet.into_iter().filter(|(a, b)| b - a >= SHORTEST) {
            if let Some(level) = median_in(stems.mix, a, b) {
                if level - talk > OVER_TALK {
                    out.push(flag("loud_stretch", a, b, level - talk));
                }
            }
        }
    }

    // The mix dropping far under the room, inside the main video. The room
    // is the main video's own sound between words (music over a pause
    // isn't room, and still fills a hole); a recording whose pauses are
    // silent (a noise gate, a generated voice) has none, so there's nothing
    // to drop out of. The first and last readings, which the meter fills
    // in, are left out.
    let first = (WINDOW / STEP) as usize;
    let last = ((end - STEP) / STEP).floor().max(0.0) as usize;
    let room = median(
        (first..stems.voice.len().min(last + 1))
            .filter(|i| !touches(speech, *i))
            .map(|i| stems.voice[i])
            .collect(),
    )
    .filter(|r| *r > SILENT);
    let low = |l: f64| room.is_some_and(|r| r - l > HOLE);
    let mut start: Option<usize> = None;
    for i in first..=last {
        if i < last && i < stems.mix.len() && low(stems.mix[i]) {
            start.get_or_insert(i);
            continue;
        }
        // Three readings in a row or more: 0.6 s of the drop.
        if let Some(s) = start.take().filter(|s| i - s >= 3) {
            let level = median(stems.mix[s..i].to_vec())
                .unwrap_or(SILENT)
                .max(SILENT);
            let a = (s as f64 * STEP - WINDOW).max(0.0);
            out.push(flag(
                "hole",
                a,
                (i - 1) as f64 * STEP,
                room.map_or(0.0, |r| r - level),
            ));
        }
    }

    // The room stepping up or down at a cut: the voice's level between
    // words just before and just after it.
    for &c in cuts {
        let side = |a: f64, b: f64| {
            let between: Vec<f64> = inside(stems.voice, a, b)
                .filter(|i| !touches(speech, *i))
                .map(|i| stems.voice[i])
                .collect();
            (between.len() >= 2).then(|| median(between)).flatten()
        };
        if let (Some(before), Some(after)) = (side(c - AROUND_CUT, c), side(c, c + AROUND_CUT)) {
            if before > SILENT && after > SILENT && (after - before).abs() > STEP_DB {
                out.push(flag("jump_at_cut", c, c, (after - before).abs()));
            }
        }
    }

    out.sort_by(|x, y| x.from.total_cmp(&y.from));
    out
}

fn flag(kind: &str, from: f64, to: f64, db: f64) -> MixFlag {
    MixFlag {
        kind: kind.into(),
        from: tenth(from),
        to: tenth(to),
        db: tenth(db),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A meter `seconds` long at `level`, with `spans` set to their own levels.
    fn meter(seconds: f64, level: f64, spans: &[(f64, f64, f64)]) -> Meter {
        let n = (seconds / STEP).round() as usize + 1;
        (0..n)
            .map(|i| {
                let t = i as f64 * STEP;
                spans
                    .iter()
                    .find(|(a, b, _)| t - WINDOW >= *a - 1e-9 && t <= *b + 1e-9)
                    .map_or(level, |s| s.2)
            })
            .collect()
    }

    #[test]
    fn reads_ffmpegs_meter_by_time() {
        let text = "frame:0    pts:0       pts_time:0\nlavfi.r128.M=-120.691\n\
                    frame:1    pts:4800    pts_time:0.1\nlavfi.r128.M=-30.5\n\
                    frame:2    pts:14400   pts_time:0.3\nlavfi.r128.M=-20\n\
                    frame:3    pts:19200   pts_time:0.4\nlavfi.r128.M=nan\n";
        assert_eq!(
            parse_meter(text),
            vec![-120.691, -120.691, -30.5, -30.5, -20.0, -120.0]
        );
    }

    #[test]
    fn integrated_loudness_is_gated_like_r128() {
        assert_eq!(integrated(&[-80.0, -90.0]), None);
        let steady = integrated(&[-20.0; 30]).unwrap();
        assert!((steady + 20.0).abs() < 1e-9);
        let gated = integrated(&[[-20.0; 30].as_slice(), &[-45.0; 30]].concat()).unwrap();
        assert!((gated + 20.0).abs() < 1e-9);
    }

    #[test]
    fn a_clean_talk_has_no_flags() {
        let speech = [(1.0, 5.0), (6.0, 10.0)];
        let voice = meter(11.0, -50.0, &[(1.0, 5.0, -20.0), (6.0, 10.0, -20.0)]);
        let stems = Stems {
            mix: &voice,
            voice: &voice,
            bed: None,
        };
        assert_eq!(flags(&stems, &speech, &[5.5], 11.0), vec![]);
    }

    #[test]
    fn a_quiet_line_loud_music_and_a_loud_intro_are_flagged() {
        // A loud song alone for 3 s, then talk; the second line is 12 dB down,
        // with the music 6 dB under it.
        let speech = [(3.0, 7.0), (8.0, 12.0)];
        let voice = meter(13.0, -50.0, &[(3.0, 7.0, -20.0), (8.0, 12.0, -32.0)]);
        let bed = meter(13.0, -38.0, &[(0.0, 3.0, -12.0)]);
        let mix = meter(
            13.0,
            -38.0,
            &[(0.0, 3.0, -12.0), (3.0, 7.0, -20.0), (8.0, 12.0, -31.0)],
        );
        let stems = Stems {
            mix: &mix,
            voice: &voice,
            bed: Some(&bed),
        };
        let found = flags(&stems, &speech, &[], 13.0);
        let kinds: Vec<&str> = found.iter().map(|f| f.kind.as_str()).collect();
        assert_eq!(kinds, ["loud_stretch", "quiet_words", "music_close"]);
    }

    #[test]
    fn a_drop_to_silence_and_a_step_in_the_room_are_flagged() {
        let speech = [(1.0, 3.0), (6.0, 8.0), (11.0, 13.0)];
        // Silence from 3.5 to 5.5; the room after the cut at 9.5 is 10 dB up.
        let voice = meter(
            14.0,
            -50.0,
            &[
                (1.0, 3.0, -20.0),
                (3.5, 5.5, -120.0),
                (6.0, 8.0, -20.0),
                (9.5, 11.0, -40.0),
                (11.0, 13.0, -20.0),
            ],
        );
        let stems = Stems {
            mix: &voice,
            voice: &voice,
            bed: None,
        };
        let found = flags(&stems, &speech, &[9.5], 14.0);
        let kinds: Vec<&str> = found.iter().map(|f| f.kind.as_str()).collect();
        assert_eq!(kinds, ["hole", "jump_at_cut"]);
        assert!(found[0].from >= 3.4 && found[0].to <= 5.6, "{found:?}");
        assert_eq!(found[1].db, 10.0);
    }

    #[test]
    fn a_sound_that_ends_before_the_talk_does_is_no_flag() {
        let speech = [(3.0, 5.0), (6.0, 10.0)];
        let voice = meter(11.0, -50.0, &[(3.0, 5.0, -20.0), (6.0, 10.0, -20.0)]);
        let beep = meter(2.4, -30.0, &[]);
        let stems = Stems {
            mix: &voice,
            voice: &voice,
            bed: Some(&beep),
        };
        assert_eq!(flags(&stems, &speech, &[5.5], 11.0), vec![]);
    }
}

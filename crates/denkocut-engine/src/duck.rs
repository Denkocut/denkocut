// SPDX-License-Identifier: AGPL-3.0-only
//! Sound that dips under speech. Speech comes from the transcript, not from
//! listening to the sound, so the dip follows the words through every cut,
//! and the app's preview hears exactly what the export does. Pauses shorter
//! than `BRIDGE` stay dipped, so music doesn't pump up and down between
//! phrases.

use crate::captions::output_words;
use crate::edit::merge;
use crate::error::Result;
use crate::model::{Edit, TimelineSegment};
use crate::project::Project;
use crate::util::round3;

/// Seconds a sound takes to ease down before speech starts.
pub const LEAD: f64 = 0.3;
/// Seconds it takes to come back up after speech stops.
pub const RELEASE: f64 = 0.6;
const BRIDGE: f64 = 1.0;

/// Where the main video's words play on the output timeline, as merged
/// stretches (seconds). Empty while A1 is muted: there's nothing to dip under.
pub fn speech(project: &Project, edit: &Edit, segs: &[TimelineSegment]) -> Result<Vec<(f64, f64)>> {
    if edit.tracks.iter().any(|t| t.id == "a1" && t.muted) {
        return Ok(Vec::new());
    }
    let words: Vec<(f64, f64)> = output_words(project, edit, segs)?
        .into_iter()
        .map(|w| (w.start, w.end + BRIDGE))
        .collect();
    Ok(merge(words)
        .into_iter()
        .map(|(a, b)| (round3(a), round3(b - BRIDGE)))
        .collect())
}

/// How far into its dip a sound is at output time `t`: 0 is full volume,
/// 1 is all the way down.
pub fn depth(speech: &[(f64, f64)], t: f64) -> f64 {
    speech
        .iter()
        .map(|(a, b)| {
            let down = ((t - (a - LEAD)) / LEAD).clamp(0.0, 1.0);
            let up = ((b + RELEASE - t) / RELEASE).clamp(0.0, 1.0);
            down * up
        })
        .fold(0.0, f64::max)
}

/// The FFmpeg `volume` filter (starting with a comma) that dips a sound
/// playing from `start` to `end` on the output timeline, timed from its own
/// start. Empty when it doesn't dip or no speech falls under it.
pub fn filter(speech: &[(f64, f64)], start: f64, end: f64, duck_db: f64) -> String {
    if duck_db >= 0.0 {
        return String::new();
    }
    let terms: Vec<String> = speech
        .iter()
        .filter(|(a, b)| a - LEAD < end && b + RELEASE > start)
        .map(|(a, b)| {
            format!(
                "clip((t-{:.3})/{LEAD},0,1)*clip(({:.3}-t)/{RELEASE},0,1)",
                a - LEAD - start,
                b + RELEASE - start
            )
        })
        .collect();
    if terms.is_empty() {
        return String::new();
    }
    // Stretches are merged, so at most one is ever non-zero: their sum is
    // the depth.
    let floor = 10f64.powf(duck_db / 20.0);
    format!(
        ",volume='1-{:.4}*min(1,{})':eval=frame",
        1.0 - floor,
        terms.join("+")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sound_eases_down_before_words_and_back_up_after() {
        let speech = [(2.0, 4.0)];
        assert_eq!(depth(&speech, 0.0), 0.0);
        assert!((depth(&speech, 1.85) - 0.5).abs() < 1e-9);
        assert_eq!(depth(&speech, 3.0), 1.0);
        assert!((depth(&speech, 4.3) - 0.5).abs() < 1e-9);
        assert_eq!(depth(&speech, 5.0), 0.0);
    }

    #[test]
    fn the_filter_times_the_dip_from_the_sounds_own_start() {
        let speech = [(2.0, 4.0), (30.0, 31.0)];
        let f = filter(&speech, 1.0, 10.0, -12.0);
        // Down from 1.7 s (0.7 s into the sound), up again by 4.6 s (3.6 s).
        assert!(
            f.contains("clip((t-0.700)/0.3,0,1)*clip((3.600-t)/0.6,0,1)"),
            "{f}"
        );
        assert!(!f.contains("29.7"), "speech after it ends is left out: {f}");
        assert!(f.starts_with(",volume='1-0.7488*"), "{f}");
        assert_eq!(filter(&speech, 1.0, 10.0, 0.0), "");
        assert_eq!(filter(&speech, 10.0, 20.0, -12.0), "");
    }
}

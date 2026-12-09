// SPDX-License-Identifier: AGPL-3.0-only
//! A placed clip is stored against a moment of the main video's source
//! footage, never an output time, so it moves with its words when earlier
//! parts are cut or brought back.

use serde::Serialize;

use crate::model::{Edit, Placed, SourcePoint, TimelineSegment};
use crate::util::round3;

/// Two moments closer than this count as the same (half a millisecond).
const EPS: f64 = 0.0005;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HiddenReason {
    /// Everything from its moment to the end of that clip was cut.
    WordsCut,
    ClipLeftOut,
    PastTheEnd,
}

#[derive(Debug, Clone, Serialize)]
pub struct Resolved {
    #[serde(flatten)]
    pub placed: Placed,
    pub out_start: f64,
    /// Where it stops playing: at its own end, the next item on its track,
    /// or the end of the main video, whichever comes first.
    pub out_end: f64,
    /// Where its whole length ends, past the end of the main video if it
    /// runs on: what the timeline shows, for the person to trim.
    #[serde(skip)]
    pub full_end: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Hidden {
    pub id: String,
    pub track: String,
    pub reason: HiddenReason,
}

/// A moment that was cut lands on the next kept moment of the same clip.
pub fn out_time(segs: &[TimelineSegment], at: &SourcePoint) -> Result<f64, HiddenReason> {
    let own: Vec<&TimelineSegment> = segs.iter().filter(|s| s.media_id == at.media_id).collect();
    if own.is_empty() {
        return Err(HiddenReason::ClipLeftOut);
    }
    if let Some(s) = own
        .iter()
        .find(|s| at.time >= s.src_start - EPS && at.time < s.src_end - EPS)
    {
        return Ok(s.out_at(at.time.max(s.src_start)));
    }
    own.iter()
        .filter(|s| s.src_start >= at.time - EPS)
        .min_by(|a, b| a.src_start.total_cmp(&b.src_start))
        .map(|s| s.out_start)
        .ok_or(HiddenReason::WordsCut)
}

pub fn source_at(segs: &[TimelineSegment], t: f64) -> Option<SourcePoint> {
    let seg = segs
        .iter()
        .find(|s| t >= s.out_start - EPS && t < s.out_end - EPS)
        // In a gap: the first moment after it.
        .or_else(|| segs.iter().find(|s| s.out_start > t))
        .or_else(|| segs.last().filter(|s| t >= s.out_end - EPS))?;
    let t = t.clamp(seg.out_start, seg.out_end);
    Some(SourcePoint {
        media_id: seg.media_id.clone(),
        time: round3(seg.src_at(t).min(seg.src_end)),
    })
}

/// On one track, an item that would run into the next one ends where the
/// next begins, so two clips never overlap after cuts. One that runs past
/// the end of the main video plays only until it ends, but keeps its whole
/// length (`full_end`).
pub fn resolve(edit: &Edit, segs: &[TimelineSegment]) -> (Vec<Resolved>, Vec<Hidden>) {
    let duration = segs.last().map(|s| s.out_end).unwrap_or(0.0);
    let mut shown: Vec<Resolved> = Vec::new();
    let mut hidden: Vec<Hidden> = Vec::new();
    for p in &edit.placed {
        let start = match out_time(segs, &p.at) {
            Ok(t) => t,
            Err(reason) => {
                hidden.push(Hidden {
                    id: p.id.clone(),
                    track: p.track.clone(),
                    reason,
                });
                continue;
            }
        };
        if start >= duration - 0.04 {
            hidden.push(Hidden {
                id: p.id.clone(),
                track: p.track.clone(),
                reason: HiddenReason::PastTheEnd,
            });
            continue;
        }
        shown.push(Resolved {
            placed: p.clone(),
            out_start: round3(start),
            out_end: round3((start + p.length).min(duration)),
            full_end: round3(start + p.length),
        });
    }
    shown.sort_by(|a, b| {
        a.placed
            .track
            .cmp(&b.placed.track)
            .then(a.out_start.total_cmp(&b.out_start))
    });
    for i in 1..shown.len() {
        let (before, after) = shown.split_at_mut(i);
        let prev = &mut before[i - 1];
        let next = &after[0];
        if prev.placed.track == next.placed.track {
            prev.out_end = prev.out_end.min(next.out_start);
            prev.full_end = prev.full_end.min(next.out_start);
        }
    }
    shown.retain(|r| r.out_end - r.out_start > 0.04);
    (shown, hidden)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seg(m: &str, a: f64, b: f64, out: f64) -> TimelineSegment {
        TimelineSegment {
            media_id: m.into(),
            src_start: a,
            src_end: b,
            out_start: out,
            out_end: out + (b - a),
            speed: 1.0,
            freeze: false,
        }
    }
    fn at(m: &str, t: f64) -> SourcePoint {
        SourcePoint {
            media_id: m.into(),
            time: t,
        }
    }
    fn placed(id: &str, track: &str, a: SourcePoint, length: f64) -> Placed {
        Placed {
            id: id.into(),
            track: track.into(),
            media_id: "m9".into(),
            at: a,
            src_in: 0.0,
            length,
            gain_db: 0.0,
            fade_in: 0.0,
            fade_out: 0.0,
            duck_db: 0.0,
            speed: 1.0,
            transform: Default::default(),
            keyframes: Vec::new(),
            playback: Default::default(),
            grade: Default::default(),
            graphic: None,
        }
    }
    fn edit(placed: Vec<Placed>) -> Edit {
        Edit {
            placed,
            ..Edit::default()
        }
    }

    #[test]
    fn a_moment_moves_with_earlier_cuts() {
        // m1 0–2 kept, 2–4 cut, 4–10 kept.
        let segs = vec![seg("m1", 0.0, 2.0, 0.0), seg("m1", 4.0, 10.0, 2.0)];
        assert_eq!(out_time(&segs, &at("m1", 5.0)), Ok(3.0));
        assert_eq!(out_time(&segs, &at("m1", 1.0)), Ok(1.0));
    }

    #[test]
    fn a_cut_moment_lands_on_the_next_kept_one() {
        let segs = vec![seg("m1", 0.0, 2.0, 0.0), seg("m1", 4.0, 10.0, 2.0)];
        assert_eq!(out_time(&segs, &at("m1", 3.0)), Ok(2.0));
        assert_eq!(
            out_time(&segs, &at("m1", 11.0)),
            Err(HiddenReason::WordsCut)
        );
        assert_eq!(
            out_time(&segs, &at("m2", 1.0)),
            Err(HiddenReason::ClipLeftOut)
        );
    }

    #[test]
    fn source_and_output_times_round_trip() {
        let segs = vec![seg("m1", 0.0, 2.0, 0.0), seg("m2", 5.0, 9.0, 2.0)];
        let p = source_at(&segs, 3.5).unwrap();
        assert_eq!(p, at("m2", 6.5));
        assert_eq!(out_time(&segs, &p), Ok(3.5));
    }

    #[test]
    fn overlapping_items_on_one_track_are_trimmed_and_long_ones_end_with_the_video() {
        let segs = vec![seg("m1", 0.0, 10.0, 0.0)];
        let e = edit(vec![
            placed("p1", "v2", at("m1", 1.0), 5.0),
            placed("p2", "v2", at("m1", 3.0), 20.0),
            placed("p3", "a2", at("m1", 2.0), 4.0),
        ]);
        let (shown, hidden) = resolve(&e, &segs);
        assert!(hidden.is_empty());
        let get = |id: &str| shown.iter().find(|r| r.placed.id == id).unwrap();
        assert_eq!((get("p1").out_start, get("p1").out_end), (1.0, 3.0));
        assert_eq!(get("p2").out_end, 10.0);
        assert_eq!(get("p3").out_end, 6.0);
        // The whole of it is still there, past the end of the video, for the person to trim.
        assert_eq!(get("p2").full_end, 23.0);
        assert_eq!(get("p1").full_end, 3.0);
    }
}

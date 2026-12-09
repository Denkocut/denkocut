// SPDX-License-Identifier: AGPL-3.0-only

use crate::edit::{gap_before, is_removed, MIN_SEGMENT};
use crate::error::{conflict, invalid, not_found, Result};
use crate::model::{Edit, Insert, MediaItem, MediaKind, SourcePoint, TimeRange, TimelineSegment};
use crate::timeline_ops::cut_joins;
use crate::util::{clock, round3};

/// The real cut (not a split, not across a gap) nearest to an output
/// time: the index of the piece after it.
pub(crate) fn nearest_cut(segs: &[TimelineSegment], at: f64) -> Option<usize> {
    cut_joins(segs)
        .into_iter()
        .filter(|&i| gap_before(segs, i) <= 1e-6)
        .min_by(|&a, &b| {
            (segs[a].out_start - at)
                .abs()
                .total_cmp(&(segs[b].out_start - at).abs())
        })
}

/// The main video's gaps (black and silence left by `delete --gap true`)
/// in the order they play: where each starts and ends, and the footage
/// removed to leave it. Gaps keep their order on the frame grid.
pub(crate) fn gaps(edit: &Edit, segs: &[TimelineSegment]) -> Vec<(f64, f64, Vec<TimeRange>)> {
    (0..segs.len())
        .filter_map(|i| {
            let g = gap_before(segs, i);
            (g > 1e-6).then(|| (segs[i].out_start - g, segs[i].out_start))
        })
        .zip(crate::edit::gap_footage(edit))
        .map(|((a, b), footage)| (a, b, footage))
        .collect()
}

/// The footage spliced in by an earlier change that this piece plays, if
/// it is such footage: the same file and stretch, and not footage its own
/// clip keeps.
pub(crate) fn insert_of<'a>(edit: &'a Edit, s: &TimelineSegment, fps: u32) -> Option<&'a Insert> {
    let tolerance = 1.0 / fps.max(1) as f64;
    edit.inserts.iter().find(|i| {
        i.media_id == s.media_id
            && s.src_start >= i.start - tolerance
            && s.src_end <= i.end + tolerance
            && is_removed(edit, &s.media_id, s.src_start, s.src_end)
    })
}

fn on_frame(t: f64, fps: u32) -> f64 {
    let f = fps.max(1) as f64;
    round3((t * f).round() / f)
}

/// What an output range covers on the main video: the stretch of each
/// piece's footage inside it (on the frame grid), and the footage spliced
/// in earlier that lies wholly inside it. Of footage spliced in that the
/// range only partly covers, the stretch it covers is cut, like any other
/// piece's (a cut reaches footage already spliced in).
pub(crate) fn covered(
    edit: &Edit,
    segs: &[TimelineSegment],
    from: f64,
    to: f64,
    fps: u32,
) -> Result<(Vec<TimeRange>, Vec<String>)> {
    if !(from.is_finite() && to.is_finite()) || from < 0.0 || to <= from {
        return Err(invalid(
            "--from must be before --to, both seconds of the finished video, 0 or more",
        ));
    }
    let mut ranges: Vec<TimeRange> = Vec::new();
    let mut inserts: Vec<String> = Vec::new();
    for s in segs
        .iter()
        .filter(|s| s.out_end > from + 1e-6 && s.out_start < to - 1e-6)
    {
        if s.freeze {
            return Err(invalid(format!(
                "a freeze frame plays at {}: take it out with undo, or choose a range around it",
                clock(s.out_start)
            )));
        }
        if let Some(i) = insert_of(edit, s, fps) {
            let whole = segs
                .iter()
                .filter(|x| insert_of(edit, x, fps).is_some_and(|y| y.id == i.id))
                .all(|x| x.out_start >= from - 1e-3 && x.out_end <= to + 1e-3);
            if whole {
                if !inserts.contains(&i.id) {
                    inserts.push(i.id.clone());
                }
                continue;
            }
        }
        let a = on_frame(s.src_at(from.max(s.out_start)), fps).max(s.src_start);
        let b = on_frame(s.src_at(to.min(s.out_end)), fps).min(s.src_end);
        if b - a >= 0.5 / fps.max(1) as f64 {
            ranges.push(TimeRange {
                media_id: s.media_id.clone(),
                start: a,
                end: b,
            });
        }
    }
    if ranges.is_empty() && inserts.is_empty() {
        return Err(not_found(format!(
            "nothing in the main video plays from {} to {}",
            clock(from),
            clock(to)
        )));
    }
    Ok((ranges, inserts))
}

pub(crate) fn output_seconds(segs: &[TimelineSegment], ranges: &[TimeRange]) -> f64 {
    let mut total = 0.0;
    for r in ranges {
        for s in segs
            .iter()
            .filter(|s| s.media_id == r.media_id && !s.freeze)
        {
            let a = r.start.max(s.src_start);
            let b = r.end.min(s.src_end);
            if b > a {
                total += (b - a) / s.speed;
            }
        }
    }
    round3(total)
}

/// The moment footage spliced in at output time `at` is anchored to: the
/// moment showing there, or a piece's start or end when `at` is within
/// MIN_SEGMENT of it (so no sliver is left). Inside footage spliced in
/// earlier, it goes right after that footage.
pub(crate) fn anchor_at(
    edit: &Edit,
    segs: &[TimelineSegment],
    at: f64,
    fps: u32,
) -> Result<SourcePoint> {
    if segs.is_empty() {
        return Err(conflict(
            "the main video is empty. Put a video on V1 first.",
        ));
    }
    let i = crate::timeline_ops::piece_at(segs, at)?;
    let s = &segs[i];
    if let Some(ins) = insert_of(edit, s, fps) {
        return Ok(ins.at.clone());
    }
    let time = if at - s.out_start < MIN_SEGMENT || s.freeze {
        s.src_start
    } else if s.out_end - at < MIN_SEGMENT {
        s.src_end
    } else {
        on_frame(s.src_at(at), fps)
    };
    Ok(SourcePoint {
        media_id: s.media_id.clone(),
        time,
    })
}

pub(crate) fn check_footage(
    media: &MediaItem,
    start: f64,
    end: f64,
    fps: u32,
) -> Result<(f64, f64)> {
    if media.kind != MediaKind::Video || media.info.is_still_image {
        return Err(invalid(format!(
            "{} is {}: only video goes into the main video. Put stills and sound on other tracks with place.",
            media.id,
            if media.kind == MediaKind::Audio { "sound" } else { "a still" }
        )));
    }
    let (a, b) = (on_frame(start, fps), on_frame(end, fps));
    if !(start.is_finite() && end.is_finite()) || a < 0.0 || b - a < MIN_SEGMENT {
        return Err(invalid(format!(
            "--with-from must be at least {MIN_SEGMENT} s before --with-to, both seconds of {}'s file, 0 or more",
            media.id
        )));
    }
    let duration = media.info.duration;
    if end > duration + 0.001 {
        return Err(invalid(format!(
            "--with-to {end} is past the end of {}: it is {duration:.3} s long",
            media.id
        )));
    }
    // A file rarely ends on a frame: when the nearest frame is past its
    // end, the last whole frame inside it is taken.
    let f = fps.max(1) as f64;
    let b = if b > duration {
        round3((duration * f + 1e-6).floor() / f)
    } else {
        b
    };
    Ok((a, b))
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
            out_end: out + b - a,
            speed: 1.0,
            freeze: false,
        }
    }

    fn edit() -> Edit {
        let mut e = Edit::default();
        for id in ["m1", "m2"] {
            e.clips.push(crate::model::ClipUse {
                media_id: id.into(),
                start: 0.0,
                end: 10.0,
                enabled: true,
            });
        }
        e
    }

    fn video(duration: f64) -> MediaItem {
        MediaItem {
            id: "m2".into(),
            path: "m2.mp4".into(),
            fingerprint: String::new(),
            kind: MediaKind::Video,
            starts_left_out: false,
            info: crate::probe::MediaInfo {
                duration,
                has_video: true,
                ..Default::default()
            },
        }
    }

    #[test]
    fn footage_up_to_a_file_end_between_frames_stays_inside_it() {
        // 56.13 s rounds to frame 1684 at 30 fps (56.133 s), past the end:
        // the last whole frame inside the file is taken.
        assert_eq!(
            check_footage(&video(56.13), 0.0, 56.13, 30).unwrap(),
            (0.0, 56.1)
        );
        assert_eq!(
            check_footage(&video(10.0), 2.0, 10.0, 30).unwrap(),
            (2.0, 10.0)
        );
        assert!(check_footage(&video(56.13), 0.0, 57.0, 30).is_err());
    }

    #[test]
    fn an_output_range_covers_footage_of_each_piece_on_the_frame_grid() {
        // m1 0–2, m1 4–6, m2 1–3.
        let segs = vec![
            seg("m1", 0.0, 2.0, 0.0),
            seg("m1", 4.0, 6.0, 2.0),
            seg("m2", 1.0, 3.0, 4.0),
        ];
        let (ranges, inserts) = covered(&edit(), &segs, 1.51, 4.5, 30).unwrap();
        let r: Vec<(&str, f64, f64)> = ranges
            .iter()
            .map(|r| (r.media_id.as_str(), r.start, r.end))
            .collect();
        assert_eq!(r, [("m1", 1.5, 2.0), ("m1", 4.0, 6.0), ("m2", 1.0, 1.5)]);
        assert!(inserts.is_empty());
        assert_eq!(output_seconds(&segs, &ranges), 3.0);
        assert!(covered(&edit(), &segs, 7.0, 8.0, 30).is_err());
        assert!(covered(&edit(), &segs, 3.0, 2.0, 30).is_err());
    }

    #[test]
    fn spliced_footage_is_anchored_without_slivers_and_cuts_skip_gaps() {
        let mut segs = vec![seg("m1", 0.0, 2.0, 0.0), seg("m2", 1.0, 3.0, 2.0)];
        let e = edit();
        assert_eq!(anchor_at(&e, &segs, 1.0, 30).unwrap().time, 1.0);
        assert_eq!(
            anchor_at(&e, &segs, 1.95, 30).unwrap().time,
            2.0,
            "near the end: after it"
        );
        let start = anchor_at(&e, &segs, 2.05, 30).unwrap();
        assert_eq!((start.media_id.as_str(), start.time), ("m2", 1.0));
        assert_eq!(nearest_cut(&segs, 0.0), Some(1));
        // A gap between them: no cut there to put a transition on.
        segs[1].out_start = 3.0;
        segs[1].out_end = 5.0;
        assert_eq!(nearest_cut(&segs, 2.0), None);
    }
}

// SPDX-License-Identifier: AGPL-3.0-only

use crate::edit;
use crate::error::{conflict, invalid, not_found, Result};
use crate::layout;
use crate::model::{
    Edit, MediaKind, Operation, SourcePoint, TimeRange, TimelineSegment, TrackKind,
};
use crate::util::{clock, round3};

pub(crate) fn piece_at(segs: &[TimelineSegment], t: f64) -> Result<usize> {
    if !t.is_finite() || t < 0.0 {
        return Err(invalid("--at must be a time in seconds, 0 or more"));
    }
    segs.iter()
        .position(|s| t >= s.out_start - 1e-6 && t < s.out_end - 1e-6)
        .or_else(|| {
            segs.last()
                .filter(|s| (t - s.out_end).abs() < 0.001)
                .map(|_| segs.len() - 1)
        })
        .ok_or_else(|| not_found(format!("nothing in the main video plays at {}", clock(t))))
}

/// `file_end` is where the file's last whole frame ends.
pub(crate) fn piece_room(segs: &[TimelineSegment], i: usize, file_end: f64) -> (f64, f64) {
    let s = &segs[i];
    let lo = segs
        .iter()
        .filter(|x| x.media_id == s.media_id && x.src_end <= s.src_start + 1e-6)
        .map(|x| x.src_end)
        .fold(0.0, f64::max);
    let hi = segs
        .iter()
        .filter(|x| x.media_id == s.media_id && x.src_start >= s.src_end - 1e-6)
        .map(|x| x.src_start)
        .fold(file_end, f64::min);
    (lo, hi)
}

/// When `lo` is past `hi` (say a piece already shorter than the shortest
/// allowed), the error says why, where `f64::clamp` would panic.
pub(crate) fn clamp_checked(
    x: f64,
    lo: f64,
    hi: f64,
    no_room: impl FnOnce() -> String,
) -> Result<f64> {
    if lo <= hi {
        Ok(x.clamp(lo, hi))
    } else {
        Err(invalid(no_room()))
    }
}

pub(crate) fn grow_steps(edit: &Edit, media_id: &str, from: f64, to: f64) -> Vec<Operation> {
    let mut steps = Vec::new();
    if let Some(c) = edit.clips.iter().find(|c| c.media_id == media_id) {
        if from < c.start || to > c.end {
            steps.push(Operation::SetClipBounds {
                media_id: media_id.to_string(),
                start: round3(c.start.min(from)),
                end: round3(c.end.max(to)),
            });
        }
    }
    steps.push(Operation::RestoreRanges {
        ranges: vec![TimeRange {
            media_id: media_id.to_string(),
            start: round3(from),
            end: round3(to),
        }],
    });
    steps
}

pub(crate) fn remove_step(media_id: &str, from: f64, to: f64, label: &str) -> Operation {
    Operation::RemoveRanges {
        ranges: vec![TimeRange {
            media_id: media_id.to_string(),
            start: round3(from),
            end: round3(to),
        }],
        label: label.to_string(),
    }
}

/// For when a piece's first moment moves (trimming its start, slipping it).
pub(crate) fn carry_transition(
    edit: &Edit,
    media_id: &str,
    old_start: f64,
    new_start: f64,
    fps: u32,
) -> Vec<Operation> {
    let Some(t) = edit::transition_at(edit, media_id, old_start, fps) else {
        return Vec::new();
    };
    vec![
        Operation::RemoveTransition { at: t.at.clone() },
        Operation::AddTransition {
            at: SourcePoint {
                media_id: media_id.to_string(),
                time: round3(new_start),
            },
            kind: t.kind.clone(),
            duration: t.duration,
        },
    ]
}

/// Keeps a piece as one piece after its range becomes `[from, to]`.
pub(crate) fn keep_piece(
    edit: &Edit,
    segs: &[TimelineSegment],
    i: usize,
    from: f64,
    to: f64,
) -> Vec<Operation> {
    let s = &segs[i];
    let mut steps = Vec::new();
    let neighbour = |t: f64| {
        segs.iter().enumerate().any(|(j, x)| {
            j != i
                && x.media_id == s.media_id
                && ((x.src_end - t).abs() < 0.002 || (x.src_start - t).abs() < 0.002)
        })
    };
    for t in [from, to] {
        if neighbour(t) {
            steps.push(Operation::Split {
                at: SourcePoint {
                    media_id: s.media_id.clone(),
                    time: round3(t),
                },
            });
        }
    }
    for sp in edit
        .splits
        .iter()
        .filter(|sp| sp.media_id == s.media_id && sp.time > from + 0.002 && sp.time < to - 0.002)
    {
        steps.push(Operation::Join { at: sp.clone() });
    }
    steps
}

pub(crate) fn as_one(label: &str, mut steps: Vec<Operation>) -> Operation {
    if steps.len() == 1 {
        steps.remove(0)
    } else {
        Operation::Steps {
            label: label.to_string(),
            steps,
        }
    }
}

pub(crate) fn placed_now(
    edit: &Edit,
    segs: &[TimelineSegment],
    id: &str,
) -> Result<layout::Resolved> {
    let (shown, hidden) = layout::resolve(edit, segs);
    if hidden.iter().any(|h| h.id == id) {
        return Err(conflict(format!(
            "{id} is off the timeline right now (its moment of the main video was cut)"
        )));
    }
    shown
        .into_iter()
        .find(|r| r.placed.id == id)
        .ok_or_else(|| not_found(format!("nothing placed has the id {id}")))
}

pub(crate) fn shift_after(
    edit: &Edit,
    segs: &[TimelineSegment],
    track: &str,
    skip: &str,
    after: f64,
    by: f64,
) -> Vec<Operation> {
    let (shown, _) = layout::resolve(edit, segs);
    let duration = segs.last().map(|s| s.out_end).unwrap_or(0.0);
    shown
        .iter()
        .filter(|r| r.placed.track == track && r.placed.id != skip && r.out_start >= after - 0.01)
        .filter_map(|r| {
            let t = (r.out_start + by).clamp(0.0, duration);
            layout::source_at(segs, t).map(|at| Operation::MovePlaced {
                id: r.placed.id.clone(),
                track: track.to_string(),
                new_track: false,
                at,
            })
        })
        .collect()
}

pub(crate) fn check_finite(name: &str, x: f64) -> Result<()> {
    if !x.is_finite() {
        return Err(invalid(format!("--{name} must be a number")));
    }
    Ok(())
}

/// Real cuts, not splits: the index of the second piece.
pub(crate) fn cut_joins(segs: &[TimelineSegment]) -> Vec<usize> {
    (1..segs.len())
        .filter(|&i| {
            let (a, b) = (&segs[i - 1], &segs[i]);
            !(a.media_id == b.media_id && (a.src_end - b.src_start).abs() < 0.002)
        })
        .collect()
}

/// Where to anchor something when that clip leaves the main video.
pub(crate) fn moment_outside(segs: &[TimelineSegment], media_id: &str) -> Option<SourcePoint> {
    let last = segs.iter().rposition(|s| s.media_id == media_id)?;
    let seg = segs[last + 1..]
        .iter()
        .find(|s| s.media_id != media_id)
        .or_else(|| segs[..last].iter().rev().find(|s| s.media_id != media_id))?;
    Some(SourcePoint {
        media_id: seg.media_id.clone(),
        time: seg.src_start,
    })
}

/// Before the clip under that time, or after it past its middle.
pub(crate) fn sequence_slot(
    edit: &Edit,
    segs: &[TimelineSegment],
    media_id: &str,
    at: Option<f64>,
) -> Option<String> {
    let at = at?;
    let order: Vec<&str> = edit
        .clips
        .iter()
        .filter(|c| c.enabled && c.media_id != media_id)
        .map(|c| c.media_id.as_str())
        .collect();
    for (i, id) in order.iter().enumerate() {
        let own: Vec<&TimelineSegment> = segs.iter().filter(|s| s.media_id == *id).collect();
        let (Some(first), Some(last)) = (own.first(), own.last()) else {
            continue;
        };
        if at < last.out_end {
            let middle = (first.out_start + last.out_end) / 2.0;
            return if at < middle {
                Some((*id).to_string())
            } else {
                order.get(i + 1).map(|s| (*s).to_string())
            };
        }
    }
    None
}

/// "new" is the next free track of the right kind.
pub(crate) fn target_track(
    edit: &Edit,
    requested: &str,
    kind: MediaKind,
) -> Result<(String, bool)> {
    if requested == "new" {
        let track_kind = if kind == MediaKind::Audio {
            TrackKind::Audio
        } else {
            TrackKind::Video
        };
        return Ok((edit::next_track_id(edit, track_kind), true));
    }
    let track = edit
        .tracks
        .iter()
        .find(|t| t.id == requested)
        .ok_or_else(|| {
            not_found(format!(
                "there's no track {}. Tracks: {}",
                requested.to_uppercase(),
                edit.tracks
                    .iter()
                    .map(|t| t.id.to_uppercase())
                    .collect::<Vec<_>>()
                    .join(", ")
            ))
        })?;
    if !track.accepts().contains(&kind.name()) {
        let hint = match (kind, track.id.as_str()) {
            (MediaKind::Audio, "a1") => {
                "A1 carries the main video's sound; put music and sound on A2 or a new audio track"
            }
            (MediaKind::Audio, _) => "sound goes on an audio track (A2 or a new one)",
            (MediaKind::Image, "v1") => {
                "stills go on a track above the main video (V2 or a new one)"
            }
            _ => "pictures go on a video track (V2 or a new one)",
        };
        return Err(invalid(format!(
            "{} can't take {}: {hint}.",
            track.id.to_uppercase(),
            kind.name()
        )));
    }
    Ok((track.id.clone(), false))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seg(media: &str, src: (f64, f64), out: f64) -> TimelineSegment {
        TimelineSegment {
            media_id: media.into(),
            src_start: src.0,
            src_end: src.1,
            out_start: out,
            out_end: out + (src.1 - src.0),
            speed: 1.0,
            freeze: false,
        }
    }

    /// m1 0–2 and 4–6 (a cut between), then m2 1–3.
    fn three() -> Vec<TimelineSegment> {
        vec![
            seg("m1", (0.0, 2.0), 0.0),
            seg("m1", (4.0, 6.0), 2.0),
            seg("m2", (1.0, 3.0), 4.0),
        ]
    }

    #[test]
    fn the_piece_at_a_time_includes_the_very_end() {
        let segs = three();
        assert_eq!(piece_at(&segs, 0.0).unwrap(), 0);
        assert_eq!(piece_at(&segs, 2.0).unwrap(), 1);
        assert_eq!(piece_at(&segs, 6.0).unwrap(), 2);
        assert!(piece_at(&segs, 6.5).is_err());
        assert!(piece_at(&segs, -1.0).is_err());
        assert!(piece_at(&segs, f64::NAN).is_err());
    }

    #[test]
    fn a_piece_can_grow_up_to_its_neighbours_in_the_same_file() {
        let segs = three();
        assert_eq!(piece_room(&segs, 0, 10.0), (0.0, 4.0));
        assert_eq!(piece_room(&segs, 1, 10.0), (2.0, 10.0));
        assert_eq!(piece_room(&segs, 2, 5.0), (0.0, 5.0));
    }

    #[test]
    fn a_checked_clamp_errors_instead_of_panicking() {
        assert_eq!(clamp_checked(5.0, 0.0, 2.0, String::new).unwrap(), 2.0);
        let err = clamp_checked(1.0, 2.0, 1.0, || "no room".into()).unwrap_err();
        assert_eq!(err.to_string(), "no room");
        assert!(clamp_checked(1.0, f64::NAN, 1.0, String::new).is_err());
    }

    #[test]
    fn only_real_cuts_count_as_joins() {
        let mut segs = three();
        // A split: the same footage carries on.
        segs.insert(1, seg("m1", (2.0, 2.0), 2.0));
        segs[0].src_end = 1.0;
        segs[1].src_start = 1.0;
        assert_eq!(cut_joins(&segs), vec![2, 3]);
    }

    #[test]
    fn a_video_dropped_on_v1_goes_before_or_after_the_clip_under_it() {
        let mut edit = Edit::default();
        for id in ["m1", "m2"] {
            edit.clips.push(crate::model::ClipUse {
                media_id: id.into(),
                start: 0.0,
                end: 10.0,
                enabled: true,
            });
        }
        let segs = three();
        assert_eq!(
            sequence_slot(&edit, &segs, "m3", Some(0.5)).as_deref(),
            Some("m1")
        );
        assert_eq!(
            sequence_slot(&edit, &segs, "m3", Some(3.5)).as_deref(),
            Some("m2")
        );
        assert_eq!(sequence_slot(&edit, &segs, "m3", Some(5.5)), None);
        assert_eq!(sequence_slot(&edit, &segs, "m3", None), None);
    }

    #[test]
    fn a_clip_leaving_the_main_video_hands_its_moment_to_the_next_one() {
        let segs = three();
        let after_m1 = moment_outside(&segs, "m1").unwrap();
        assert_eq!((after_m1.media_id.as_str(), after_m1.time), ("m2", 1.0));
        let before_m2 = moment_outside(&segs, "m2").unwrap();
        assert_eq!((before_m2.media_id.as_str(), before_m2.time), ("m1", 4.0));
        assert!(moment_outside(&segs, "m9").is_none());
    }

    #[test]
    fn several_steps_are_one_change_and_one_step_stays_itself() {
        let one = as_one("Trim", vec![remove_step("m1", 1.0, 2.0, "trim")]);
        assert!(matches!(one, Operation::RemoveRanges { .. }));
        let two = as_one(
            "Trim",
            vec![
                remove_step("m1", 1.0, 2.0, "trim"),
                remove_step("m1", 3.0, 4.0, "trim"),
            ],
        );
        assert!(matches!(two, Operation::Steps { label, .. } if label == "Trim"));
    }
}

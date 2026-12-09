// SPDX-License-Identifier: AGPL-3.0-only
//! Punch-ins and slow zooms on the main video, made from the transforms and
//! keyframes it already has, so they need nothing new in the format and
//! stay with their footage when the edit changes.
//!
//! A punch-in scales a shot up so a jump cut reads as a change of framing.

use crate::error::{invalid, Result};
use crate::model::{Edit, Operation, SourcePoint, TimeRange, TimelineSegment, TransformValues};
use crate::piece;
use crate::project::Project;
use crate::timeline_ops::piece_at;
use crate::util::{clock, round3};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Scaled up for the whole piece.
    Punch,
    /// Slowly in from its framing to `amount` by its end.
    Push,
    /// Slowly out from `amount` to its framing by its end.
    Pull,
    /// Back to its framing: scale 100, centred, no keyframes.
    Reset,
}

pub const PUNCH: f64 = 112.0;
pub const SLOW: f64 = 106.0;

/// Where to centre a zoom: a point of the picture as fractions of its width
/// and height (0.5, 0.5 is the middle), for a stretch of a clip's footage.
pub type Focus<'a> = &'a dyn Fn(&str, f64, f64) -> Option<(f64, f64)>;

/// The x and y (percent of the frame) that keep `focus` where it was when
/// the picture is scaled to `scale` percent about its centre, without
/// showing past its edges.
fn centred_on(focus: Option<(f64, f64)>, scale: f64) -> (f64, f64) {
    let Some((fx, fy)) = focus else {
        return (0.0, 0.0);
    };
    let grow = scale / 100.0 - 1.0;
    let room = grow / 2.0 * 100.0;
    let shift = |f: f64| round3(((0.5 - f) * grow * 100.0).clamp(-room, room));
    (shift(fx), shift(fy))
}

fn values(scale: f64, (x, y): (f64, f64)) -> TransformValues {
    TransformValues {
        x: Some(x),
        y: Some(y),
        scale: Some(round3(scale)),
        ..TransformValues::default()
    }
}

fn set_range(range: TimeRange, v: TransformValues) -> Operation {
    Operation::SetTransform {
        range: Some(range),
        item: None,
        values: Box::new(v),
        key_at: None,
        key_offset: None,
        remove_key: false,
        only: Vec::new(),
        reset: false,
        clear_keys: false,
    }
}

fn range_of(s: &TimelineSegment) -> TimeRange {
    TimeRange {
        media_id: s.media_id.clone(),
        start: s.src_start,
        end: s.src_end,
    }
}

pub fn piece_zoom(
    p: &Project,
    edit: &Edit,
    segs: &[TimelineSegment],
    at: f64,
    kind: Kind,
    amount: Option<f64>,
    focus: Focus,
) -> Result<(Operation, String)> {
    let s = &segs[piece_at(segs, at)?];
    if s.freeze {
        return Err(invalid(
            "that's a freeze frame: zoom the piece it holds, or give it a transform with `transform`",
        ));
    }
    let amount = amount.unwrap_or(if kind == Kind::Punch { PUNCH } else { SLOW });
    if !(100.0..=200.0).contains(&amount) {
        return Err(invalid("--amount must be between 100 and 200 (percent)"));
    }
    let name = crate::piece_ops::name_of(p, &s.media_id)?;
    let centre = focus(&s.media_id, s.src_start, s.src_end);
    let range = range_of(s);
    let when = clock(s.out_start);
    match kind {
        Kind::Punch => Ok((
            set_range(range, values(amount, centred_on(centre, amount))),
            format!("Punch in on {name} from {when} ({amount:.0}%)"),
        )),
        Kind::Reset => Ok((
            Operation::SetTransform {
                range: Some(range),
                item: None,
                values: Box::new(values(100.0, (0.0, 0.0))),
                key_at: None,
                key_offset: None,
                remove_key: false,
                only: Vec::new(),
                reset: false,
                clear_keys: true,
            },
            format!("Framing of {name} from {when} back to as shot"),
        )),
        Kind::Push | Kind::Pull => {
            let fps = crate::render::choose_fps(p, edit) as f64;
            let reverse = piece::piece_effects(edit, s).playback.reverse;
            let key = |offset: f64, scale: f64| Operation::SetTransform {
                range: Some(range_of(s)),
                item: None,
                values: Box::new(values(scale, centred_on(centre, scale))),
                key_at: Some(SourcePoint {
                    media_id: s.media_id.clone(),
                    time: round3(piece::source_at_offset(s, offset, reverse)),
                }),
                key_offset: None,
                remove_key: false,
                only: Vec::new(),
                reset: false,
                clear_keys: false,
            };
            let last = (s.out_len() - 1.0 / fps).max(0.0);
            let (from, to) = if kind == Kind::Push {
                (100.0, amount)
            } else {
                (amount, 100.0)
            };
            let way = if kind == Kind::Push { "in" } else { "out" };
            Ok((
                Operation::Steps {
                    label: format!("Slow zoom {way}"),
                    steps: vec![key(0.0, from), key(last, to)],
                },
                format!("Slow zoom {way} on {name} from {when} ({from:.0}% to {to:.0}%)"),
            ))
        }
    }
}

/// Footage removed between two pieces of one clip: a jump cut.
fn jump(a: &TimelineSegment, b: &TimelineSegment) -> bool {
    a.media_id == b.media_id && !a.freeze && !b.freeze && (b.src_start - a.src_end).abs() > 0.02
}

/// Punch in on every other shot between jump cuts, and put the shots between
/// back to their framing, so no two neighbours share one. Returns the change,
/// a summary and how many shots were punched in; `None` when the video has
/// no jump cut.
pub fn jump_cuts(
    segs: &[TimelineSegment],
    amount: Option<f64>,
    focus: Focus,
) -> Result<Option<(Operation, String, usize)>> {
    let amount = amount.unwrap_or(PUNCH);
    if !(100.0..=200.0).contains(&amount) {
        return Err(invalid("--amount must be between 100 and 200 (percent)"));
    }
    // Shots: pieces that carry straight on from each other (splits, speed
    // changes) are one shot. Each knows whether a jump cut leads into it.
    let mut shots: Vec<(Vec<&TimelineSegment>, bool)> = Vec::new();
    for (i, s) in segs.iter().enumerate() {
        let prev = i.checked_sub(1).map(|k| &segs[k]);
        let carries =
            prev.is_some_and(|a| a.media_id == s.media_id && !a.freeze && !s.freeze && !jump(a, s));
        match shots.last_mut() {
            Some((pieces, _)) if carries => pieces.push(s),
            _ => shots.push((vec![s], prev.is_some_and(|a| jump(a, s)))),
        }
    }
    if !shots.iter().any(|(_, after_jump)| *after_jump) {
        return Ok(None);
    }
    let mut steps = Vec::new();
    let mut punched = 0;
    let mut tight = false;
    for (pieces, after_jump) in &shots {
        // A run starts afresh at anything but a jump cut.
        tight = *after_jump && !tight;
        if pieces.iter().any(|s| s.freeze) {
            continue;
        }
        let (first, last) = (pieces[0], pieces[pieces.len() - 1]);
        let range = TimeRange {
            media_id: first.media_id.clone(),
            start: first.src_start.min(last.src_start),
            end: first.src_end.max(last.src_end),
        };
        let v = if tight {
            punched += 1;
            values(
                amount,
                centred_on(focus(&range.media_id, range.start, range.end), amount),
            )
        } else {
            values(100.0, (0.0, 0.0))
        };
        steps.push(set_range(range, v));
    }
    Ok(Some((
        Operation::Steps {
            label: "Punch-ins at jump cuts".into(),
            steps,
        },
        format!("Punch in on {punched} shot(s) after jump cuts ({amount:.0}%)"),
        punched,
    )))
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

    #[test]
    fn a_punch_in_keeps_the_face_where_it_was_without_showing_past_the_edge() {
        assert_eq!(centred_on(None, 112.0), (0.0, 0.0));
        assert_eq!(centred_on(Some((0.3, 0.5)), 112.0), (2.4, 0.0));
        // Never further than the extra size allows (6% each side at 112%).
        assert_eq!(centred_on(Some((0.0, 1.0)), 112.0), (6.0, -6.0));
    }

    #[test]
    fn every_other_shot_between_jump_cuts_is_punched_in() {
        let segs = vec![
            seg("m1", 0.0, 2.0, 0.0),
            seg("m1", 3.0, 5.0, 2.0),
            // A split: the same shot carries on.
            seg("m1", 5.0, 6.0, 4.0),
            seg("m1", 7.0, 9.0, 5.0),
            seg("m1", 10.0, 12.0, 7.0),
            // Another clip starts a new run, at its own framing.
            seg("m2", 0.0, 2.0, 9.0),
        ];
        let none: Focus = &|_, _, _| None;
        let (op, _, punched) = jump_cuts(&segs, None, none).unwrap().unwrap();
        let Operation::Steps { steps, .. } = op else {
            panic!("{op:?}")
        };
        let scales: Vec<(f64, f64)> = steps
            .iter()
            .map(|s| match s {
                Operation::SetTransform {
                    range: Some(r),
                    values,
                    ..
                } => (r.start, values.scale.unwrap()),
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(
            scales,
            vec![
                (0.0, 100.0),
                (3.0, 112.0),
                (7.0, 100.0),
                (10.0, 112.0),
                (0.0, 100.0)
            ]
        );
        assert_eq!(punched, 2);
        let plain = vec![seg("m1", 0.0, 2.0, 0.0), seg("m2", 0.0, 2.0, 2.0)];
        assert!(jump_cuts(&plain, None, none).unwrap().is_none());
    }
}

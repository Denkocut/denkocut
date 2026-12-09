// SPDX-License-Identifier: AGPL-3.0-only
//! Main-video settings are kept against stretches of source footage
//! (`Edit::attrs`), keyframes and freezes against source moments, so they
//! move with their words.

use serde_json::{json, Value};

use crate::edit::{merge, subtract, MIN_SEGMENT};
use crate::model::{
    Edit, Freeze, ItemKeyframe, Keyframe, Operation, PieceLook, Placed, Playback, SourcePoint,
    TimeRange, TimelineSegment, Transform, TransformValues,
};
use crate::util::round3;

/// Steps of a speed ramp: the piece is played as this many equal stretches
/// of footage, each a little faster or slower than the one before.
pub const RAMP_STEPS: usize = 8;

const SAME: f64 = 0.0005;

pub const BLENDS: &[&str] = &[
    "normal",
    "multiply",
    "screen",
    "overlay",
    "soft-light",
    "add",
    "difference",
];

pub(crate) fn apply(edit: &mut Edit, op_id: &str, op: &Operation) {
    match op {
        Operation::SetTransform {
            range,
            item,
            values,
            key_at,
            key_offset,
            remove_key,
            only,
            reset,
            clear_keys,
        } => {
            let change = TransformChange {
                values,
                remove_key: *remove_key,
                only,
                reset: *reset,
                clear_keys: *clear_keys,
            };
            if let Some(r) = range {
                transform_range(edit, r, key_at.as_ref(), &change);
            } else if let Some(id) = item {
                if let Some(p) = edit.placed.iter_mut().find(|p| &p.id == id) {
                    transform_item(p, *key_offset, &change);
                }
            }
        }
        Operation::SetGain {
            range,
            item,
            db,
            fade_in,
            fade_out,
            duck_db,
        } => {
            if let Some(r) = range {
                update_looks(edit, r, |l| l.gain_db = *db);
            } else if let Some(p) = item
                .as_ref()
                .and_then(|id| edit.placed.iter_mut().find(|p| &p.id == id))
            {
                p.gain_db = *db;
                if let Some(f) = fade_in {
                    p.fade_in = *f;
                }
                if let Some(f) = fade_out {
                    p.fade_out = *f;
                }
                if let Some(d) = duck_db {
                    p.duck_db = *d;
                }
            }
        }
        Operation::SetPlayback {
            range,
            item,
            playback,
        } => {
            if let Some(r) = range {
                update_looks(edit, r, |l| l.playback = playback.clone());
            } else if let Some(p) = item
                .as_ref()
                .and_then(|id| edit.placed.iter_mut().find(|p| &p.id == id))
            {
                p.playback = playback.clone();
            }
        }
        Operation::InsertFreeze { at, seconds } => {
            edit.freezes
                .retain(|f| f.id != op_id && !same_point(&f.at, at));
            if *seconds > 0.0 {
                edit.freezes.push(Freeze {
                    id: op_id.to_string(),
                    at: at.clone(),
                    seconds: *seconds,
                });
            }
        }
        _ => {}
    }
}

struct TransformChange<'a> {
    values: &'a TransformValues,
    remove_key: bool,
    /// With `remove_key`: only these values go (none named: all of them).
    only: &'a [String],
    reset: bool,
    clear_keys: bool,
}

fn same_point(a: &SourcePoint, b: &SourcePoint) -> bool {
    a.media_id == b.media_id && (a.time - b.time).abs() < SAME
}

fn transform_range(
    edit: &mut Edit,
    r: &TimeRange,
    key_at: Option<&SourcePoint>,
    change: &TransformChange,
) {
    if change.clear_keys {
        edit.keyframes.retain(|k| !inside(&k.at, r));
    }
    if change.reset {
        update_looks(edit, r, |l| l.transform = Transform::default());
    }
    match key_at {
        Some(at) if change.remove_key => {
            for k in edit.keyframes.iter_mut().filter(|k| same_point(&k.at, at)) {
                remove_values(&mut k.values, change.only);
            }
            edit.keyframes
                .retain(|k| !(same_point(&k.at, at) && k.values.is_empty()));
        }
        Some(at) => {
            match edit.keyframes.iter_mut().find(|k| same_point(&k.at, at)) {
                Some(k) => merge_values(&mut k.values, change.values),
                None => edit.keyframes.push(Keyframe {
                    at: at.clone(),
                    values: change.values.clone(),
                }),
            }
            edit.keyframes.sort_by(|a, b| {
                a.at.media_id
                    .cmp(&b.at.media_id)
                    .then(a.at.time.total_cmp(&b.at.time))
            });
        }
        None if !change.values.is_empty() => {
            update_looks(edit, r, |l| set_values(&mut l.transform, change.values))
        }
        None => {}
    }
}

fn transform_item(p: &mut Placed, key_offset: Option<f64>, change: &TransformChange) {
    if change.clear_keys {
        p.keyframes.clear();
    }
    if change.reset {
        p.transform = Transform::default();
    }
    match key_offset {
        Some(at) if change.remove_key => {
            for k in p
                .keyframes
                .iter_mut()
                .filter(|k| (k.offset - at).abs() < SAME)
            {
                remove_values(&mut k.values, change.only);
            }
            p.keyframes
                .retain(|k| !((k.offset - at).abs() < SAME && k.values.is_empty()));
        }
        Some(at) => {
            match p
                .keyframes
                .iter_mut()
                .find(|k| (k.offset - at).abs() < SAME)
            {
                Some(k) => merge_values(&mut k.values, change.values),
                None => p.keyframes.push(ItemKeyframe {
                    offset: at,
                    values: change.values.clone(),
                }),
            }
            p.keyframes.sort_by(|a, b| a.offset.total_cmp(&b.offset));
        }
        None => set_values(&mut p.transform, change.values),
    }
}

fn remove_values(v: &mut TransformValues, only: &[String]) {
    if only.is_empty() {
        *v = TransformValues::default();
        return;
    }
    for name in only {
        match name.as_str() {
            "x" => v.x = None,
            "y" => v.y = None,
            "scale" => v.scale = None,
            "rotation" => v.rotation = None,
            "opacity" => v.opacity = None,
            _ => {}
        }
    }
}

fn inside(at: &SourcePoint, r: &TimeRange) -> bool {
    at.media_id == r.media_id && at.time >= r.start - SAME && at.time <= r.end + SAME
}

pub fn set_values(t: &mut Transform, v: &TransformValues) {
    let pairs = [
        (&mut t.x, v.x),
        (&mut t.y, v.y),
        (&mut t.scale, v.scale),
        (&mut t.rotation, v.rotation),
        (&mut t.opacity, v.opacity),
        (&mut t.crop.left, v.crop_left),
        (&mut t.crop.right, v.crop_right),
        (&mut t.crop.top, v.crop_top),
        (&mut t.crop.bottom, v.crop_bottom),
    ];
    for (field, value) in pairs {
        if let Some(x) = value {
            *field = x;
        }
    }
    if let Some(b) = &v.blend {
        t.blend = b.clone();
    }
}

/// New ones win.
fn merge_values(into: &mut TransformValues, v: &TransformValues) {
    let pairs = [
        (&mut into.x, v.x),
        (&mut into.y, v.y),
        (&mut into.scale, v.scale),
        (&mut into.rotation, v.rotation),
        (&mut into.opacity, v.opacity),
        (&mut into.crop_left, v.crop_left),
        (&mut into.crop_right, v.crop_right),
        (&mut into.crop_top, v.crop_top),
        (&mut into.crop_bottom, v.crop_bottom),
    ];
    for (field, value) in pairs {
        if value.is_some() {
            *field = value;
        }
    }
    if v.blend.is_some() {
        into.blend = v.blend.clone();
    }
}

/// A leftover shorter than a piece can be (a piece's ends are snapped
/// to frames) joins the change instead of lingering. Stretches left at the
/// defaults go; touching ones that look the same become one.
pub(crate) fn update_looks(edit: &mut Edit, r: &TimeRange, f: impl Fn(&mut PieceLook)) {
    if r.end <= r.start {
        return;
    }
    let (start, end) = (r.start, r.end);
    let mut out: Vec<PieceLook> = Vec::new();
    let mut covered: Vec<(f64, f64)> = Vec::new();
    for look in edit.attrs.drain(..) {
        if look.media_id != r.media_id || look.end <= start + SAME || look.start >= end - SAME {
            out.push(look);
            continue;
        }
        for (a, b) in subtract(&[(look.start, look.end)], &[(start, end)]) {
            let mut part = PieceLook {
                start: a,
                end: b,
                ..look.clone()
            };
            if b - a < MIN_SEGMENT {
                f(&mut part);
            }
            out.push(part);
        }
        let (a, b) = (look.start.max(start), look.end.min(end));
        let mut part = PieceLook {
            start: a,
            end: b,
            ..look
        };
        f(&mut part);
        out.push(part);
        covered.push((a, b));
    }
    for (a, b) in subtract(&[(start, end)], &covered) {
        if b - a > SAME {
            let mut part = PieceLook {
                media_id: r.media_id.clone(),
                start: a,
                end: b,
                transform: Transform::default(),
                gain_db: 0.0,
                playback: Playback::default(),
                grade: Default::default(),
            };
            f(&mut part);
            out.push(part);
        }
    }
    out.retain(|l| {
        l.end - l.start > SAME
            && !(l.transform.is_default()
                && l.gain_db == 0.0
                && l.playback.is_default()
                && l.grade.is_default())
    });
    out.sort_by(|a, b| {
        a.media_id
            .cmp(&b.media_id)
            .then(a.start.total_cmp(&b.start))
    });
    let mut merged: Vec<PieceLook> = Vec::new();
    for l in out {
        if let Some(last) = merged.last_mut() {
            let same_look = last.media_id == l.media_id
                && last.transform == l.transform
                && last.gain_db == l.gain_db
                && last.playback == l.playback
                && last.grade == l.grade;
            if same_look && l.start <= last.end + SAME {
                last.end = last.end.max(l.end);
                continue;
            }
        }
        merged.push(PieceLook {
            start: round3(l.start),
            end: round3(l.end),
            ..l
        });
    }
    edit.attrs = merged;
}

pub fn look_at<'a>(edit: &'a Edit, media_id: &str, t: f64) -> Option<&'a PieceLook> {
    edit.attrs
        .iter()
        .rev()
        .find(|l| l.media_id == media_id && t >= l.start && t < l.end)
}

/// Where the main video is split so each piece has one look throughout:
/// where a look starts or ends, and where a freeze frame goes.
pub(crate) fn split_points(edit: &Edit, media_id: &str) -> Vec<f64> {
    let mut points: Vec<f64> = Vec::new();
    for l in edit.attrs.iter().filter(|l| l.media_id == media_id) {
        points.push(l.start);
        points.push(l.end);
    }
    points.extend(
        edit.freezes
            .iter()
            .filter(|f| f.at.media_id == media_id)
            .map(|f| f.at.time),
    );
    points
}

pub fn ramp_steps(from: f64, to: f64) -> Vec<f64> {
    let n = RAMP_STEPS as f64;
    (0..RAMP_STEPS)
        .map(|k| from + (to - from) * k as f64 / (n - 1.0))
        .collect()
}

/// The one speed that plays a ramp's footage in the same time as its
/// steps: `src` seconds take `src / speed`.
pub fn ramp_speed(from: f64, to: f64) -> f64 {
    let steps = ramp_steps(from, to);
    let time: f64 = steps.iter().map(|v| 1.0 / v).sum::<f64>() / steps.len() as f64;
    1.0 / time
}

/// The speed of a piece `[x, y]` of a clip whose footage plays at `speed`:
/// a ramp plays it at its steps' overall speed.
pub(crate) fn piece_speed(edit: &Edit, media_id: &str, x: f64, y: f64, speed: f64) -> f64 {
    match look_at(edit, media_id, (x + y) / 2.0).and_then(|l| l.playback.ramp_to) {
        Some(to) if to > 0.0 && speed > 0.0 => ramp_speed(speed, to),
        _ => speed,
    }
}

pub(crate) struct FreezeAt {
    /// Index of the piece boundary it goes on (`bounds[k]`).
    pub bound: usize,
    pub time: f64,
    pub seconds: f64,
}

/// The freeze frames inside kept footage with these piece boundaries
/// (first to last), each on the boundary nearest its moment.
pub(crate) fn freezes_at(edit: &Edit, media_id: &str, bounds: &[f64]) -> Vec<FreezeAt> {
    let (Some(&a), Some(&b)) = (bounds.first(), bounds.last()) else {
        return Vec::new();
    };
    let mut found: Vec<FreezeAt> = edit
        .freezes
        .iter()
        .filter(|f| f.at.media_id == media_id && f.at.time >= a - SAME && f.at.time <= b + SAME)
        .filter_map(|f| {
            let bound = (0..bounds.len()).min_by(|&i, &j| {
                (bounds[i] - f.at.time)
                    .abs()
                    .total_cmp(&(bounds[j] - f.at.time).abs())
            })?;
            Some(FreezeAt {
                bound,
                time: bounds[bound],
                seconds: f.seconds,
            })
        })
        .collect();
    found.sort_by_key(|f| f.bound);
    found
}

pub(crate) fn push_freezes(
    freezes: &[FreezeAt],
    bound: usize,
    media_id: &str,
    t: &mut f64,
    out: &mut Vec<TimelineSegment>,
) {
    for f in freezes.iter().filter(|f| f.bound == bound) {
        out.push(TimelineSegment {
            media_id: media_id.to_string(),
            src_start: round3(f.time),
            src_end: round3(f.time),
            out_start: round3(*t),
            out_end: round3(*t + f.seconds),
            speed: 1.0,
            freeze: true,
        });
        *t += f.seconds;
    }
}

/// A freeze frame of the timeline `tl` on the output frame grid, starting
/// at `t`: whole frames long, holding the frame shown at its moment (the
/// first frame of the piece starting there, or else the last frame of the
/// piece ending there), never past `limit`, the end of its file's last
/// whole frame. Returns it and its exact length.
pub(crate) fn snap_freeze(
    tl: &[TimelineSegment],
    s: &TimelineSegment,
    fps: u32,
    limit: f64,
    t: f64,
) -> Option<(TimelineSegment, f64)> {
    let f = fps as f64;
    let len = (s.out_len() * f).round() / f;
    if len < 1.0 / f {
        return None;
    }
    let starts_piece = tl.iter().any(|x| {
        !x.freeze && x.media_id == s.media_id && (x.src_start - s.src_start).abs() < 0.002
    });
    let mut frame = (s.src_start * f).round() / f;
    if !starts_piece {
        frame -= 1.0 / f;
    }
    let frame = frame.min(limit - 1.0 / f).max(0.0);
    Some((
        TimelineSegment {
            media_id: s.media_id.clone(),
            src_start: round3(frame),
            src_end: round3(frame),
            out_start: round3(t),
            out_end: round3(t + len),
            speed: 1.0,
            freeze: true,
        },
        len,
    ))
}

/// The freeze in the edit that a freeze piece shows: the nearest one on
/// its clip, within a frame and a half (its moment moves onto the frame
/// grid when it renders).
pub fn freeze_of<'a>(edit: &'a Edit, seg: &TimelineSegment, fps: u32) -> Option<&'a Freeze> {
    let tolerance = 1.5 / fps.max(1) as f64;
    edit.freezes
        .iter()
        .filter(|f| f.at.media_id == seg.media_id && (f.at.time - seg.src_start).abs() <= tolerance)
        .min_by(|a, b| {
            (a.at.time - seg.src_start)
                .abs()
                .total_cmp(&(b.at.time - seg.src_start).abs())
        })
}

/// Windows where a freeze frame is on screen, which the frozen-picture
/// check allows.
pub fn freeze_windows(segs: &[TimelineSegment]) -> Vec<(f64, f64)> {
    segs.iter()
        .filter(|s| s.freeze)
        .map(|s| (s.out_start, s.out_end))
        .collect()
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Effects {
    pub transform: Transform,
    /// Keyframes: seconds into the piece (of the output) and the values
    /// they animate, in time order.
    pub keys: Vec<(f64, TransformValues)>,
    pub gain_db: f64,
    pub playback: Playback,
    /// Where a ramp starts (its piece's speed).
    pub ramp_from: f64,
    pub grade: crate::grade::Grade,
}

impl Effects {
    pub fn is_plain(&self) -> bool {
        self == &Effects::default()
    }

    pub fn ramp(&self) -> Option<(f64, f64)> {
        self.playback
            .ramp_to
            .filter(|_| self.ramp_from > 0.0)
            .map(|to| (self.ramp_from, to))
    }

    pub fn has_look(&self) -> bool {
        !self.transform.is_default() || !self.keys.is_empty()
    }
}

pub fn piece_effects(edit: &Edit, seg: &TimelineSegment) -> Effects {
    let mid = if seg.freeze {
        seg.src_start
    } else {
        (seg.src_start + seg.src_end) / 2.0
    };
    let Some(look) = look_at(edit, &seg.media_id, mid) else {
        return Effects {
            keys: piece_keys(edit, seg, false),
            ..Effects::default()
        };
    };
    // A freeze holds one frame: it takes the transform, never the playback
    // or the sound.
    let (playback, gain_db) = if seg.freeze {
        (Playback::default(), 0.0)
    } else {
        (look.playback.clone(), look.gain_db)
    };
    let reverse = playback.reverse;
    Effects {
        grade: look.grade.clone(),
        transform: look.transform.clone(),
        keys: piece_keys(edit, seg, reverse),
        gain_db,
        ramp_from: if playback.ramp_to.is_some() {
            crate::edit::speed_at(edit, &seg.media_id, mid)
        } else {
            0.0
        },
        playback,
    }
}

fn piece_keys(edit: &Edit, seg: &TimelineSegment, reverse: bool) -> Vec<(f64, TransformValues)> {
    let mut keys: Vec<(f64, TransformValues)> = edit
        .keyframes
        .iter()
        .filter(|k| {
            k.at.media_id == seg.media_id
                && k.at.time >= seg.src_start - SAME
                && k.at.time <= seg.src_end + SAME
        })
        .map(|k| (key_offset(seg, k.at.time, reverse), k.values.clone()))
        .collect();
    keys.sort_by(|a, b| a.0.total_cmp(&b.0));
    keys
}

/// Seconds into a piece (of the output) where a moment of its footage plays.
pub fn key_offset(seg: &TimelineSegment, src: f64, reverse: bool) -> f64 {
    if seg.freeze {
        return 0.0;
    }
    let from = if reverse {
        seg.src_end - src
    } else {
        src - seg.src_start
    };
    round3((from / seg.speed).clamp(0.0, seg.out_len()))
}

pub fn source_at_offset(seg: &TimelineSegment, offset: f64, reverse: bool) -> f64 {
    let along = offset.clamp(0.0, seg.out_len()) * seg.speed;
    if reverse {
        seg.src_end - along
    } else {
        seg.src_start + along
    }
}

pub fn placed_effects(p: &Placed) -> Effects {
    let mut keys: Vec<(f64, TransformValues)> = p
        .keyframes
        .iter()
        .map(|k| (k.offset, k.values.clone()))
        .collect();
    keys.sort_by(|a, b| a.0.total_cmp(&b.0));
    Effects {
        transform: p.transform.clone(),
        keys,
        gain_db: 0.0,
        playback: p.playback.clone(),
        ramp_from: 0.0,
        grade: p.grade.clone(),
    }
}

pub const KEYED: [&str; 5] = ["x", "y", "scale", "rotation", "opacity"];

pub fn value_of(v: &TransformValues, name: &str) -> Option<f64> {
    match name {
        "x" => v.x,
        "y" => v.y,
        "scale" => v.scale,
        "rotation" => v.rotation,
        "opacity" => v.opacity,
        _ => None,
    }
}

pub fn base_of(t: &Transform, name: &str) -> f64 {
    match name {
        "x" => t.x,
        "y" => t.y,
        "scale" => t.scale,
        "rotation" => t.rotation,
        _ => t.opacity,
    }
}

/// Empty when no keyframe holds it, so it keeps its transform value.
pub fn property_keys(fx: &Effects, name: &str) -> Vec<(f64, f64)> {
    fx.keys
        .iter()
        .filter_map(|(t, v)| value_of(v, name).map(|x| (*t, x)))
        .collect()
}

/// A value between keyframes: linear from one to the next, held before
/// the first and after the last.
pub fn interpolate(keys: &[(f64, f64)], t: f64) -> Option<f64> {
    let first = keys.first()?;
    let last = keys.last()?;
    if t <= first.0 {
        return Some(first.1);
    }
    if t >= last.0 {
        return Some(last.1);
    }
    keys.windows(2).find_map(|w| {
        let ((t0, v0), (t1, v1)) = (w[0], w[1]);
        (t >= t0 && t <= t1).then(|| {
            if t1 - t0 <= 0.0 {
                v1
            } else {
                v0 + (v1 - v0) * (t - t0) / (t1 - t0)
            }
        })
    })
}

pub fn transform_at(fx: &Effects, t: f64) -> Transform {
    let mut out = fx.transform.clone();
    for name in KEYED {
        if let Some(v) = interpolate(&property_keys(fx, name), t) {
            match name {
                "x" => out.x = v,
                "y" => out.y = v,
                "scale" => out.scale = v,
                "rotation" => out.rotation = v,
                _ => out.opacity = v,
            }
        }
    }
    out
}

fn transform_json(t: &Transform) -> Value {
    json!({
        "x": t.x,
        "y": t.y,
        "scale": t.scale,
        "rotation": t.rotation,
        "opacity": t.opacity,
        "crop": {
            "left": t.crop.left,
            "right": t.crop.right,
            "top": t.crop.top,
            "bottom": t.crop.bottom,
        },
        "blend": t.blend,
    })
}

/// Keyframes at output times from `start`.
fn effects_json(value: &mut Value, fx: &Effects, start: f64) {
    value["transform"] = transform_json(&fx.transform);
    value["keyframes"] = Value::Array(
        fx.keys
            .iter()
            .map(|(t, v)| json!({ "at": round3(start + t), "values": v }))
            .collect(),
    );
    value["gain_db"] = json!(fx.gain_db);
    value["reverse"] = json!(fx.playback.reverse);
    value["ramp"] = match fx.ramp() {
        Some((from, to)) => json!({ "from": from, "to": to }),
        None => Value::Null,
    };
    value["smooth"] = json!(fx.playback.smooth);
    value["keep_pitch"] = json!(fx.playback.keep_pitch);
    crate::grade::extend_json(value, &fx.grade);
}

pub(crate) fn extend_segment_json(value: &mut Value, edit: &Edit, seg: &TimelineSegment, fps: u32) {
    value["kind"] = json!(if seg.freeze { "freeze" } else { "piece" });
    if seg.freeze {
        value["seconds"] = json!(round3(seg.out_len()));
        value["freeze_id"] = json!(freeze_of(edit, seg, fps).map(|f| f.id.clone()));
    }
    effects_json(value, &piece_effects(edit, seg), seg.out_start);
    // The clip's own level (`gain --media`), which plays on top of the
    // piece's volume.
    let level = crate::voice::level_of(edit, &seg.media_id);
    if !seg.freeze && level != 0.0 {
        value["level_db"] = json!(level);
    }
}

pub(crate) fn extend_placed_json(value: &mut Value, p: &Placed, out_start: f64) {
    let mut fx = placed_effects(p);
    fx.gain_db = p.gain_db;
    effects_json(value, &fx, out_start);
}

pub(crate) fn summarize(op: &Operation) -> Option<String> {
    Some(match op {
        Operation::SetTransform {
            item,
            values,
            key_at,
            key_offset,
            remove_key,
            only,
            reset,
            clear_keys,
            ..
        } => {
            let what = item.as_deref().unwrap_or("the main video");
            let keyed = key_at.is_some() || key_offset.is_some();
            if *remove_key && !only.is_empty() {
                format!("Remove {} from a keyframe of {what}", only.join(", "))
            } else if *remove_key {
                format!("Remove a keyframe of {what}")
            } else if *reset && *clear_keys {
                format!("Reset the transform and keyframes of {what}")
            } else if *reset {
                format!("Reset the transform of {what}")
            } else {
                let parts = values_text(values);
                let verb = if keyed { "Keyframe" } else { "Transform" };
                format!("{verb} {what}: {parts}")
            }
        }
        Operation::SetGain {
            item,
            db,
            fade_in,
            fade_out,
            duck_db,
            ..
        } => {
            let what = item.as_deref().unwrap_or("the main video");
            let dips = match duck_db {
                Some(d) if *d < 0.0 => Some(format!("{what} dips {d:.0} dB under speech")),
                Some(_) => Some(format!("{what} no longer dips under speech")),
                None => None,
            };
            let fades: Vec<String> = [("in", fade_in), ("out", fade_out)]
                .iter()
                .filter_map(|(way, f)| {
                    f.map(|s| {
                        if s > 0.0 {
                            format!("{way} over {s:.1} s")
                        } else {
                            format!("{way} with no fade")
                        }
                    })
                })
                .collect();
            if let Some(dips) = dips {
                dips
            } else if !fades.is_empty() {
                format!("Fade {what} {}", fades.join(" and "))
            } else if *db == 0.0 {
                format!("Volume of {what} back to as recorded")
            } else {
                format!("Volume of {what} {db:+.1} dB")
            }
        }
        Operation::SetPlayback { item, playback, .. } => {
            let what = item.as_deref().unwrap_or("the main video");
            let mut parts = Vec::new();
            if playback.reverse {
                parts.push("backwards".to_string());
            }
            if let Some(to) = playback.ramp_to {
                parts.push(format!("ramping to {:.0}%", to * 100.0));
            }
            if playback.smooth {
                parts.push("smooth slow motion".to_string());
            }
            if !playback.keep_pitch {
                parts.push("pitch follows speed".to_string());
            }
            if parts.is_empty() {
                format!("Play {what} forwards, as it is")
            } else {
                format!("Play {what} {}", parts.join(", "))
            }
        }
        Operation::InsertFreeze { at, seconds } => format!(
            "Freeze {} at {:.2} s for {seconds:.1} s",
            at.media_id, at.time
        ),
        _ => return None,
    })
}

fn values_text(v: &TransformValues) -> String {
    let mut parts = Vec::new();
    let mut add = |name: &str, value: Option<f64>, unit: &str| {
        if let Some(x) = value {
            parts.push(format!("{name} {x}{unit}"));
        }
    };
    add("x", v.x, "%");
    add("y", v.y, "%");
    add("scale", v.scale, "%");
    add("rotation", v.rotation, "°");
    add("opacity", v.opacity, "%");
    add("crop left", v.crop_left, "%");
    add("crop right", v.crop_right, "%");
    add("crop top", v.crop_top, "%");
    add("crop bottom", v.crop_bottom, "%");
    if let Some(b) = &v.blend {
        parts.push(format!("blend {b}"));
    }
    if parts.is_empty() {
        "no change".to_string()
    } else {
        parts.join(", ")
    }
}

pub fn looked(edit: &Edit, media_id: &str) -> Vec<(f64, f64)> {
    merge(
        edit.attrs
            .iter()
            .filter(|l| l.media_id == media_id)
            .map(|l| (l.start, l.end))
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn range(a: f64, b: f64) -> TimeRange {
        TimeRange {
            media_id: "m1".into(),
            start: a,
            end: b,
        }
    }

    fn set(edit: &mut Edit, r: TimeRange, values: TransformValues) {
        apply(
            edit,
            "p1",
            &Operation::SetTransform {
                range: Some(r),
                item: None,
                values: Box::new(values),
                key_at: None,
                key_offset: None,
                remove_key: false,
                only: Vec::new(),
                reset: false,
                clear_keys: false,
            },
        );
    }

    #[test]
    fn values_interpolate_linearly_and_hold_outside_the_keys() {
        let keys = [(1.0, 0.0), (3.0, 100.0), (4.0, 50.0)];
        assert_eq!(interpolate(&keys, 0.0), Some(0.0));
        assert_eq!(interpolate(&keys, 2.0), Some(50.0));
        assert_eq!(interpolate(&keys, 3.5), Some(75.0));
        assert_eq!(interpolate(&keys, 9.0), Some(50.0));
        assert_eq!(interpolate(&[(2.0, 7.0)], 0.0), Some(7.0));
        assert_eq!(interpolate(&[], 1.0), None);
    }

    #[test]
    fn a_keyed_property_animates_and_the_others_keep_their_value() {
        let fx = Effects {
            transform: Transform {
                scale: 150.0,
                ..Transform::default()
            },
            keys: vec![
                (
                    0.0,
                    TransformValues {
                        x: Some(-50.0),
                        ..Default::default()
                    },
                ),
                (
                    2.0,
                    TransformValues {
                        x: Some(50.0),
                        opacity: Some(0.0),
                        ..Default::default()
                    },
                ),
            ],
            ..Effects::default()
        };
        let t = transform_at(&fx, 1.0);
        assert_eq!((t.x, t.scale, t.opacity), (0.0, 150.0, 0.0));
    }

    #[test]
    fn a_ramp_plays_its_steps_in_the_time_of_one_overall_speed() {
        let steps = ramp_steps(0.5, 2.0);
        assert_eq!(steps.len(), RAMP_STEPS);
        assert_eq!((steps[0], steps[7]), (0.5, 2.0));
        // 8 s of footage, 1 s per step.
        let time: f64 = steps.iter().map(|v| 1.0 / v).sum();
        assert!((8.0 / ramp_speed(0.5, 2.0) - time).abs() < 1e-9);
        assert_eq!(ramp_speed(2.0, 2.0), 2.0);
    }

    #[test]
    fn a_change_to_part_of_a_look_keeps_the_rest_and_defaults_go() {
        let mut edit = Edit::default();
        set(
            &mut edit,
            range(0.0, 10.0),
            TransformValues {
                scale: Some(120.0),
                ..Default::default()
            },
        );
        set(
            &mut edit,
            range(4.0, 6.0),
            TransformValues {
                x: Some(10.0),
                ..Default::default()
            },
        );
        let spans: Vec<(f64, f64, f64, f64)> = edit
            .attrs
            .iter()
            .map(|l| (l.start, l.end, l.transform.x, l.transform.scale))
            .collect();
        assert_eq!(
            spans,
            vec![
                (0.0, 4.0, 0.0, 120.0),
                (4.0, 6.0, 10.0, 120.0),
                (6.0, 10.0, 0.0, 120.0)
            ]
        );
        set(
            &mut edit,
            range(0.0, 10.0),
            TransformValues {
                x: Some(0.0),
                scale: Some(100.0),
                ..Default::default()
            },
        );
        assert!(edit.attrs.is_empty(), "{:?}", edit.attrs);
    }

    #[test]
    fn a_sliver_beside_a_snapped_piece_joins_the_change() {
        let mut edit = Edit::default();
        set(
            &mut edit,
            range(2.0, 6.0),
            TransformValues {
                scale: Some(120.0),
                ..Default::default()
            },
        );
        set(
            &mut edit,
            range(2.003, 5.997),
            TransformValues {
                scale: Some(80.0),
                ..Default::default()
            },
        );
        assert_eq!(edit.attrs.len(), 1, "{:?}", edit.attrs);
        assert_eq!(edit.attrs[0].transform.scale, 80.0);
        assert_eq!((edit.attrs[0].start, edit.attrs[0].end), (2.0, 6.0));
    }

    #[test]
    fn keyframes_are_set_merged_and_removed_at_their_moment() {
        let mut edit = Edit::default();
        let key = |edit: &mut Edit, t: f64, values: TransformValues, remove: bool| {
            apply(
                edit,
                "p2",
                &Operation::SetTransform {
                    range: Some(range(0.0, 10.0)),
                    item: None,
                    values: Box::new(values),
                    key_at: Some(SourcePoint {
                        media_id: "m1".into(),
                        time: t,
                    }),
                    key_offset: None,
                    remove_key: remove,
                    only: Vec::new(),
                    reset: false,
                    clear_keys: false,
                },
            )
        };
        let x = |v: f64| TransformValues {
            x: Some(v),
            ..Default::default()
        };
        key(&mut edit, 5.0, x(10.0), false);
        key(&mut edit, 1.0, x(-10.0), false);
        key(
            &mut edit,
            5.0,
            TransformValues {
                scale: Some(200.0),
                ..Default::default()
            },
            false,
        );
        assert_eq!(edit.keyframes.len(), 2);
        assert_eq!(edit.keyframes[0].at.time, 1.0);
        assert_eq!(edit.keyframes[1].values.x, Some(10.0));
        assert_eq!(edit.keyframes[1].values.scale, Some(200.0));
        assert!(edit.attrs.is_empty(), "a keyframe isn't a static value");
        key(&mut edit, 5.0, TransformValues::default(), true);
        assert_eq!(edit.keyframes.len(), 1);
    }

    #[test]
    fn a_reversed_piece_plays_its_keyframes_from_its_end() {
        let seg = TimelineSegment {
            media_id: "m1".into(),
            src_start: 2.0,
            src_end: 6.0,
            out_start: 10.0,
            out_end: 18.0,
            speed: 0.5,
            freeze: false,
        };
        assert_eq!(key_offset(&seg, 3.0, false), 2.0);
        assert_eq!(key_offset(&seg, 3.0, true), 6.0);
        assert_eq!(source_at_offset(&seg, 6.0, true), 3.0);
        assert_eq!(source_at_offset(&seg, 2.0, false), 3.0);
    }

    #[test]
    fn a_freeze_at_a_moment_replaces_the_one_there() {
        let mut edit = Edit::default();
        let at = SourcePoint {
            media_id: "m1".into(),
            time: 3.0,
        };
        let freeze = |seconds: f64| Operation::InsertFreeze {
            at: at.clone(),
            seconds,
        };
        apply(&mut edit, "p1", &freeze(2.0));
        apply(&mut edit, "p2", &freeze(3.0));
        assert_eq!(edit.freezes.len(), 1);
        assert_eq!(
            (edit.freezes[0].id.as_str(), edit.freezes[0].seconds),
            ("p2", 3.0)
        );
    }
}

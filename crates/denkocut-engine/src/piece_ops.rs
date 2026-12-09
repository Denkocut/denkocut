// SPDX-License-Identifier: AGPL-3.0-only

use serde_json::{json, Value};

use crate::edit;
use crate::error::{conflict, invalid, not_found, Code, Result};
use crate::layout::Resolved;
use crate::model::{
    Edit, MediaKind, Operation, Placed, Playback, SourcePoint, TimeRange, TimelineSegment,
    Transform, TransformValues,
};
use crate::piece::{self, Effects};
use crate::project::Project;
use crate::render;
use crate::timeline_ops::{as_one, check_finite, piece_at, placed_now, shift_after};
use crate::util::{clock, round3};

pub(crate) fn name_of(p: &Project, media_id: &str) -> Result<String> {
    let path = &p.media(media_id)?.path;
    Ok(path.rsplit(['/', '\\']).next().unwrap_or(path).to_string())
}

pub(crate) enum Target {
    Piece(usize),
    Item(Box<Resolved>),
}

pub(crate) fn target(
    edit: &Edit,
    segs: &[TimelineSegment],
    at: Option<f64>,
    item: &Option<String>,
) -> Result<Target> {
    match (at, item) {
        (Some(t), None) => {
            check_finite("at", t)?;
            Ok(Target::Piece(piece_at(segs, t)?))
        }
        (None, Some(id)) => Ok(Target::Item(Box::new(placed_now(edit, segs, id)?))),
        _ => Err(invalid(
            "give --at (a time inside a piece of the main video) or --item (a placed item's id), not both",
        )),
    }
}

/// Every piece of the main video for V1 or A1 (its picture and its sound),
/// or every item on another track, as they play now: what `--track` names.
/// Freeze frames are left out; they take the footage they hold.
pub(crate) fn track_targets(
    edit: &Edit,
    segs: &[TimelineSegment],
    track: &str,
) -> Result<Vec<Target>> {
    let id = track.to_lowercase();
    if !edit.tracks.iter().any(|t| t.id == id) {
        return Err(not_found(format!("there's no track {track}")));
    }
    let found: Vec<Target> = if id == "v1" || id == "a1" {
        (0..segs.len())
            .filter(|&i| !segs[i].freeze)
            .map(Target::Piece)
            .collect()
    } else {
        let (shown, _) = crate::layout::resolve(edit, segs);
        shown
            .into_iter()
            .filter(|r| r.placed.track == id)
            .map(|r| Target::Item(Box::new(r)))
            .collect()
    };
    if found.is_empty() {
        return Err(not_found(format!(
            "{} has nothing on it",
            id.to_uppercase()
        )));
    }
    Ok(found)
}

pub(crate) fn targets(
    edit: &Edit,
    segs: &[TimelineSegment],
    at: Option<f64>,
    item: &Option<String>,
    track: &Option<String>,
) -> Result<Vec<Target>> {
    match track {
        Some(t) if at.is_none() && item.is_none() => track_targets(edit, segs, t),
        Some(_) => Err(invalid(
            "give --at, --item or --track (every clip on a track), only one of them",
        )),
        None => Ok(vec![target(edit, segs, at, item)?]),
    }
}

/// `make` for every target. One a change doesn't fit (a still has no
/// speed, a piece already plays that way) is left out, so a whole track
/// takes what each of its clips can; when none can, the first refusal is
/// the answer. Other failures stop it.
pub(crate) fn each<I, T>(targets: &[I], mut make: impl FnMut(&I) -> Result<T>) -> Result<Vec<T>> {
    let mut made = Vec::new();
    let mut refused = None;
    for t in targets {
        match make(t) {
            Ok(x) => made.push(x),
            Err(e) if matches!(e.code(), Code::InvalidInput | Code::Conflict) => {
                refused.get_or_insert(e);
            }
            Err(e) => return Err(e),
        }
    }
    match refused {
        Some(e) if made.is_empty() => Err(e),
        _ => Ok(made),
    }
}

fn range_of(s: &TimelineSegment) -> TimeRange {
    TimeRange {
        media_id: s.media_id.clone(),
        start: s.src_start,
        end: s.src_end,
    }
}

fn not_a_freeze(s: &TimelineSegment, what: &str) -> Result<()> {
    if s.freeze {
        return Err(invalid(format!(
            "that's a freeze frame: {what}. Change the piece it holds, or its length with `freeze --at {} --seconds`",
            round3(s.out_start)
        )));
    }
    Ok(())
}

fn within(name: &str, value: Option<f64>, lo: f64, hi: f64) -> Result<()> {
    if let Some(x) = value {
        if !x.is_finite() || x < lo || x > hi {
            return Err(invalid(format!("--{name} must be between {lo} and {hi}")));
        }
    }
    Ok(())
}

#[derive(Clone)]
pub(crate) struct TransformAsk {
    pub values: TransformValues,
    pub key: Option<f64>,
    pub remove_key: Option<f64>,
    /// With `remove_key`: only these of the keyframe's values go.
    pub only: Vec<String>,
    pub reset: bool,
}

pub(crate) fn transform(
    p: &Project,
    edit: &Edit,
    segs: &[TimelineSegment],
    target: &Target,
    ask: TransformAsk,
) -> Result<(Operation, String)> {
    let v = &ask.values;
    within("x", v.x, -100.0, 100.0)?;
    within("y", v.y, -100.0, 100.0)?;
    within("scale", v.scale, 1.0, 400.0)?;
    within("rotation", v.rotation, -360.0, 360.0)?;
    within("opacity", v.opacity, 0.0, 100.0)?;
    for (name, x) in [
        ("crop-left", v.crop_left),
        ("crop-right", v.crop_right),
        ("crop-top", v.crop_top),
        ("crop-bottom", v.crop_bottom),
    ] {
        within(name, x, 0.0, 50.0)?;
    }
    for (name, x) in [("key", ask.key), ("remove-key", ask.remove_key)] {
        if let Some(t) = x {
            check_finite(name, t)?;
        }
    }
    if ask.key.is_some() && ask.remove_key.is_some() {
        return Err(invalid("give --key or --remove-key, not both"));
    }
    if !ask.only.is_empty() && ask.remove_key.is_none() {
        return Err(invalid(
            "--only goes with --remove-key: it names the values to take out of that keyframe",
        ));
    }
    if ask.remove_key.is_some() && !v.is_empty() {
        return Err(invalid(
            "--remove-key takes no values: it only takes the keyframe away",
        ));
    }
    if ask.reset && !v.is_empty() {
        return Err(invalid(
            "--reset puts every value back to its default: give it without values",
        ));
    }
    let crop_or_blend = v.crop_left.is_some()
        || v.crop_right.is_some()
        || v.crop_top.is_some()
        || v.crop_bottom.is_some()
        || v.blend.is_some();
    if ask.key.is_some() && !ask.reset && crop_or_blend {
        return Err(invalid(
            "crop and blend can't be keyframed: give them without --key",
        ));
    }
    if v.is_empty() && ask.key.is_none() && ask.remove_key.is_none() && !ask.reset {
        return Err(invalid(
            "nothing to change: give a value (--x, --y, --scale, --rotation, --opacity, --crop-left/-right/-top/-bottom, --blend), --key, --remove-key or --reset",
        ));
    }
    let fps = render::choose_fps(p, edit);
    match target {
        Target::Piece(i) => transform_piece(p, edit, &segs[*i], fps, ask),
        Target::Item(r) => transform_item(p, r, fps, ask),
    }
}

fn check_crop(current: &Transform, v: &TransformValues) -> Result<()> {
    let mut t = current.clone();
    piece::set_values(&mut t, v);
    if t.crop.left + t.crop.right >= 100.0 || t.crop.top + t.crop.bottom >= 100.0 {
        return Err(invalid(
            "that crops the whole picture away: left and right, and top and bottom, must add up to less than 100",
        ));
    }
    Ok(())
}

/// The values to keyframe: those given, or (none given) the five animated
/// values as they are at that moment.
fn key_values(fx: &Effects, offset: f64, given: &TransformValues) -> TransformValues {
    if !given.is_empty() {
        return given.clone();
    }
    let t = piece::transform_at(fx, offset);
    TransformValues {
        x: Some(round3(t.x)),
        y: Some(round3(t.y)),
        scale: Some(round3(t.scale)),
        rotation: Some(round3(t.rotation)),
        opacity: Some(round3(t.opacity)),
        ..TransformValues::default()
    }
}

/// An output time inside `[start, end]` on the frame grid, as seconds from
/// `start`. Errors when it's outside.
fn offset_in(t: f64, (start, end): (f64, f64), fps: u32, what: &str) -> Result<f64> {
    if t < start - 0.001 || t > end + 0.001 {
        return Err(invalid(format!(
            "{} is outside {what}: it plays from {} to {}",
            clock(t),
            clock(start),
            clock(end)
        )));
    }
    let f = fps as f64;
    Ok(round3(
        (((t - start) * f).round() / f).clamp(0.0, end - start),
    ))
}

fn holds_any(v: &TransformValues, only: &[String]) -> bool {
    only.is_empty()
        || only.iter().any(|name| match name.as_str() {
            "x" => v.x.is_some(),
            "y" => v.y.is_some(),
            "scale" => v.scale.is_some(),
            "rotation" => v.rotation.is_some(),
            "opacity" => v.opacity.is_some(),
            _ => false,
        })
}

fn none_of(only: &[String], t: f64) -> crate::error::Error {
    not_found(format!(
        "the keyframe at {} holds no {}",
        clock(t),
        only.join(" or ")
    ))
}

/// The keyframe nearest `offset` (seconds), within one frame.
fn nearest_key(keys: &[(f64, TransformValues)], offset: f64, fps: u32) -> Option<f64> {
    keys.iter()
        .map(|(t, _)| *t)
        .filter(|t| (t - offset).abs() <= 1.0 / fps as f64 + 1e-6)
        .min_by(|a, b| (a - offset).abs().total_cmp(&(b - offset).abs()))
}

fn transform_piece(
    p: &Project,
    edit: &Edit,
    s: &TimelineSegment,
    fps: u32,
    ask: TransformAsk,
) -> Result<(Operation, String)> {
    not_a_freeze(s, "it takes the transform of the footage it holds")?;
    if ask.values.blend.as_deref().is_some_and(|b| b != "normal") {
        return Err(invalid(
            "blend modes mix a placed picture with what's under it; the main video sits on black. Use --item",
        ));
    }
    let fx = piece::piece_effects(edit, s);
    check_crop(&fx.transform, &ask.values)?;
    let name = name_of(p, &s.media_id)?;
    let reverse = fx.playback.reverse;
    let span = (s.out_start, s.out_end);
    let moments: Vec<(f64, SourcePoint)> = edit
        .keyframes
        .iter()
        .filter(|k| {
            k.at.media_id == s.media_id
                && k.at.time >= s.src_start - 0.0005
                && k.at.time <= s.src_end + 0.0005
        })
        .map(|k| (piece::key_offset(s, k.at.time, reverse), k.at.clone()))
        .collect();
    let moment_near = |offset: f64| {
        moments
            .iter()
            .filter(|(t, _)| (t - offset).abs() <= 1.0 / fps as f64 + 1e-6)
            .min_by(|a, b| (a.0 - offset).abs().total_cmp(&(b.0 - offset).abs()))
            .map(|(_, at)| at.clone())
    };
    let mut key_at = None;
    let mut remove_key = false;
    let mut values = ask.values.clone();
    if let Some(t) = ask.remove_key {
        let offset = offset_in(t, span, fps, "this piece")?;
        let at = moment_near(offset).ok_or_else(|| {
            not_found(format!(
                "there's no keyframe at {} on this piece of {name}",
                clock(t)
            ))
        })?;
        let held = edit
            .keyframes
            .iter()
            .find(|k| k.at == at)
            .is_some_and(|k| holds_any(&k.values, &ask.only));
        if !held {
            return Err(none_of(&ask.only, t));
        }
        key_at = Some(at);
        remove_key = true;
    } else if let (Some(t), false) = (ask.key, ask.reset) {
        let offset = offset_in(t, span, fps, "this piece")?;
        values = key_values(&fx, offset, &ask.values);
        key_at = Some(moment_near(offset).unwrap_or_else(|| SourcePoint {
            media_id: s.media_id.clone(),
            time: round3(piece::source_at_offset(s, offset, reverse)),
        }));
    }
    let removed = if ask.only.is_empty() {
        "a keyframe".to_string()
    } else {
        format!("{} from a keyframe", ask.only.join(", "))
    };
    let what = if remove_key {
        format!(
            "Removed {removed} of {name} at {}",
            clock(ask.remove_key.unwrap_or(0.0))
        )
    } else if ask.reset {
        format!("Reset the transform of {name} from {}", clock(s.out_start))
    } else if key_at.is_some() {
        format!("Keyframed {name} at {}", clock(ask.key.unwrap_or(0.0)))
    } else {
        format!("Transformed {name} from {}", clock(s.out_start))
    };
    Ok((
        Operation::SetTransform {
            range: Some(range_of(s)),
            item: None,
            values: Box::new(if remove_key {
                TransformValues::default()
            } else {
                values
            }),
            key_at,
            key_offset: None,
            remove_key,
            only: if remove_key {
                ask.only.clone()
            } else {
                Vec::new()
            },
            reset: ask.reset,
            clear_keys: ask.reset && ask.key.is_some(),
        },
        what,
    ))
}

fn transform_item(
    p: &Project,
    r: &Resolved,
    fps: u32,
    ask: TransformAsk,
) -> Result<(Operation, String)> {
    let media = p.media(&r.placed.media_id)?;
    let name = name_of(p, &r.placed.media_id)?;
    if media.kind == MediaKind::Audio {
        return Err(invalid(format!(
            "{name} is sound: it has no picture to transform"
        )));
    }
    let fx = piece::placed_effects(&r.placed);
    check_crop(&fx.transform, &ask.values)?;
    let span = (r.out_start, r.out_end);
    let mut key_offset = None;
    let mut remove_key = false;
    let mut values = ask.values.clone();
    if let Some(t) = ask.remove_key {
        let offset = offset_in(t, span, fps, &name)?;
        let at = nearest_key(&fx.keys, offset, fps)
            .ok_or_else(|| not_found(format!("there's no keyframe at {} on {name}", clock(t))))?;
        let held = fx
            .keys
            .iter()
            .any(|(k, v)| *k == at && holds_any(v, &ask.only));
        if !held {
            return Err(none_of(&ask.only, t));
        }
        key_offset = Some(at);
        remove_key = true;
    } else if let (Some(t), false) = (ask.key, ask.reset) {
        let offset = offset_in(t, span, fps, &name)?;
        values = key_values(&fx, offset, &ask.values);
        key_offset = Some(nearest_key(&fx.keys, offset, fps).unwrap_or(offset));
    }
    let removed = if ask.only.is_empty() {
        "a keyframe".to_string()
    } else {
        format!("{} from a keyframe", ask.only.join(", "))
    };
    let what = if remove_key {
        format!("Removed {removed} of {name}")
    } else if ask.reset {
        format!("Reset the transform of {name}")
    } else if key_offset.is_some() {
        format!("Keyframed {name} at {}", clock(ask.key.unwrap_or(0.0)))
    } else {
        format!("Transformed {name}")
    };
    Ok((
        Operation::SetTransform {
            range: None,
            item: Some(r.placed.id.clone()),
            values: Box::new(if remove_key {
                TransformValues::default()
            } else {
                values
            }),
            key_at: None,
            key_offset,
            remove_key,
            only: if remove_key {
                ask.only.clone()
            } else {
                Vec::new()
            },
            reset: ask.reset,
            clear_keys: ask.reset && ask.key.is_some(),
        },
        what,
    ))
}

/// A placed sound's fades (`fade_in`, `fade_out`) are in seconds, its dip
/// under speech (`duck`) in dB (0 turns it off). Fades longer than the sound
/// plays share that length.
pub(crate) fn gain(
    p: &Project,
    segs: &[TimelineSegment],
    target: &Target,
    db: Option<f64>,
    (fade_in, fade_out): (Option<f64>, Option<f64>),
    duck: Option<f64>,
) -> Result<(Operation, String)> {
    if db.is_none() && fade_in.is_none() && fade_out.is_none() && duck.is_none() {
        return Err(invalid("give --db, --fade-in, --fade-out or --duck"));
    }
    within("db", db, -60.0, 12.0)?;
    within("fade-in", fade_in, 0.0, 600.0)?;
    within("fade-out", fade_out, 0.0, 600.0)?;
    within("duck", duck, -40.0, 0.0)?;
    match target {
        Target::Piece(i) => {
            let s = &segs[*i];
            not_a_freeze(s, "it's silent")?;
            if fade_in.is_some() || fade_out.is_some() {
                return Err(invalid(
                    "fades are for sound placed on a sound track (--item); the main video's sound blends at cuts with `audio --crossfade-frames` or `audio-cut`",
                ));
            }
            if duck.is_some() {
                return Err(invalid(
                    "--duck is for sound placed on a sound track (--item), such as music: it dips while the main video's words play",
                ));
            }
            let Some(db) = db else {
                return Err(invalid("give --db"));
            };
            let db = round3(db);
            let name = name_of(p, &s.media_id)?;
            Ok((
                Operation::SetGain {
                    range: Some(range_of(s)),
                    item: None,
                    db,
                    fade_in: None,
                    fade_out: None,
                    duck_db: None,
                },
                format!(
                    "Set the volume of {name} from {} to {db:+.1} dB",
                    clock(s.out_start)
                ),
            ))
        }
        Target::Item(r) => {
            let name = name_of(p, &r.placed.media_id)?;
            if p.media(&r.placed.media_id)?.kind != MediaKind::Audio {
                return Err(invalid(format!(
                    "{name} is a picture: only sound on an audio track has a volume here"
                )));
            }
            let db = round3(db.unwrap_or(r.placed.gain_db));
            let length = (r.out_end - r.out_start).max(0.0);
            let mut fin = fade_in.unwrap_or(r.placed.fade_in);
            let mut fout = fade_out.unwrap_or(r.placed.fade_out);
            if fin + fout > length && fin + fout > 0.0 {
                let k = length / (fin + fout);
                fin *= k;
                fout *= k;
            }
            let duck = duck.map(round3);
            let what = match (fade_in, fade_out, duck) {
                (None, None, Some(d)) if d < 0.0 => format!("Dip {name} {d:.0} dB under speech"),
                (None, None, Some(_)) => format!("Stop {name} dipping under speech"),
                (None, None, None) => format!("Set the volume of {name} to {db:+.1} dB"),
                _ => format!("Fade {name} in over {fin:.1} s and out over {fout:.1} s"),
            };
            Ok((
                Operation::SetGain {
                    range: None,
                    item: Some(r.placed.id.clone()),
                    db,
                    fade_in: (fade_in.is_some() || fin != r.placed.fade_in).then(|| round3(fin)),
                    fade_out: (fade_out.is_some() || fout != r.placed.fade_out)
                        .then(|| round3(fout)),
                    duck_db: duck,
                },
                what,
            ))
        }
    }
}

/// Inside a freeze frame, it changes that freeze's length.
pub(crate) fn freeze(
    p: &Project,
    edit: &Edit,
    segs: &[TimelineSegment],
    at: f64,
    seconds: f64,
) -> Result<(Operation, String)> {
    check_finite("at", at)?;
    within("seconds", Some(seconds), 0.1, 10.0)?;
    let s = &segs[piece_at(segs, at)?];
    let name = name_of(p, &s.media_id)?;
    let fps = render::choose_fps(p, edit);
    let anchor = if s.freeze {
        piece::freeze_of(edit, s, fps)
            .map(|f| f.at.clone())
            .ok_or_else(|| conflict("this freeze frame isn't in the edit any more"))?
    } else {
        if piece::piece_effects(edit, s).playback.reverse {
            return Err(invalid(format!(
                "this piece of {name} plays backwards: freeze frames go on pieces that play forwards"
            )));
        }
        let offset = offset_in(at, (s.out_start, s.out_end), fps, "this piece")?;
        SourcePoint {
            media_id: s.media_id.clone(),
            time: round3(s.src_at(s.out_start + offset)),
        }
    };
    let seconds = round3(seconds);
    Ok((
        Operation::InsertFreeze {
            at: anchor,
            seconds,
        },
        format!("Froze {name} at {} for {seconds:.1} s", clock(at)),
    ))
}

/// Values left out keep theirs.
pub(crate) struct SpeedAsk {
    pub percent: Option<f64>,
    pub ramp_to: Option<f64>,
    pub reverse: Option<bool>,
    pub smooth: Option<bool>,
    pub keep_pitch: Option<bool>,
    pub ripple: bool,
}

fn playback_with(current: &Playback, ask: &SpeedAsk, speed: f64) -> Playback {
    let ramp_to = match ask.ramp_to {
        Some(0.0) => None,
        Some(r) => Some(round3(r / 100.0)),
        None => current.ramp_to,
    }
    .filter(|to| (to - speed).abs() > 1e-6);
    Playback {
        reverse: ask.reverse.unwrap_or(current.reverse),
        ramp_to,
        smooth: ask.smooth.unwrap_or(current.smooth),
        keep_pitch: ask.keep_pitch.unwrap_or(current.keep_pitch),
    }
}

/// The change `speed` makes, a summary, how long it plays now, and warnings.
pub(crate) fn speed(
    p: &Project,
    edit: &Edit,
    segs: &[TimelineSegment],
    target: &Target,
    ask: &SpeedAsk,
) -> Result<(Operation, String, f64, Vec<String>)> {
    within("percent", ask.percent, 10.0, 400.0)?;
    if ask.ramp_to != Some(0.0) {
        within("ramp-to", ask.ramp_to, 10.0, 400.0)?;
    }
    if ask.percent.is_none()
        && ask.ramp_to.is_none()
        && ask.reverse.is_none()
        && ask.smooth.is_none()
        && ask.keep_pitch.is_none()
    {
        return Err(invalid(
            "nothing to change: give --percent, --ramp-to, --reverse, --smooth or --keep-pitch",
        ));
    }
    match target {
        Target::Piece(i) => speed_piece(p, edit, &segs[*i], ask),
        Target::Item(r) => speed_item(p, edit, segs, r, ask),
    }
}

fn speed_piece(
    p: &Project,
    edit: &Edit,
    s: &TimelineSegment,
    ask: &SpeedAsk,
) -> Result<(Operation, String, f64, Vec<String>)> {
    not_a_freeze(s, "it has no speed")?;
    let name = name_of(p, &s.media_id)?;
    let mid = (s.src_start + s.src_end) / 2.0;
    let current_speed = edit::speed_at(edit, &s.media_id, mid);
    let current = piece::look_at(edit, &s.media_id, mid)
        .map(|l| l.playback.clone())
        .unwrap_or_default();
    let speed = ask
        .percent
        .map(|x| round3(x / 100.0))
        .unwrap_or(current_speed);
    let playback = playback_with(&current, ask, speed);
    let mut steps = Vec::new();
    if ask.percent.is_some() {
        steps.push(Operation::SetSpeed {
            media_id: s.media_id.clone(),
            start: s.src_start,
            end: s.src_end,
            speed,
        });
    }
    if playback != current {
        steps.push(Operation::SetPlayback {
            range: Some(range_of(s)),
            item: None,
            playback: playback.clone(),
        });
    }
    if steps.is_empty() {
        return Err(invalid(format!(
            "this piece of {name} already plays that way"
        )));
    }
    let mut warnings = Vec::new();
    let footage = s.src_end - s.src_start;
    if playback.reverse && footage > 10.0 {
        warnings.push(format!(
            "playing {footage:.1} s backwards holds the whole piece in memory while it renders, so it renders slowly; split it first to keep that short"
        ));
    }
    if playback.smooth && speed >= 1.0 && playback.ramp_to.is_none_or(|to| to >= 1.0) {
        warnings.push("smooth slow motion only changes pieces slower than 100%".to_string());
    }
    let what = format!(
        "Played {name} from {} {}",
        clock(s.out_start),
        describe(speed, &playback)
    );
    Ok((as_one("Speed", steps), what, s.out_len(), warnings))
}

fn describe(speed: f64, playback: &Playback) -> String {
    let mut text = match playback.ramp_to {
        Some(to) => format!("ramping from {:.0}% to {:.0}%", speed * 100.0, to * 100.0),
        None => format!("at {:.0}%", speed * 100.0),
    };
    if playback.reverse {
        text.push_str(", backwards");
    }
    if playback.smooth {
        text.push_str(", smooth");
    }
    if !playback.keep_pitch {
        text.push_str(", pitch following the speed");
    }
    text
}

fn speed_item(
    p: &Project,
    edit: &Edit,
    segs: &[TimelineSegment],
    r: &Resolved,
    ask: &SpeedAsk,
) -> Result<(Operation, String, f64, Vec<String>)> {
    let media = p.media(&r.placed.media_id)?.clone();
    let name = name_of(p, &r.placed.media_id)?;
    if media.kind == MediaKind::Image {
        return Err(invalid(format!(
            "{name} is a still: it has no speed. Trim it to change how long it shows"
        )));
    }
    if ask.ramp_to.is_some_and(|x| x != 0.0) {
        return Err(invalid(
            "a speed ramp works on a piece of the main video (--at) for now",
        ));
    }
    let item: &Placed = &r.placed;
    let speed = ask.percent.map(|x| round3(x / 100.0)).unwrap_or(item.speed);
    let playback = playback_with(&item.playback, ask, speed);
    let mut steps = Vec::new();
    if ask.percent.is_some() {
        let room = (media.info.duration - item.src_in) / speed;
        let length = round3((item.length * item.speed / speed).min(room).max(0.1));
        steps.push(Operation::SetPlaced {
            id: item.id.clone(),
            at: None,
            src_in: None,
            length: Some(length),
            speed: Some(speed),
            gain_db: None,
        });
        let moved = length - item.length;
        if ask.ripple && moved.abs() > 0.0005 {
            steps.extend(shift_after(
                edit,
                segs,
                &item.track,
                &item.id,
                r.out_end,
                moved,
            ));
        }
    }
    if playback != item.playback {
        steps.push(Operation::SetPlayback {
            range: None,
            item: Some(item.id.clone()),
            playback: playback.clone(),
        });
    }
    if steps.is_empty() {
        return Err(invalid(format!("{name} already plays that way")));
    }
    let mut warnings = Vec::new();
    let footage = item.length * item.speed;
    if playback.reverse && footage > 10.0 {
        warnings.push(format!(
            "playing {footage:.1} s backwards holds it all in memory while it renders, so it renders slowly"
        ));
    }
    let what = format!("Played {name} {}", describe(speed, &playback));
    Ok((
        as_one("Speed", steps),
        what,
        r.out_end - r.out_start,
        warnings,
    ))
}

/// How long the piece that was at `range` (or item `item`) plays in an edit.
pub(crate) fn length_in(
    p: &Project,
    edit: &Edit,
    range: Option<&TimeRange>,
    item: Option<&str>,
) -> f64 {
    let segs = render::segments(p, edit);
    if let Some(id) = item {
        return placed_now(edit, &segs, id)
            .map(|r| round3(r.out_end - r.out_start))
            .unwrap_or(0.0);
    }
    let Some(r) = range else {
        return 0.0;
    };
    round3(
        segs.iter()
            .filter(|s| {
                let mid = (s.src_start + s.src_end) / 2.0;
                !s.freeze && s.media_id == r.media_id && mid > r.start && mid < r.end
            })
            .map(TimelineSegment::out_len)
            .sum(),
    )
}

pub(crate) fn preview(edit: &Edit, op: &Operation) -> Edit {
    let mut after = edit.clone();
    edit::apply_operation(&mut after, "preview", op);
    after
}

pub(crate) fn dry_run(p: &Project, edit: &Edit, op: &Operation, extra: Value) -> Result<Value> {
    edit::check_unlocked(edit, op)?;
    let after = preview(edit, op);
    let mut out = json!({
        "dry_run": true,
        "operation": op,
        "planned_duration": render::snapped_duration(p, &after),
    });
    if let (Some(o), Some(e)) = (out.as_object_mut(), extra.as_object()) {
        for (k, v) in e {
            o.insert(k.clone(), v.clone());
        }
    }
    Ok(out)
}

pub(crate) fn speed_subject(op: &Operation) -> (Option<TimeRange>, Option<String>) {
    let first = match op {
        Operation::Steps { steps, .. } => steps.first(),
        other => Some(other),
    };
    match first {
        Some(Operation::SetSpeed {
            media_id,
            start,
            end,
            ..
        }) => (
            Some(TimeRange {
                media_id: media_id.clone(),
                start: *start,
                end: *end,
            }),
            None,
        ),
        Some(Operation::SetPlayback { range, item, .. }) => (range.clone(), item.clone()),
        Some(Operation::SetPlaced { id, .. }) => (None, Some(id.clone())),
        _ => (None, None),
    }
}

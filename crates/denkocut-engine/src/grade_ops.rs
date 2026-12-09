// SPDX-License-Identifier: AGPL-3.0-only
//! Reads the project (and a user's LUT file, to check it), writes nothing.

use std::path::{Path, PathBuf};

use schemars::JsonSchema;
use serde::Deserialize;

use crate::error::{invalid, not_found, Result};
use crate::grade::{
    grade_at, CurveSet, Grade, GradeChange, HslSet, HslShift, SkinTone, Vignette, Wheel, WheelSet,
    CHANNELS, RANGES, ZONES,
};
use crate::model::{Edit, MediaKind, Operation, TimeRange, TimelineSegment};
use crate::piece_ops::{self, name_of, Target};
use crate::project::Project;
use crate::timeline_ops::{check_finite, piece_at, placed_now};
use crate::util::{clock, round3};

/// A starting look.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
#[schemars(inline)]
pub enum LookChoice {
    Natural,
    Warm,
    Cool,
    Punchy,
    Muted,
    Film,
    None,
}

impl LookChoice {
    fn name(self) -> &'static str {
        match self {
            LookChoice::Natural => "natural",
            LookChoice::Warm => "warm",
            LookChoice::Cool => "cool",
            LookChoice::Punchy => "punchy",
            LookChoice::Muted => "muted",
            LookChoice::Film => "film",
            LookChoice::None => "none",
        }
    }
}

/// How footage was recorded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
#[schemars(inline)]
pub enum ColorSpaceChoice {
    Rec709,
    Slog3,
    Vlog,
    Clog3,
    Logc3,
    Flog,
    Hlg,
    Pq,
}

impl ColorSpaceChoice {
    fn name(self) -> &'static str {
        match self {
            ColorSpaceChoice::Rec709 => "rec709",
            ColorSpaceChoice::Slog3 => "slog3",
            ColorSpaceChoice::Vlog => "vlog",
            ColorSpaceChoice::Clog3 => "clog3",
            ColorSpaceChoice::Logc3 => "logc3",
            ColorSpaceChoice::Flog => "flog",
            ColorSpaceChoice::Hlg => "hlg",
            ColorSpaceChoice::Pq => "pq",
        }
    }
}

/// What a LUT is made for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
#[schemars(inline)]
pub enum LutInputChoice {
    Rec709,
    Camera,
}

impl LutInputChoice {
    fn name(self) -> &'static str {
        match self {
            LutInputChoice::Rec709 => "rec709",
            LutInputChoice::Camera => "camera",
        }
    }
}

pub(crate) enum Place {
    /// A piece of the main video (index into the timeline).
    Piece(usize),
    Item(Box<crate::layout::Resolved>),
    /// Every piece of a clip.
    Media(String),
}

pub(crate) fn place(
    p: &Project,
    edit: &Edit,
    segs: &[TimelineSegment],
    at: Option<f64>,
    item: &Option<String>,
    media: &Option<String>,
) -> Result<Place> {
    let given = [at.is_some(), item.is_some(), media.is_some()];
    if given.iter().filter(|g| **g).count() != 1 {
        return Err(invalid(
            "give one of --at (a time inside a piece of the main video), --item (a placed picture's id) or --media (every piece of a clip)",
        ));
    }
    if let Some(m) = media {
        let found = p.media(m)?;
        if found.kind != MediaKind::Video || found.info.is_still_image {
            return Err(invalid(format!(
                "{m} isn't a video of the main video. Grade a placed picture with --item"
            )));
        }
        if !edit.clips.iter().any(|c| &c.media_id == m)
            && !edit.inserts.iter().any(|i| &i.media_id == m)
        {
            return Err(not_found(format!("{m} isn't in the main video")));
        }
        return Ok(Place::Media(m.clone()));
    }
    match piece_ops::target(edit, segs, at, item)? {
        Target::Piece(i) if segs[i].freeze => Err(invalid(format!(
            "that's a freeze frame: it shows the grade of the footage it holds. Grade the piece it holds, before {}",
            clock(segs[i].out_start)
        ))),
        Target::Piece(i) => Ok(Place::Piece(i)),
        Target::Item(r) => {
            if p.media(&r.placed.media_id)?.kind == MediaKind::Audio {
                return Err(invalid(format!(
                    "{} is a sound: only pictures have a grade",
                    r.placed.id
                )));
            }
            Ok(Place::Item(r))
        }
    }
}

/// The grade a place has now: a piece's (its middle), a placed picture's,
/// or the first piece of a clip.
pub(crate) fn current(edit: &Edit, segs: &[TimelineSegment], place: &Place) -> Grade {
    match place {
        Place::Piece(i) => {
            let s = &segs[*i];
            grade_at(edit, &s.media_id, mid(s))
        }
        Place::Item(r) => r.placed.grade.clone(),
        Place::Media(m) => match segs.iter().find(|s| &s.media_id == m) {
            Some(s) => grade_at(edit, m, mid(s)),
            None => grade_at(edit, m, 0.0),
        },
    }
}

fn mid(s: &TimelineSegment) -> f64 {
    if s.freeze {
        s.src_start
    } else {
        (s.src_start + s.src_end) / 2.0
    }
}

pub(crate) fn media_of<'a>(segs: &'a [TimelineSegment], place: &'a Place) -> &'a str {
    match place {
        Place::Piece(i) => &segs[*i].media_id,
        Place::Item(r) => &r.placed.media_id,
        Place::Media(m) => m,
    }
}

#[derive(Debug, Default)]
pub(crate) struct GradeAsk {
    pub look: Option<LookChoice>,
    pub look_strength: Option<f64>,
    pub exposure: Option<f64>,
    pub contrast: Option<f64>,
    pub saturation: Option<f64>,
    pub temperature: Option<f64>,
    pub tint: Option<f64>,
    pub highlights: Option<f64>,
    pub shadows: Option<f64>,
    pub whites: Option<f64>,
    pub blacks: Option<f64>,
    pub vibrance: Option<f64>,
    pub wheel: Vec<String>,
    pub curve: Vec<String>,
    pub hsl: Vec<String>,
    pub skin_protect: Option<bool>,
    pub skin: Option<String>,
    pub density: Option<f64>,
    pub rolloff: Option<bool>,
    pub denoise: Option<f64>,
    pub clarity: Option<f64>,
    pub face_exposure: Option<f64>,
    pub background_exposure: Option<f64>,
    pub vignette: Option<String>,
    pub sharpen: Option<f64>,
    pub grain: Option<f64>,
    pub fade: Option<f64>,
    pub color_space: Option<ColorSpaceChoice>,
    pub lut: Option<String>,
    pub lut_input: Option<LutInputChoice>,
    pub intensity: Option<f64>,
    pub copy_from_at: Option<f64>,
    pub copy_from_item: Option<String>,
    pub reset: bool,
}

fn within(name: &str, value: Option<f64>, lo: f64, hi: f64) -> Result<Option<f64>> {
    match value {
        Some(x) if !x.is_finite() || x < lo || x > hi => {
            Err(invalid(format!("--{name} must be between {lo} and {hi}")))
        }
        other => Ok(other.map(round3)),
    }
}

/// "1.5,-2,0" as numbers, each within `lo..=hi`.
fn numbers(name: &str, text: &str, lo: f64, hi: f64) -> Result<Vec<f64>> {
    text.split(',')
        .map(|t| {
            let x: f64 = t
                .trim()
                .parse()
                .map_err(|_| invalid(format!("--{name}: '{t}' isn't a number")))?;
            if !x.is_finite() || x < lo || x > hi {
                return Err(invalid(format!("--{name}: {x} is outside {lo} to {hi}")));
            }
            Ok(round3(x))
        })
        .collect()
}

/// "shadows:0.1,-0.05,0".
fn parse_wheel(text: &str) -> Result<WheelSet> {
    let (zone, rest) = text.split_once(':').ok_or_else(|| {
        invalid(format!(
            "--wheel '{text}' should look like shadows:0.1,-0.05,0 (shadows, midtones or highlights, then x,y,l from -1 to 1)"
        ))
    })?;
    let zone = zone.trim().to_lowercase();
    if !ZONES.contains(&zone.as_str()) {
        return Err(invalid(format!(
            "--wheel: '{zone}' isn't a wheel; use shadows, midtones or highlights"
        )));
    }
    let v = numbers("wheel", rest, -1.0, 1.0)?;
    if v.len() != 3 {
        return Err(invalid("--wheel takes three numbers: x,y,l"));
    }
    Ok(WheelSet {
        zone,
        wheel: Wheel {
            x: v[0],
            y: v[1],
            l: v[2],
        },
    })
}

/// "luma:25/20,75/80" (or "red:" to make it straight).
fn parse_curve(text: &str) -> Result<CurveSet> {
    let (channel, rest) = text.split_once(':').ok_or_else(|| {
        invalid(format!(
            "--curve '{text}' should look like luma:25/20,75/80 (luma, red, green or blue, then in/out points from 0 to 100)"
        ))
    })?;
    let channel = channel.trim().to_lowercase();
    if !CHANNELS.contains(&channel.as_str()) {
        return Err(invalid(format!(
            "--curve: '{channel}' isn't a curve; use luma, red, green or blue"
        )));
    }
    let mut points: Vec<[f64; 2]> = Vec::new();
    for pair in rest.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        let (x, y) = pair
            .split_once('/')
            .ok_or_else(|| invalid(format!("--curve: '{pair}' should be in/out, like 25/20")))?;
        let v = numbers("curve", &format!("{x},{y}"), 0.0, 100.0)?;
        if points.iter().any(|p| (p[0] - v[0]).abs() < 1e-6) {
            return Err(invalid(format!(
                "--curve: two points at {} in; give each input once",
                v[0]
            )));
        }
        points.push([v[0], v[1]]);
    }
    if points.len() > 16 {
        return Err(invalid("--curve takes at most 16 points"));
    }
    points.sort_by(|a, b| a[0].total_cmp(&b[0]));
    Ok(CurveSet { channel, points })
}

/// "reds:10,-20,5".
fn parse_hsl(text: &str) -> Result<HslSet> {
    let (range, rest) = text.split_once(':').ok_or_else(|| {
        invalid(format!(
            "--hsl '{text}' should look like reds:10,-20,5 (a colour range, then hue -30 to 30, saturation and luminance -100 to 100)"
        ))
    })?;
    let range = range.trim().to_lowercase();
    if !RANGES.iter().any(|(r, _)| *r == range) {
        return Err(invalid(format!(
            "--hsl: '{range}' isn't a colour range; use reds, oranges, yellows, greens, cyans, blues, purples or magentas"
        )));
    }
    let v = numbers("hsl", rest, -100.0, 100.0)?;
    if v.len() != 3 {
        return Err(invalid(
            "--hsl takes three numbers: hue,saturation,luminance",
        ));
    }
    if v[0].abs() > 30.0 {
        return Err(invalid(
            "--hsl: the hue shift must be between -30 and 30 degrees",
        ));
    }
    Ok(HslSet {
        range,
        shift: HslShift {
            h: v[0],
            s: v[1],
            l: v[2],
        },
    })
}

/// "40" or "40,60,80": amount, feather, roundness (the last two 50 when
/// left out).
fn parse_vignette(text: &str) -> Result<Vignette> {
    let v = numbers("vignette", text, 0.0, 100.0)?;
    if v.is_empty() || v.len() > 3 {
        return Err(invalid(
            "--vignette takes amount,feather,roundness (0 to 100 each)",
        ));
    }
    Ok(Vignette {
        amount: v[0],
        feather: v.get(1).copied().unwrap_or(50.0),
        roundness: v.get(2).copied().unwrap_or(50.0),
    })
}

/// "0.3,10,-4": skin exposure (stops), saturation and hue (degrees).
fn parse_skin(text: &str) -> Result<SkinTone> {
    let wrong = || {
        invalid("--skin takes exposure,saturation,hue (stops -2 to 2, -100 to 100, degrees -30 to 30), e.g. 0.3,0,0")
    };
    let v = numbers("skin", text, -100.0, 100.0)?;
    if v.len() != 3 || v[0].abs() > 2.0 || v[2].abs() > 30.0 {
        return Err(wrong());
    }
    Ok(SkinTone {
        exposure: v[0],
        saturation: v[1],
        hue: v[2],
    })
}

/// Relative to the project folder when it's inside it, absolute otherwise.
/// A relative path is looked for from the current folder, then the project
/// folder.
fn resolve_lut(p: &Project, text: &str) -> Result<String> {
    if text.trim().eq_ignore_ascii_case("none") {
        return Ok("none".into());
    }
    let given = PathBuf::from(text.trim());
    let path = if given.is_absolute() {
        given
    } else {
        let here = std::env::current_dir().map(|d| d.join(&given)).ok();
        match here.filter(|h| h.is_file()) {
            Some(h) => h,
            None => p.root.join(&given),
        }
    };
    if !path.is_file() {
        return Err(invalid(format!("the LUT {} doesn't exist", path.display())));
    }
    crate::lut::read_user_lut(&path)?;
    Ok(stored_path(&p.root, &path))
}

fn stored_path(root: &Path, path: &Path) -> String {
    let clean = |p: &Path| -> PathBuf { p.components().collect() };
    let (root, path) = (clean(root), clean(path));
    match path.strip_prefix(&root) {
        Ok(rel) if !rel.as_os_str().is_empty() => rel.to_string_lossy().replace('\\', "/"),
        _ => path.display().to_string(),
    }
}

/// The places `--track` names: every clip of the main video for V1 or A1
/// (whole clips, so footage brought back later has the grade too), or every
/// picture placed on another track.
fn track_places(
    p: &Project,
    edit: &Edit,
    segs: &[TimelineSegment],
    track: &str,
) -> Result<Vec<Place>> {
    let mut out: Vec<Place> = Vec::new();
    for target in piece_ops::track_targets(edit, segs, track)? {
        match target {
            Target::Piece(i) => {
                let m = &segs[i].media_id;
                let found = p.media(m)?;
                let picture = found.kind == MediaKind::Video && !found.info.is_still_image;
                let listed = out.iter().any(|x| matches!(x, Place::Media(id) if id == m));
                if picture && !listed {
                    out.push(Place::Media(m.clone()));
                }
            }
            Target::Item(r) => {
                if p.media(&r.placed.media_id)?.kind != MediaKind::Audio {
                    out.push(Place::Item(r));
                }
            }
        }
    }
    if out.is_empty() {
        return Err(invalid(format!(
            "{} has no pictures to grade",
            track.to_uppercase()
        )));
    }
    Ok(out)
}

pub(crate) fn places(
    p: &Project,
    edit: &Edit,
    segs: &[TimelineSegment],
    (at, item, media): (&[f64], &[String], &[String]),
    track: &Option<String>,
) -> Result<Vec<Place>> {
    let nothing_else = at.is_empty() && item.is_empty() && media.is_empty();
    match track {
        Some(t) if nothing_else => return track_places(p, edit, segs, t),
        Some(_) => {
            return Err(invalid(
                "give --track (every clip on a track) on its own, or --at, --item and --media",
            ))
        }
        None => {}
    }
    if nothing_else {
        return Err(invalid(
            "give --at (a time inside a piece of the main video), --item (a placed picture's id) or --media (every piece of a clip); repeat them to grade several in one change",
        ));
    }
    let mut out = Vec::new();
    for t in at {
        out.push(place(p, edit, segs, Some(*t), &None, &None)?);
    }
    for id in item {
        out.push(place(p, edit, segs, None, &Some(id.clone()), &None)?);
    }
    for m in media {
        out.push(place(p, edit, segs, None, &None, &Some(m.clone()))?);
    }
    Ok(out)
}

struct Asked {
    change: GradeChange,
    /// It starts from as shot.
    reset: bool,
    /// The grade it copies ("talking.mp4 at 0:05.00"), and the values given
    /// to go on top of it.
    copy: Option<(String, GradeChange)>,
}

fn asked_change(
    p: &Project,
    edit: &Edit,
    segs: &[TimelineSegment],
    ask: GradeAsk,
) -> Result<Asked> {
    let given = GradeChange {
        look: ask.look.map(|l| l.name().to_string()),
        look_strength: within("look-strength", ask.look_strength, 0.0, 100.0)?,
        exposure: within("exposure", ask.exposure, -4.0, 4.0)?,
        contrast: within("contrast", ask.contrast, -100.0, 100.0)?,
        saturation: within("saturation", ask.saturation, -100.0, 100.0)?,
        temperature: within("temperature", ask.temperature, -100.0, 100.0)?,
        tint: within("tint", ask.tint, -100.0, 100.0)?,
        highlights: within("highlights", ask.highlights, -100.0, 100.0)?,
        shadows: within("shadows", ask.shadows, -100.0, 100.0)?,
        whites: within("whites", ask.whites, -100.0, 100.0)?,
        blacks: within("blacks", ask.blacks, -100.0, 100.0)?,
        vibrance: within("vibrance", ask.vibrance, -100.0, 100.0)?,
        wheels: ask
            .wheel
            .iter()
            .map(|w| parse_wheel(w))
            .collect::<Result<_>>()?,
        curves: ask
            .curve
            .iter()
            .map(|c| parse_curve(c))
            .collect::<Result<_>>()?,
        hsl: ask
            .hsl
            .iter()
            .map(|h| parse_hsl(h))
            .collect::<Result<_>>()?,
        skin_protect: ask.skin_protect,
        skin: ask.skin.as_deref().map(parse_skin).transpose()?,
        density: within("density", ask.density, 0.0, 100.0)?,
        rolloff: ask.rolloff,
        denoise: within("denoise", ask.denoise, 0.0, 100.0)?,
        clarity: within("clarity", ask.clarity, 0.0, 100.0)?,
        face_exposure: within("face-exposure", ask.face_exposure, -2.0, 2.0)?,
        background_exposure: within("background-exposure", ask.background_exposure, -2.0, 2.0)?,
        vignette: ask.vignette.as_deref().map(parse_vignette).transpose()?,
        sharpen: within("sharpen", ask.sharpen, 0.0, 100.0)?,
        grain: within("grain", ask.grain, 0.0, 100.0)?,
        fade: within("fade", ask.fade, 0.0, 100.0)?,
        color_space: ask.color_space.map(|c| c.name().to_string()),
        lut: ask.lut.as_deref().map(|l| resolve_lut(p, l)).transpose()?,
        lut_input: ask.lut_input.map(|l| l.name().to_string()),
        intensity: within("intensity", ask.intensity, 0.0, 100.0)?,
    };
    let (source, from) = match (ask.copy_from_at, &ask.copy_from_item) {
        (Some(_), Some(_)) => {
            return Err(invalid("give --copy-from-at or --copy-from-item, not both"))
        }
        (Some(t), None) => {
            check_finite("copy-from-at", t)?;
            let s = &segs[piece_at(segs, t)?];
            let from = format!("{} at {}", name_of(p, &s.media_id)?, clock(t));
            (Some(grade_at(edit, &s.media_id, mid(s))), Some(from))
        }
        (None, Some(id)) => {
            let r = placed_now(edit, segs, id)?;
            let from = name_of(p, &r.placed.media_id)?;
            (Some(r.placed.grade.clone()), Some(from))
        }
        (None, None) => (None, None),
    };
    if given.is_empty() && !ask.reset && source.is_none() {
        return Err(invalid(
            "nothing to change: give a value (--look, --look-strength, --exposure, --contrast, --saturation, --temperature, --tint, --highlights, --shadows, --whites, --blacks, --vibrance, --wheel, --curve, --hsl, --skin-protect, --skin, --density, --rolloff, --denoise, --clarity, --face-exposure, --background-exposure, --vignette, --sharpen, --grain, --fade, --color-space, --lut, --lut-input, --intensity), --copy-from-at, --copy-from-item or --reset",
        ));
    }
    Ok(match (source, from) {
        // A copy is the whole source grade, from as shot, then what's given.
        (Some(g), Some(from)) => Asked {
            change: GradeChange::from_grade(&g).then(&given),
            reset: true,
            copy: Some((from, given)),
        },
        _ => Asked {
            change: given,
            reset: ask.reset,
            copy: None,
        },
    })
}

fn set_grade(
    segs: &[TimelineSegment],
    place: &Place,
    change: &GradeChange,
    reset: bool,
) -> Operation {
    let (range, media, item) = match place {
        Place::Piece(i) => {
            let s = &segs[*i];
            (
                Some(TimeRange {
                    media_id: s.media_id.clone(),
                    start: s.src_start,
                    end: s.src_end,
                }),
                None,
                None,
            )
        }
        Place::Media(m) => (None, Some(m.clone()), None),
        Place::Item(r) => (None, None, Some(r.placed.id.clone())),
    };
    Operation::SetGrade {
        range,
        media,
        item,
        grade: Box::new(change.clone()),
        reset,
    }
}

/// Several places, or a copied grade, take one list of steps with a
/// `SetGrade` for each place, so one undo takes it all back, and a short
/// label, as a copy sets every value of a grade.
pub(crate) fn grade_op(
    p: &Project,
    edit: &Edit,
    segs: &[TimelineSegment],
    places: &[Place],
    ask: GradeAsk,
) -> Result<(Operation, String)> {
    let Asked {
        change,
        reset,
        copy,
    } = asked_change(p, edit, segs, ask)?;
    let mut steps: Vec<Operation> = Vec::new();
    for place in places {
        let op = set_grade(segs, place, &change, reset);
        if !steps.contains(&op) {
            steps.push(op);
        }
    }
    if let (None, [op]) = (&copy, steps.as_slice()) {
        let what = match &places[0] {
            Place::Piece(i) => {
                let s = &segs[*i];
                crate::grade::summarize(op).replacen(
                    "the main video",
                    &format!("{} from {}", name_of(p, &s.media_id)?, clock(s.out_start)),
                    1,
                )
            }
            _ => crate::grade::summarize(op),
        };
        return Ok((op.clone(), what));
    }
    let n = steps.len();
    let clips = format!("{n} clips");
    let label = match copy {
        Some((from, given)) => {
            let onto = if n == 1 {
                String::new()
            } else {
                format!(" onto {clips}")
            };
            let more = crate::grade::change_text(&given);
            if more.is_empty() {
                format!("Copy the grade of {from}{onto}")
            } else {
                format!("Copy the grade of {from}{onto}, with {more}")
            }
        }
        None => crate::grade::summary(&clips, &change, reset),
    };
    Ok((
        Operation::Steps {
            label: label.clone(),
            steps,
        },
        label,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_parse_and_bad_ones_say_why() {
        let w = parse_wheel("Shadows:0.1,-0.2,0").unwrap();
        assert_eq!((w.zone.as_str(), w.wheel.y), ("shadows", -0.2));
        assert!(parse_wheel("shadows:0.1,0").is_err());
        assert!(parse_wheel("lows:0,0,0").is_err());
        assert!(parse_wheel("shadows:2,0,0").is_err());
        let c = parse_curve("luma:75/80,25/20").unwrap();
        assert_eq!(c.points, vec![[25.0, 20.0], [75.0, 80.0]]);
        assert!(parse_curve("red:").unwrap().points.is_empty());
        assert!(parse_curve("luma:25/20,25/30").is_err());
        assert!(parse_curve("luma:120/20").is_err());
        let h = parse_hsl("blues:-10,20,5").unwrap();
        assert_eq!(h.shift.h, -10.0);
        assert!(parse_hsl("blues:40,0,0").is_err());
        assert!(parse_hsl("browns:0,0,0").is_err());
        let v = parse_vignette("40").unwrap();
        assert_eq!((v.amount, v.feather, v.roundness), (40.0, 50.0, 50.0));
        assert!(parse_vignette("40,50,50,1").is_err());
    }

    #[test]
    fn luts_inside_the_folder_are_stored_relative() {
        let root = Path::new("/videos/shoot");
        assert_eq!(
            stored_path(root, Path::new("/videos/shoot/luts/a.cube")),
            "luts/a.cube"
        );
        assert!(stored_path(root, Path::new("/elsewhere/a.cube")).ends_with("a.cube"));
    }
}

// SPDX-License-Identifier: AGPL-3.0-only
//! The grade: how a piece of the main video or a placed picture is
//! coloured. It is kept like every other look of a piece, against
//! stretches of source footage (`PieceLook::grade`), or on a placed item
//! (`Placed::grade`), so it moves with its words.

use serde::{Deserialize, Serialize};

use crate::model::{Edit, Operation, TimeRange};

fn is_zero(x: &f64) -> bool {
    *x == 0.0
}
fn is_false(x: &bool) -> bool {
    !x
}
fn hundred() -> f64 {
    100.0
}
fn is_hundred(x: &f64) -> bool {
    *x == 100.0
}
fn fifty() -> f64 {
    50.0
}
fn d_look() -> String {
    "none".into()
}
fn is_no_look(x: &String) -> bool {
    x == "none"
}
fn d_space() -> String {
    "rec709".into()
}
fn is_rec709(x: &String) -> bool {
    x == "rec709"
}

/// What a LUT is made for: "rec709" (a creative LUT for normal pictures,
/// applied after correction) or "camera" (a camera maker's LUT for the
/// footage as recorded, which takes the place of the colour space).
pub const LUT_INPUTS: [&str; 2] = ["rec709", "camera"];

pub const LOOKS: [&str; 7] = ["natural", "warm", "cool", "punchy", "muted", "film", "none"];
pub const ZONES: [&str; 3] = ["shadows", "midtones", "highlights"];
pub const CHANNELS: [&str; 4] = ["luma", "red", "green", "blue"];
/// The colour ranges of hue, saturation and luminance, with their centre
/// hues in degrees.
pub const RANGES: [(&str, f64); 8] = [
    ("reds", 0.0),
    ("oranges", 30.0),
    ("yellows", 60.0),
    ("greens", 120.0),
    ("cyans", 180.0),
    ("blues", 240.0),
    ("purples", 270.0),
    ("magentas", 300.0),
];

/// One colour wheel: a colour push (`x`, `y` on the wheel, -1 to 1; the
/// wheel's x is towards blue, its y towards red, as on a vectorscope) and
/// a brightness change `l` (-1 to 1).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Wheel {
    #[serde(default)]
    pub x: f64,
    #[serde(default)]
    pub y: f64,
    #[serde(default)]
    pub l: f64,
}

impl Wheel {
    pub fn is_default(&self) -> bool {
        self == &Wheel::default()
    }
}

/// Lift (shadows), gamma (midtones) and gain (highlights).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Wheels {
    #[serde(default, skip_serializing_if = "Wheel::is_default")]
    pub shadows: Wheel,
    #[serde(default, skip_serializing_if = "Wheel::is_default")]
    pub midtones: Wheel,
    #[serde(default, skip_serializing_if = "Wheel::is_default")]
    pub highlights: Wheel,
}

impl Wheels {
    pub fn is_default(&self) -> bool {
        self == &Wheels::default()
    }
    fn get_mut(&mut self, zone: &str) -> Option<&mut Wheel> {
        Some(match zone {
            "shadows" => &mut self.shadows,
            "midtones" => &mut self.midtones,
            "highlights" => &mut self.highlights,
            _ => return None,
        })
    }
}

/// Curve points, input to output, each 0 to 100, in input order. The ends
/// 0/0 and 100/100 are implied unless a point sits on them. Empty is
/// straight.
pub type Points = Vec<[f64; 2]>;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Curves {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub luma: Points,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub red: Points,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub green: Points,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blue: Points,
}

impl Curves {
    pub fn is_default(&self) -> bool {
        self == &Curves::default()
    }
    fn get_mut(&mut self, channel: &str) -> Option<&mut Points> {
        Some(match channel {
            "luma" => &mut self.luma,
            "red" => &mut self.red,
            "green" => &mut self.green,
            "blue" => &mut self.blue,
            _ => return None,
        })
    }
}

/// A change to one colour range: hue in degrees (-30 to 30), saturation
/// and luminance (-100 to 100).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct HslShift {
    #[serde(default)]
    pub h: f64,
    #[serde(default)]
    pub s: f64,
    #[serde(default)]
    pub l: f64,
}

impl HslShift {
    pub fn is_default(&self) -> bool {
        self == &HslShift::default()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Hsl {
    #[serde(default, skip_serializing_if = "HslShift::is_default")]
    pub reds: HslShift,
    #[serde(default, skip_serializing_if = "HslShift::is_default")]
    pub oranges: HslShift,
    #[serde(default, skip_serializing_if = "HslShift::is_default")]
    pub yellows: HslShift,
    #[serde(default, skip_serializing_if = "HslShift::is_default")]
    pub greens: HslShift,
    #[serde(default, skip_serializing_if = "HslShift::is_default")]
    pub cyans: HslShift,
    #[serde(default, skip_serializing_if = "HslShift::is_default")]
    pub blues: HslShift,
    #[serde(default, skip_serializing_if = "HslShift::is_default")]
    pub purples: HslShift,
    #[serde(default, skip_serializing_if = "HslShift::is_default")]
    pub magentas: HslShift,
}

impl Hsl {
    pub fn is_default(&self) -> bool {
        self == &Hsl::default()
    }
    /// The shifts in [`RANGES`] order.
    pub fn all(&self) -> [HslShift; 8] {
        [
            self.reds,
            self.oranges,
            self.yellows,
            self.greens,
            self.cyans,
            self.blues,
            self.purples,
            self.magentas,
        ]
    }
    fn get_mut(&mut self, range: &str) -> Option<&mut HslShift> {
        Some(match range {
            "reds" => &mut self.reds,
            "oranges" => &mut self.oranges,
            "yellows" => &mut self.yellows,
            "greens" => &mut self.greens,
            "cyans" => &mut self.cyans,
            "blues" => &mut self.blues,
            "purples" => &mut self.purples,
            "magentas" => &mut self.magentas,
            _ => return None,
        })
    }
}

/// Darker edges, the middle left alone (`lut.rs` `vignette_at`): `amount`
/// 0 (off) to 100, `feather` and `roundness` 0 to 100.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Vignette {
    #[serde(default)]
    pub amount: f64,
    #[serde(default = "fifty")]
    pub feather: f64,
    #[serde(default = "fifty")]
    pub roundness: f64,
}

impl Default for Vignette {
    fn default() -> Self {
        Self {
            amount: 0.0,
            feather: 50.0,
            roundness: 50.0,
        }
    }
}

impl Vignette {
    pub fn is_default(&self) -> bool {
        self == &Vignette::default()
    }
}

/// A change to skin tones alone (`lut.rs` `skin_weight`): exposure in
/// stops (-2 to 2), saturation (-100 to 100) and hue in degrees (-30, more
/// red, to 30, more yellow).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct SkinTone {
    #[serde(default)]
    pub exposure: f64,
    #[serde(default)]
    pub saturation: f64,
    #[serde(default)]
    pub hue: f64,
}

impl SkinTone {
    pub fn is_default(&self) -> bool {
        self == &SkinTone::default()
    }
}

/// The defaults leave the picture as it is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Grade {
    /// A look on top of the correction: "natural", "warm", "cool",
    /// "punchy", "muted", "film", or "none".
    #[serde(default = "d_look", skip_serializing_if = "is_no_look")]
    pub look: String,
    /// How much of the look, 0 to 100.
    #[serde(default = "hundred", skip_serializing_if = "is_hundred")]
    pub look_strength: f64,
    /// Stops, -4 to 4.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub exposure: f64,
    /// The rest of basic correction, -100 to 100 each.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub contrast: f64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub saturation: f64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub temperature: f64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub tint: f64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub highlights: f64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub shadows: f64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub whites: f64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub blacks: f64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub vibrance: f64,
    #[serde(default, skip_serializing_if = "Wheels::is_default")]
    pub wheels: Wheels,
    #[serde(default, skip_serializing_if = "Curves::is_default")]
    pub curves: Curves,
    #[serde(default, skip_serializing_if = "Hsl::is_default")]
    pub hsl: Hsl,
    /// Skin tones keep out of colour changes: saturation, vibrance,
    /// temperature, tint, HSL, colour curves and wheels, the LUT and the
    /// look's colour (tone changes still apply).
    #[serde(default, skip_serializing_if = "is_false")]
    pub skin_protect: bool,
    #[serde(default, skip_serializing_if = "SkinTone::is_default")]
    pub skin: SkinTone,
    /// Strong colours made darker as well as richer, as film does, 0 to 100.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub density: f64,
    /// Highlights ease into white instead of clipping.
    #[serde(default, skip_serializing_if = "is_false")]
    pub rolloff: bool,
    /// Noise reduction before anything else, 0 to 100.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub denoise: f64,
    /// Local contrast (detail in midtones without harder edges), 0 to 100.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub clarity: f64,
    /// Stops added inside a soft shape around the piece's main face (from
    /// `faces`), and outside it, -2 to 2 each. Nothing where no face was
    /// found.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub face_exposure: f64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub background_exposure: f64,
    #[serde(default, skip_serializing_if = "Vignette::is_default")]
    pub vignette: Vignette,
    /// 0 to 100 each.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub sharpen: f64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub grain: f64,
    /// Lifted blacks.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub fade: f64,
    /// How the footage was recorded: "rec709", "slog3", "vlog", "clog3",
    /// "logc3", "flog", "hlg" or "pq".
    #[serde(default = "d_space", skip_serializing_if = "is_rec709")]
    pub color_space: String,
    /// A .cube file: relative to the project folder when it's inside it,
    /// else absolute. Never copied.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lut: Option<String>,
    /// What the LUT is made for (see [`LUT_INPUTS`]).
    #[serde(default = "d_space", skip_serializing_if = "is_rec709")]
    pub lut_input: String,
    /// Strength of the whole grade, 0 to 100.
    #[serde(default = "hundred", skip_serializing_if = "is_hundred")]
    pub intensity: f64,
}

impl Default for Grade {
    fn default() -> Self {
        Self {
            look: d_look(),
            look_strength: 100.0,
            exposure: 0.0,
            contrast: 0.0,
            saturation: 0.0,
            temperature: 0.0,
            tint: 0.0,
            highlights: 0.0,
            shadows: 0.0,
            whites: 0.0,
            blacks: 0.0,
            vibrance: 0.0,
            wheels: Wheels::default(),
            curves: Curves::default(),
            hsl: Hsl::default(),
            skin_protect: false,
            skin: SkinTone::default(),
            density: 0.0,
            rolloff: false,
            denoise: 0.0,
            clarity: 0.0,
            face_exposure: 0.0,
            background_exposure: 0.0,
            vignette: Vignette::default(),
            sharpen: 0.0,
            grain: 0.0,
            fade: 0.0,
            color_space: d_space(),
            lut: None,
            lut_input: d_space(),
            intensity: 100.0,
        }
    }
}

impl Grade {
    pub fn is_default(&self) -> bool {
        self == &Grade::default()
    }

    /// Whether it has vignette, sharpening, grain, noise reduction or
    /// clarity (FFmpeg filters, not in the LUT).
    pub fn has_spatial(&self) -> bool {
        self.vignette.amount > 0.0
            || self.sharpen > 0.0
            || self.grain > 0.0
            || self.denoise > 0.0
            || self.clarity > 0.0
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WheelSet {
    pub zone: String,
    #[serde(flatten)]
    pub wheel: Wheel,
}

/// One curve's new points (none: straight again).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CurveSet {
    pub channel: String,
    #[serde(default)]
    pub points: Points,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HslSet {
    pub range: String,
    #[serde(flatten)]
    pub shift: HslShift,
}

/// A change to a grade, as `SetGrade` records it: the values given change,
/// the others keep theirs. `lut: "none"` takes the LUT away.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GradeChange {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look_strength: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exposure: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contrast: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saturation: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tint: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub highlights: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shadows: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub whites: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blacks: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vibrance: Option<f64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub wheels: Vec<WheelSet>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub curves: Vec<CurveSet>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hsl: Vec<HslSet>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skin_protect: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skin: Option<SkinTone>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub density: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rolloff: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub denoise: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clarity: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub face_exposure: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background_exposure: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vignette: Option<Vignette>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sharpen: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grain: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fade: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color_space: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lut: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lut_input: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub intensity: Option<f64>,
}

impl GradeChange {
    pub fn is_empty(&self) -> bool {
        self == &GradeChange::default()
    }

    /// The change that sets every value of `g` (with `reset`, a copy of it).
    pub fn from_grade(g: &Grade) -> GradeChange {
        GradeChange {
            look: Some(g.look.clone()),
            look_strength: Some(g.look_strength),
            exposure: Some(g.exposure),
            contrast: Some(g.contrast),
            saturation: Some(g.saturation),
            temperature: Some(g.temperature),
            tint: Some(g.tint),
            highlights: Some(g.highlights),
            shadows: Some(g.shadows),
            whites: Some(g.whites),
            blacks: Some(g.blacks),
            vibrance: Some(g.vibrance),
            wheels: ZONES
                .iter()
                .zip([g.wheels.shadows, g.wheels.midtones, g.wheels.highlights])
                .map(|(z, wheel)| WheelSet {
                    zone: z.to_string(),
                    wheel,
                })
                .collect(),
            curves: CHANNELS
                .iter()
                .zip([
                    &g.curves.luma,
                    &g.curves.red,
                    &g.curves.green,
                    &g.curves.blue,
                ])
                .map(|(c, points)| CurveSet {
                    channel: c.to_string(),
                    points: points.clone(),
                })
                .collect(),
            hsl: RANGES
                .iter()
                .zip(g.hsl.all())
                .map(|((r, _), shift)| HslSet {
                    range: r.to_string(),
                    shift,
                })
                .collect(),
            skin_protect: Some(g.skin_protect),
            skin: Some(g.skin),
            density: Some(g.density),
            rolloff: Some(g.rolloff),
            denoise: Some(g.denoise),
            clarity: Some(g.clarity),
            face_exposure: Some(g.face_exposure),
            background_exposure: Some(g.background_exposure),
            vignette: Some(g.vignette),
            sharpen: Some(g.sharpen),
            grain: Some(g.grain),
            fade: Some(g.fade),
            color_space: Some(g.color_space.clone()),
            lut: Some(g.lut.clone().unwrap_or_else(|| "none".into())),
            lut_input: Some(g.lut_input.clone()),
            intensity: Some(g.intensity),
        }
    }

    /// This change with `later`'s values on top.
    pub fn then(mut self, later: &GradeChange) -> GradeChange {
        // Wheels, curves and ranges are lists: later entries win.
        self.wheels.extend(later.wheels.iter().cloned());
        self.curves.extend(later.curves.iter().cloned());
        self.hsl.extend(later.hsl.iter().cloned());
        macro_rules! over {
            ($($f:ident),*) => { $( if later.$f.is_some() { self.$f = later.$f.clone(); } )* };
        }
        over!(
            look,
            look_strength,
            exposure,
            contrast,
            saturation,
            temperature,
            tint,
            highlights,
            shadows,
            whites,
            blacks,
            vibrance,
            skin_protect,
            skin,
            density,
            rolloff,
            denoise,
            clarity,
            face_exposure,
            background_exposure,
            vignette,
            sharpen,
            grain,
            fade,
            color_space,
            lut,
            lut_input,
            intensity
        );
        self
    }

    pub fn apply_to(&self, g: &mut Grade) {
        macro_rules! set {
            ($($f:ident),*) => { $( if let Some(v) = &self.$f { g.$f = v.clone(); } )* };
        }
        set!(
            look,
            look_strength,
            exposure,
            contrast,
            saturation,
            temperature,
            tint,
            highlights,
            shadows,
            whites,
            blacks,
            vibrance,
            skin_protect,
            skin,
            density,
            rolloff,
            denoise,
            clarity,
            face_exposure,
            background_exposure,
            vignette,
            sharpen,
            grain,
            fade,
            color_space,
            lut_input,
            intensity
        );
        if let Some(l) = &self.lut {
            g.lut = (l != "none" && !l.is_empty()).then(|| l.clone());
        }
        for w in &self.wheels {
            if let Some(slot) = g.wheels.get_mut(&w.zone) {
                *slot = w.wheel;
            }
        }
        for c in &self.curves {
            if let Some(slot) = g.curves.get_mut(&c.channel) {
                *slot = c.points.clone();
            }
        }
        for h in &self.hsl {
            if let Some(slot) = g.hsl.get_mut(&h.range) {
                *slot = h.shift;
            }
        }
    }
}

pub(crate) fn apply(edit: &mut Edit, op: &Operation) {
    let Operation::SetGrade {
        range,
        media,
        item,
        grade,
        reset,
    } = op
    else {
        return;
    };
    let change = |g: &mut Grade| {
        if *reset {
            *g = Grade::default();
        }
        grade.apply_to(g);
    };
    if let Some(r) = range {
        crate::piece::update_looks(edit, r, |l| change(&mut l.grade));
    } else if let Some(m) = media {
        if let Some(r) = whole_clip(edit, m) {
            crate::piece::update_looks(edit, &r, |l| change(&mut l.grade));
        }
    } else if let Some(p) = item
        .as_ref()
        .and_then(|id| edit.placed.iter_mut().find(|p| &p.id == id))
    {
        change(&mut p.grade);
    }
}

/// All of a clip's footage the main video can use: from its start to the
/// end of the furthest of its clip's bounds and footage spliced in.
fn whole_clip(edit: &Edit, media_id: &str) -> Option<TimeRange> {
    let ends = edit
        .clips
        .iter()
        .filter(|c| c.media_id == media_id)
        .map(|c| c.end)
        .chain(
            edit.inserts
                .iter()
                .filter(|i| i.media_id == media_id)
                .map(|i| i.end),
        );
    let end = ends.fold(f64::NAN, f64::max);
    (end > 0.0).then(|| TimeRange {
        media_id: media_id.to_string(),
        start: 0.0,
        end,
    })
}

pub fn grade_at(edit: &Edit, media_id: &str, t: f64) -> Grade {
    crate::piece::look_at(edit, media_id, t)
        .map(|l| l.grade.clone())
        .unwrap_or_default()
}

/// "Grade the main video: exposure +0.5, warm look".
pub(crate) fn summarize(op: &Operation) -> String {
    let Operation::SetGrade {
        media,
        item,
        grade,
        reset,
        ..
    } = op
    else {
        return String::new();
    };
    let what = match (item, media) {
        (Some(id), _) => id.clone(),
        (None, Some(m)) => format!("every piece of {m}"),
        _ => "the main video".to_string(),
    };
    summary(&what, grade, *reset)
}

/// "Grade `what`: exposure +0.50, warm look", short enough for a row.
pub(crate) fn summary(what: &str, change: &GradeChange, reset: bool) -> String {
    let parts = change_text(change);
    match (reset, parts.is_empty()) {
        (true, true) => format!("Reset the grade of {what}"),
        (true, false) => format!("Grade {what} afresh: {parts}"),
        (false, true) => format!("Grade {what}: no change"),
        (false, false) => format!("Grade {what}: {parts}"),
    }
}

/// How many values a summary names before "and 4 more".
const NAMED: usize = 3;

pub(crate) fn change_text(c: &GradeChange) -> String {
    let parts = change_parts(c);
    if parts.len() <= NAMED {
        return parts.join(", ");
    }
    format!(
        "{} and {} more",
        parts[..NAMED].join(", "),
        parts.len() - NAMED
    )
}

fn change_parts(c: &GradeChange) -> Vec<String> {
    let mut parts: Vec<String> = Vec::new();
    if let Some(l) = &c.look {
        parts.push(if l == "none" {
            "no look".into()
        } else {
            format!("{l} look")
        });
    }
    if let Some(x) = c.look_strength {
        parts.push(format!("look at {x:.0}%"));
    }
    if let Some(x) = c.exposure {
        parts.push(format!("exposure {x:+.2}"));
    }
    if let Some(x) = c.face_exposure {
        parts.push(format!("face {x:+.2}"));
    }
    if let Some(x) = c.background_exposure {
        parts.push(format!("background {x:+.2}"));
    }
    for (name, v) in [
        ("contrast", c.contrast),
        ("saturation", c.saturation),
        ("temperature", c.temperature),
        ("tint", c.tint),
        ("highlights", c.highlights),
        ("shadows", c.shadows),
        ("whites", c.whites),
        ("blacks", c.blacks),
        ("vibrance", c.vibrance),
    ] {
        if let Some(x) = v {
            parts.push(format!("{name} {x:+.0}"));
        }
    }
    for w in &c.wheels {
        parts.push(format!("{} wheel", w.zone));
    }
    for k in &c.curves {
        parts.push(if k.points.is_empty() {
            format!("{} curve straight", k.channel)
        } else {
            format!("{} curve", k.channel)
        });
    }
    for h in &c.hsl {
        parts.push(h.range.clone());
    }
    if let Some(s) = c.skin_protect {
        parts.push(
            if s {
                "skin protected"
            } else {
                "skin not protected"
            }
            .into(),
        );
    }
    if let Some(k) = c.skin {
        parts.push(if k.is_default() {
            "skin as graded".into()
        } else {
            "skin adjusted".into()
        });
    }
    if let Some(r) = c.rolloff {
        parts.push(
            if r {
                "highlights rolled off"
            } else {
                "highlights not rolled off"
            }
            .into(),
        );
    }
    if let Some(v) = c.vignette {
        parts.push(format!("vignette {:.0}", v.amount));
    }
    for (name, v) in [
        ("density", c.density),
        ("denoise", c.denoise),
        ("clarity", c.clarity),
        ("sharpen", c.sharpen),
        ("grain", c.grain),
        ("fade", c.fade),
    ] {
        if let Some(x) = v {
            parts.push(format!("{name} {x:.0}"));
        }
    }
    if let Some(s) = &c.color_space {
        parts.push(format!("footage {s}"));
    }
    if let Some(l) = &c.lut_input {
        parts.push(format!(
            "LUT for {}",
            if l == "camera" {
                "camera footage"
            } else {
                "Rec. 709"
            }
        ));
    }
    if let Some(l) = &c.lut {
        parts.push(if l == "none" {
            "no LUT".into()
        } else {
            let name = l.rsplit(['/', '\\']).next().unwrap_or(l);
            format!("LUT {name}")
        });
    }
    if let Some(i) = c.intensity {
        parts.push(format!("intensity {i:.0}%"));
    }
    parts
}

/// The `graded` and `grade` fields of a timeline entry.
pub(crate) fn extend_json(value: &mut serde_json::Value, g: &Grade) {
    let graded = !g.is_default();
    value["graded"] = serde_json::json!(graded);
    value["grade"] = if graded {
        serde_json::to_value(g).unwrap_or(serde_json::Value::Null)
    } else {
        serde_json::Value::Null
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ClipUse, Edit, Operation, TimeRange};

    fn edit() -> Edit {
        Edit {
            clips: vec![ClipUse {
                media_id: "m1".into(),
                start: 0.0,
                end: 20.0,
                enabled: true,
            }],
            ..Edit::default()
        }
    }

    fn set(
        range: Option<TimeRange>,
        media: Option<&str>,
        change: GradeChange,
        reset: bool,
    ) -> Operation {
        Operation::SetGrade {
            range,
            media: media.map(String::from),
            item: None,
            grade: Box::new(change),
            reset,
        }
    }

    fn r(a: f64, b: f64) -> Option<TimeRange> {
        Some(TimeRange {
            media_id: "m1".into(),
            start: a,
            end: b,
        })
    }

    #[test]
    fn a_partial_change_keeps_the_other_values_and_the_neighbours() {
        let mut e = edit();
        let exposure = GradeChange {
            exposure: Some(0.5),
            ..Default::default()
        };
        let warm = GradeChange {
            look: Some("warm".into()),
            ..Default::default()
        };
        apply(&mut e, &set(None, Some("m1"), exposure, false));
        apply(&mut e, &set(r(5.0, 8.0), None, warm, false));
        assert_eq!(grade_at(&e, "m1", 1.0).exposure, 0.5);
        let mid = grade_at(&e, "m1", 6.0);
        assert_eq!((mid.exposure, mid.look.as_str()), (0.5, "warm"));
        assert_eq!(grade_at(&e, "m1", 9.0).look, "none");
        apply(
            &mut e,
            &set(r(5.0, 8.0), None, GradeChange::default(), true),
        );
        assert!(grade_at(&e, "m1", 6.0).is_default());
        assert_eq!(grade_at(&e, "m1", 9.0).exposure, 0.5);
    }

    #[test]
    fn a_grade_round_trips_and_omits_its_defaults() {
        let mut g = Grade::default();
        assert_eq!(serde_json::to_string(&g).unwrap(), "{}");
        GradeChange {
            temperature: Some(20.0),
            wheels: vec![WheelSet {
                zone: "shadows".into(),
                wheel: Wheel {
                    x: 0.1,
                    y: 0.0,
                    l: 0.0,
                },
            }],
            curves: vec![CurveSet {
                channel: "luma".into(),
                points: vec![[25.0, 20.0]],
            }],
            lut: Some("luts/a.cube".into()),
            ..Default::default()
        }
        .apply_to(&mut g);
        let text = serde_json::to_string(&g).unwrap();
        assert_eq!(
            text,
            r#"{"temperature":20.0,"wheels":{"shadows":{"x":0.1,"y":0.0,"l":0.0}},"curves":{"luma":[[25.0,20.0]]},"lut":"luts/a.cube"}"#
        );
        let back: Grade = serde_json::from_str(&text).unwrap();
        assert_eq!(back, g);
        let mut copy = Grade {
            exposure: 2.0,
            ..Grade::default()
        };
        GradeChange::from_grade(&g).apply_to(&mut copy);
        assert_eq!(copy, g);
        GradeChange {
            lut: Some("none".into()),
            ..Default::default()
        }
        .apply_to(&mut g);
        assert_eq!(g.lut, None);
    }

    #[test]
    fn later_values_win_when_changes_combine() {
        let a = GradeChange {
            exposure: Some(1.0),
            contrast: Some(10.0),
            ..Default::default()
        };
        let b = GradeChange {
            exposure: Some(-1.0),
            ..Default::default()
        };
        let both = a.then(&b);
        assert_eq!((both.exposure, both.contrast), (Some(-1.0), Some(10.0)));
    }
}

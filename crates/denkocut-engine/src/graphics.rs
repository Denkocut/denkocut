//! The engine draws a graphic's frames itself when an export needs them or
//! `graphic-render` asks: a `.mov` with transparency that export lays over
//! the picture. Small pictures of the same frames (`graphic-preview`) are
//! what the app's player shows and what an agent looks at.
//!
//! A render's key is a hash of everything that changes its frames, the
//! renderer's version included, so a restyle or a text change makes a new key.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;

use denkocut_motion::{apps, Bar, Color, Drawing, Ground, Look, Motion, Pairing, Place, Scene};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::brand::{self, BrandKit};
use crate::check::CheckItem;
use crate::error::{conflict, invalid, not_found, tool_missing, Error, Result};
use crate::layout::{self, Resolved};
use crate::model::{
    Edit, MediaKind, Operation, Placed, ProposalStatus, ProposalView, SourcePoint, Target,
    TimelineSegment, TrackKind,
};
use crate::palette::{self, Palette};
use crate::project::Project;
use crate::tools::Tools;
use crate::util::{command, last_lines, round3, temp_beside};

pub const LAYOUTS: [&str; 12] = [
    "stat", "title", "lower", "quote", "phrase", "list", "mark", "flow", "compare", "chart",
    "stage", "drawing",
];
pub const BLENDS: [&str; 5] = ["grade", "drift", "grain", "behind", "beside"];
pub const STYLES: [&str; 5] = ["editorial", "punchy", "clean", "brand", "video"];
pub const DEFAULT_STYLE: &str = "editorial";
pub const MIN_SECONDS: f64 = 1.0;
pub const MAX_SECONDS: f64 = 20.0;
pub const DEFAULT_SECONDS: f64 = 4.0;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Graphic {
    pub layout: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub main: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub small: String,
    pub seconds: f64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blend: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moment: Option<String>,
    /// It may sit over the speaker's face, because the person asked.
    #[serde(default, skip_serializing_if = "is_false")]
    pub over_face: bool,
    /// A mark's picture: the id of the placed picture it marks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on: Option<String>,
    /// A mark's box on its picture: x, y, width and height as fractions of
    /// the picture.
    #[serde(default, rename = "box", skip_serializing_if = "Option::is_none")]
    pub area: Option<[f64; 4]>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub icons: Vec<String>,
    /// Stored as the renderer's own type: changing that type changes the
    /// project format.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drawing: Option<Drawing>,
}

impl Graphic {
    fn describe(&self) -> String {
        let name = match self.layout.as_str() {
            "custom" => "custom graphic",
            "stat" => "stat",
            "title" => "title",
            "lower" => "lower third",
            "quote" => "quote",
            "phrase" => "key phrase",
            "list" => "list",
            "mark" => "highlighter mark",
            "flow" => "flow",
            "compare" => "before and after",
            "chart" => "chart",
            "stage" => "stage",
            "drawing" => "drawing",
            _ => "graphic",
        };
        if self.main.is_empty() {
            name.to_string()
        } else {
            format!("{name} \"{}\"", short(&self.main, 40))
        }
    }
}

fn is_false(x: &bool) -> bool {
    !*x
}

fn short(text: &str, n: usize) -> String {
    let t: String = text.chars().take(n).collect();
    if text.chars().count() > n {
        format!("{t}…")
    } else {
        t
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Style {
    pub id: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parts: Option<LookParts>,
    pub look: Look,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
}

pub fn style_name(id: &str) -> &'static str {
    match id {
        "punchy" => "Bold and fast",
        "clean" => "Clean and clear",
        "brand" => "Your brand",
        "video" => "Made for this video",
        _ => "Quiet editorial",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LookParts {
    #[serde(rename = "type")]
    pub kind: String,
    pub motion: String,
    pub ink: Color,
    pub accent: Color,
    pub surface: Color,
}

impl LookParts {
    pub fn new(colors: Palette) -> LookParts {
        LookParts {
            kind: Pairing::Sans.id().into(),
            motion: Motion::Smooth.id().into(),
            ink: colors.ink,
            accent: colors.accent,
            surface: colors.surface,
        }
    }

    pub fn look(&self) -> Look {
        Look {
            ground: Ground::Gradient,
            ..Look::from_parts(
                Pairing::parse(&self.kind).unwrap_or(Pairing::Sans),
                Motion::parse(&self.motion).unwrap_or(Motion::Smooth),
                self.ink,
                self.accent,
                self.surface,
            )
        }
    }

    fn describe(&self) -> String {
        format!(
            "{} type, {} motion, accent {}",
            self.kind, self.motion, self.accent
        )
    }
}

pub fn video_style(parts: &LookParts) -> Style {
    Style {
        id: "video".into(),
        name: style_name("video").into(),
        parts: Some(parts.clone()),
        look: parts.look(),
        warning: None,
    }
}

pub(crate) fn video_colors(tools: &Tools, p: &Project, edit: &Edit) -> (Palette, Option<String>) {
    match palette::of_video(tools, p, edit) {
        Ok(colors) => (colors, None),
        Err(e) => (
            palette::of_pixels(&[]),
            Some(format!(
                "The video's colours couldn't be read ({e}), so its look uses neutral ones: amber on dark grey."
            )),
        ),
    }
}

fn built_in(id: &str) -> Look {
    Look::built_in(id).unwrap_or_default()
}

fn brand_look(kit: &BrandKit) -> (Look, Option<String>) {
    let mut look = built_in("clean");
    let mut warning = None;
    match (&kit.font, kit.font_file()) {
        (_, Some(file)) => {
            let path = PathBuf::from(file);
            let ext = path
                .extension()
                .map(|e| e.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            if ext == "ttf" || ext == "otf" {
                for t in [&mut look.display, &mut look.text] {
                    t.family = path
                        .file_stem()
                        .map(|s| s.to_string_lossy().to_string())
                        .unwrap_or_default();
                    t.file = Some(path.clone());
                }
            } else {
                warning = Some(format!(
                    "Graphics can't use .{ext} fonts yet, so they're drawn in Geist. Give the brand kit the font's .ttf or .otf file."
                ));
            }
        }
        (Some(name), None) => {
            look.display.family = name.clone();
            look.text.family = name.clone();
        }
        (None, None) => {}
    }
    let colour = |i: usize| kit.colors.get(i).and_then(|c| Color::parse(c));
    if let Some(c) = colour(0) {
        look.accent = c;
    }
    if let Some(c) = colour(1) {
        look.ink = c;
    }
    if let Some(c) = colour(2) {
        look.surface = c;
    }
    (look, warning)
}

pub fn style(id: &str, kit: Option<&BrandKit>) -> Result<Style> {
    if !STYLES.contains(&id) || id == "video" {
        return Err(invalid(format!(
            "there's no graphics style '{id}': choose {}",
            STYLES.join(", ")
        )));
    }
    let (look, warning) = if id == "brand" {
        brand_look(kit.ok_or_else(|| {
            conflict("there's no brand kit on this computer yet. Set one up with `brand-kit --logo --font --colors`, then choose the brand style.")
        })?)
    } else {
        (built_in(id), None)
    };
    Ok(Style {
        id: id.into(),
        name: style_name(id).into(),
        parts: None,
        look,
        warning,
    })
}

pub fn style_id(edit: &Edit) -> &str {
    edit.graphics_style.as_deref().unwrap_or(DEFAULT_STYLE)
}

pub fn current_style(edit: &Edit) -> Style {
    let mut style = chosen_style(edit);
    if let Some(g) = edit.graphics_ground {
        style.look.ground = g;
    }
    style
}

fn chosen_style(edit: &Edit) -> Style {
    let id = style_id(edit);
    if id == "video" {
        return match &edit.graphics_look {
            Some(parts) => video_style(parts),
            None => fallback(id, "editorial", "its colours aren't recorded"),
        };
    }
    if id != "brand" {
        return style(id, None)
            .unwrap_or_else(|_| fallback(id, "editorial", "this version doesn't know it"));
    }
    let no_kit = "no brand kit on this computer";
    match brand::load() {
        Ok(Some(kit)) => {
            style("brand", Some(&kit)).unwrap_or_else(|_| fallback(id, "clean", no_kit))
        }
        _ => fallback(id, "clean", no_kit),
    }
}

fn fallback(id: &str, instead: &str, why: &str) -> Style {
    Style {
        id: id.into(),
        name: style_name(id).into(),
        parts: None,
        look: built_in(instead),
        warning: Some(format!(
            "The {} style can't be drawn here ({why}), so graphics use {}.",
            style_name(id),
            style_name(instead)
        )),
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct LookArgs {
    pub kind: Option<String>,
    pub motion: Option<String>,
    pub accent: Option<String>,
    pub ink: Option<String>,
    pub surface: Option<String>,
}

impl LookArgs {
    pub fn given(&self) -> bool {
        self.kind.is_some()
            || self.motion.is_some()
            || self.accent.is_some()
            || self.ink.is_some()
            || self.surface.is_some()
    }
}

/// A colour that was given: None to keep the look's, Some(None) for the
/// video's.
fn given_color(name: &str, text: &Option<String>) -> Result<Option<Option<Color>>> {
    match text.as_deref().map(str::trim) {
        None => Ok(None),
        Some("video") => Ok(Some(None)),
        Some(t) => Color::parse(t).map(|c| Some(Some(c))).ok_or_else(|| {
            invalid(format!(
                "--{name} '{t}' isn't a colour: give #rrggbb, #rrggbbaa or video"
            ))
        }),
    }
}

pub(crate) fn video_parts(
    tools: &Tools,
    p: &Project,
    edit: &Edit,
    a: &LookArgs,
) -> Result<(LookParts, Option<String>)> {
    let colors = [
        given_color("accent", &a.accent)?,
        given_color("ink", &a.ink)?,
        given_color("surface", &a.surface)?,
    ];
    let current = edit
        .graphics_look
        .clone()
        .filter(|_| style_id(edit) == "video");
    let read = current.is_none() || colors.contains(&Some(None));
    let (video, warning) = if read {
        video_colors(tools, p, edit)
    } else {
        (palette::of_pixels(&[]), None)
    };
    let mut parts = current.unwrap_or_else(|| LookParts::new(video));
    if let Some(k) = &a.kind {
        parts.kind = k.clone();
    }
    if let Some(m) = &a.motion {
        parts.motion = m.clone();
    }
    let [accent, ink, surface] = colors;
    for (given, slot, from_video) in [
        (accent, &mut parts.accent, video.accent),
        (ink, &mut parts.ink, video.ink),
        (surface, &mut parts.surface, video.surface),
    ] {
        if let Some(c) = given {
            *slot = c.unwrap_or(from_video);
        }
    }
    Ok((parts, warning))
}

/// The look `graphic` proposes before a video's first graphic. None once a
/// look was chosen, even if it was then undone or rejected, and in projects
/// that already have graphics: they keep the look they were made in.
pub(crate) fn first_look(
    tools: &Tools,
    p: &Project,
    edit: &Edit,
) -> Result<Option<(Operation, Style, Option<String>)>> {
    let proposals = p.proposals()?;
    let chosen = edit.graphics_style.is_some()
        || proposals
            .iter()
            .any(|x| matches!(x.operation, Operation::SetGraphicsStyle { .. }));
    let has_graphics = edit.placed.iter().any(|x| x.graphic.is_some())
        || proposals.iter().any(|x| {
            x.status == ProposalStatus::Proposed
                && matches!(x.operation, Operation::PlaceGraphic { .. })
        });
    if chosen || has_graphics {
        return Ok(None);
    }
    if let Some(kit) = brand::load().ok().flatten() {
        let style = style("brand", Some(&kit))?;
        let op = Operation::SetGraphicsStyle {
            style: "brand".into(),
            look: None,
            ground: None,
        };
        return Ok(Some((op, style, None)));
    }
    let (colors, warning) = video_colors(tools, p, edit);
    let parts = LookParts::new(colors);
    let op = Operation::SetGraphicsStyle {
        style: "video".into(),
        look: Some(parts.clone()),
        ground: None,
    };
    Ok(Some((op, video_style(&parts), warning)))
}

pub(crate) fn apply(edit: &mut Edit, op_id: &str, op: &Operation) {
    match op {
        Operation::PlaceGraphic {
            item,
            track,
            new_track,
            at,
            graphic,
        } => {
            if *new_track {
                crate::edit::ensure_track(edit, track);
            }
            if !edit.tracks.iter().any(|t| &t.id == track) || graphic.seconds <= 0.0 {
                return;
            }
            match item {
                Some(id) => {
                    if let Some(p) = edit.placed.iter_mut().find(|p| &p.id == id) {
                        let resized = p
                            .graphic
                            .as_ref()
                            .is_none_or(|g| (g.seconds - graphic.seconds).abs() > 1e-9);
                        if resized {
                            p.length = graphic.seconds;
                            p.src_in = 0.0;
                        }
                        p.track = track.clone();
                        p.at = at.clone();
                        p.graphic = Some(graphic.clone());
                    }
                }
                None => {
                    edit.placed.retain(|p| p.id != op_id);
                    edit.placed.push(Placed {
                        id: op_id.to_string(),
                        track: track.clone(),
                        media_id: String::new(),
                        at: at.clone(),
                        src_in: 0.0,
                        length: graphic.seconds,
                        gain_db: 0.0,
                        fade_in: 0.0,
                        fade_out: 0.0,
                        duck_db: 0.0,
                        speed: 1.0,
                        transform: Default::default(),
                        keyframes: Vec::new(),
                        playback: Default::default(),
                        grade: Default::default(),
                        graphic: Some(graphic.clone()),
                    });
                }
            }
        }
        Operation::SetGraphicsStyle {
            style,
            look,
            ground,
        } => {
            edit.graphics_style = Some(style.clone());
            edit.graphics_look = look.clone();
            edit.graphics_ground = *ground;
        }
        _ => {}
    }
}

pub(crate) fn summarize(op: &Operation) -> String {
    match op {
        Operation::PlaceGraphic {
            item: Some(id),
            graphic,
            ..
        } => format!("Change graphic {id}: {}", graphic.describe()),
        Operation::PlaceGraphic { track, graphic, .. } => {
            format!("Place a {} on {}", graphic.describe(), track.to_uppercase())
        }
        Operation::SetGraphicsStyle {
            style,
            look,
            ground,
        } => {
            let mut out = format!("Graphics style: {}", style_name(style));
            if let Some(parts) = look {
                out += &format!(" ({})", parts.describe());
            }
            if let Some(g) = ground {
                out += &format!(", {} ground", g.id());
            }
            out
        }
        _ => String::new(),
    }
}

pub(crate) fn item_name(p: &Project, item: &Placed) -> Result<String> {
    match &item.graphic {
        Some(g) => Ok(format!("the {}", g.describe())),
        None => crate::piece_ops::name_of(p, &item.media_id),
    }
}

pub(crate) fn item_kind(p: &Project, item: &Placed) -> Result<MediaKind> {
    match &item.graphic {
        Some(_) => Ok(MediaKind::Image),
        None => Ok(p.media(&item.media_id)?.kind),
    }
}

pub fn find(edit: &Edit, proposals: &[ProposalView], id: &str) -> Result<Graphic> {
    if let Some(p) = edit.placed.iter().find(|p| p.id == id) {
        return p
            .graphic
            .as_deref()
            .cloned()
            .ok_or_else(|| invalid(format!("{id} isn't a graphic")));
    }
    proposals
        .iter()
        .filter(|x| x.status == ProposalStatus::Proposed)
        .find_map(|x| match &x.operation {
            Operation::PlaceGraphic {
                item: None,
                graphic,
                ..
            } if x.id == id => Some((**graphic).clone()),
            _ => None,
        })
        .ok_or_else(|| not_found(format!("nothing placed has the id {id}")))
}

pub fn renders_dir(p: &Project) -> PathBuf {
    p.dir.join("graphics").join("renders")
}

pub fn fps(p: &Project, edit: &Edit) -> u32 {
    crate::render::choose_fps(p, edit)
}

pub fn drawn(
    g: &Graphic,
    look: &Look,
    (width, height): (u32, u32),
    fps: u32,
    place: Place,
) -> Option<denkocut_motion::Graphic> {
    let (main, small) = (g.main.clone(), g.small.clone());
    let scene = match g.layout.as_str() {
        "stat" => Scene::Stat {
            value: main,
            label: small,
        },
        "title" => Scene::Title {
            title: main,
            kicker: small,
            icon: g.icons.first().cloned().unwrap_or_default(),
        },
        "lower" => Scene::Lower {
            name: main,
            role: small,
        },
        "quote" => Scene::Quote {
            quote: main,
            who: small,
        },
        "phrase" => Scene::Phrase {
            phrase: main,
            marked: small,
            beats: Vec::new(),
        },
        "list" => Scene::List {
            items: list_items(&main),
            title: small,
            icons: g.icons.clone(),
            beats: Vec::new(),
        },
        "flow" => Scene::Flow {
            steps: list_items(&main),
            icons: g.icons.clone(),
            title: small,
            beats: Vec::new(),
        },
        "compare" => {
            let sides = list_items(&main);
            let labels = list_items(&small);
            let part = |v: &[String], i: usize| v.get(i).cloned().unwrap_or_default();
            Scene::Compare {
                before: part(&sides, 0),
                after: part(&sides, 1),
                labels: [part(&labels, 0), part(&labels, 1)],
                icons: g.icons.clone(),
                beats: Vec::new(),
            }
        }
        "chart" => Scene::Chart {
            bars: chart_bars(&main).unwrap_or_default(),
            title: small,
            beats: Vec::new(),
        },
        "stage" => Scene::Stage {
            headline: main,
            marked: small,
            art: g.icons.first().cloned().unwrap_or_default(),
            beats: Vec::new(),
        },
        // As if its picture filled the frame, until it's placed (`as_placed`).
        "mark" => Scene::Mark {
            area: g.area.unwrap_or_default(),
        },
        "drawing" => Scene::Drawing(g.drawing.clone()?),
        _ => return None,
    };
    Some(denkocut_motion::Graphic {
        scene,
        look: look.clone(),
        width,
        height,
        fps,
        seconds: g.seconds,
        place,
        cut: None,
    })
}

pub(crate) fn list_items(main: &str) -> Vec<String> {
    main.split([';', '\n'])
        .map(str::trim)
        .filter(|x| !x.is_empty())
        .map(String::from)
        .collect()
}

pub(crate) fn chart_bars(main: &str) -> std::result::Result<Vec<Bar>, String> {
    list_items(main)
        .into_iter()
        .map(|point| {
            let (label, value) = point.rsplit_once(':').ok_or_else(|| {
                format!("a chart's bars are \"label: value\" (\"2025: 85k\"); \"{point}\" has no colon")
            })?;
            let (label, value) = (label.trim(), value.trim());
            if denkocut_motion::chart_value(value).is_none() {
                return Err(format!(
                    "a bar's value is a number of zero or more, written as it should show (85k, $1.2M, 40%); \"{value}\" isn't"
                ));
            }
            Ok(Bar {
                label: label.into(),
                value: value.into(),
            })
        })
        .collect()
}

/// When each of `units` is said, in seconds from `start` (`said` has each
/// word's start in the finished video).
fn beats_of(
    units: &[Vec<String>],
    said: &[(String, f64)],
    start: f64,
    end: f64,
    step: f64,
) -> Vec<f64> {
    let plain = |w: &str| {
        w.trim_matches(|c: char| !c.is_alphanumeric())
            .to_lowercase()
    };
    let said: Vec<(String, f64)> = said
        .iter()
        .filter(|(_, at)| *at >= start - 0.5 && *at < end)
        .map(|(w, at)| (plain(w), *at))
        .collect();
    let mut next = 0;
    let mut found = Vec::new();
    for unit in units {
        let wanted: Vec<String> = unit
            .iter()
            .map(|w| plain(w))
            .filter(|w| !w.is_empty())
            .collect();
        let hit = said[next..]
            .iter()
            .position(|(w, _)| wanted.contains(w))
            .map(|i| next + i);
        if let Some(i) = hit {
            next = i + 1;
        }
        found.push(hit.map(|i| (said[i].1 - start).max(0.0)));
    }
    if found.iter().all(Option::is_none) {
        return Vec::new();
    }
    let mut out: Vec<f64> = Vec::new();
    for f in found {
        let at = f.unwrap_or_else(|| out.last().map_or(0.0, |b| b + step));
        out.push(round3(at));
    }
    out
}

/// The words of a list's point that find it in the voice: those of four or
/// more letters or with a digit, so "the" and "a" don't.
fn telling(point: &str) -> Vec<String> {
    let words: Vec<String> = point.split_whitespace().map(String::from).collect();
    let long: Vec<String> = words
        .iter()
        .filter(|w| {
            w.chars().filter(|c| c.is_alphanumeric()).count() >= 4
                || w.chars().any(|c| c.is_ascii_digit())
        })
        .cloned()
        .collect();
    if long.is_empty() {
        words
    } else {
        long
    }
}

/// Where a box of the placed picture `on` (fractions of the picture) lands
/// in a frame, as fractions of the frame, cut to it. Follows its transform's
/// size and place, not a turn or moves made with keyframes.
fn marked_area(
    p: &Project,
    edit: &Edit,
    on: &str,
    b: [f64; 4],
    frame: (u32, u32),
    fit: &str,
) -> [f64; 4] {
    let Some(item) = edit.placed.iter().find(|x| x.id == on) else {
        return [0.0; 4];
    };
    let Ok(media) = p.media(&item.media_id) else {
        return [0.0; 4];
    };
    let (Some(pw), Some(ph)) = (media.info.width, media.info.height) else {
        return [0.0; 4];
    };
    let (pw, ph) = (pw.max(1) as f64, ph.max(1) as f64);
    let (fw, fh) = (frame.0 as f64, frame.1 as f64);
    let s = if fit == "fill" {
        (fw / pw).max(fh / ph)
    } else {
        (fw / pw).min(fh / ph)
    };
    let (w, h) = (pw * s, ph * s);
    let (x0, y0) = ((fw - w) / 2.0, (fh - h) / 2.0);
    let t = &item.transform;
    let k = t.scale / 100.0;
    let at = |x: f64, y: f64| {
        (
            (fw / 2.0 + k * (x - fw / 2.0) + t.x / 100.0 * fw).clamp(0.0, fw),
            (fh / 2.0 + k * (y - fh / 2.0) + t.y / 100.0 * fh).clamp(0.0, fh),
        )
    };
    let (ax, ay) = at(x0 + b[0] * w, y0 + b[1] * h);
    let (bx, by) = at(x0 + (b[0] + b[2]) * w, y0 + (b[1] + b[3]) * h);
    [ax / fw, ay / fh, (bx - ax) / fw, (by - ay) / fh]
}

fn timed(p: &Project, edit: &Edit, segs: &[TimelineSegment], r: &Resolved, scene: Scene) -> Scene {
    let said = || -> Vec<(String, f64)> {
        crate::captions::output_words(p, edit, segs)
            .unwrap_or_default()
            .into_iter()
            .map(|w| (w.text, w.start))
            .collect()
    };
    match scene {
        Scene::Phrase { phrase, marked, .. } => {
            let units: Vec<Vec<String>> = phrase
                .split_whitespace()
                .map(|w| vec![w.to_string()])
                .collect();
            let beats = beats_of(&units, &said(), r.out_start, r.out_end, 0.15);
            Scene::Phrase {
                phrase,
                marked,
                beats,
            }
        }
        Scene::List {
            items,
            title,
            icons,
            ..
        } => {
            let units: Vec<Vec<String>> = items.iter().map(|x| telling(x)).collect();
            let beats = beats_of(&units, &said(), r.out_start, r.out_end, 0.6);
            Scene::List {
                items,
                title,
                icons,
                beats,
            }
        }
        Scene::Flow {
            steps,
            icons,
            title,
            ..
        } => {
            let units: Vec<Vec<String>> = steps.iter().map(|x| telling(x)).collect();
            let beats = beats_of(&units, &said(), r.out_start, r.out_end, 0.7);
            Scene::Flow {
                steps,
                icons,
                title,
                beats,
            }
        }
        Scene::Compare {
            before,
            after,
            labels,
            icons,
            ..
        } => {
            let units = vec![telling(&before), telling(&after)];
            let beats = beats_of(&units, &said(), r.out_start, r.out_end, 1.0);
            Scene::Compare {
                before,
                after,
                labels,
                icons,
                beats,
            }
        }
        Scene::Stage {
            headline,
            marked,
            art,
            ..
        } => {
            let units: Vec<Vec<String>> = headline
                .split_whitespace()
                .map(|w| vec![w.to_string()])
                .collect();
            let beats = beats_of(&units, &said(), r.out_start, r.out_end, 0.15);
            Scene::Stage {
                headline,
                marked,
                art,
                beats,
            }
        }
        Scene::Chart { bars, title, .. } => {
            let units: Vec<Vec<String>> = bars
                .iter()
                .map(|b| telling(&format!("{} {}", b.label, b.value)))
                .collect();
            let beats = beats_of(&units, &said(), r.out_start, r.out_end, 0.5);
            Scene::Chart { bars, title, beats }
        }
        Scene::Drawing(d) => {
            // A picture that can't be found is reported by the render that reads it.
            let mut d = with_pictures(p, d.clone()).unwrap_or(d);
            let said = said();
            let own = d.then.iter_mut().map(|s| (&mut s.on, &mut s.at));
            let pins = d.parts.iter_mut().flat_map(|part| {
                std::iter::once((&mut part.on, &mut part.at))
                    .chain(part.then.iter_mut().map(|s| (&mut s.on, &mut s.at)))
            });
            for (on, at) in pins.chain(own) {
                if on.is_empty() {
                    continue;
                }
                let heard = said_at(on, &said, r.out_start, r.out_end).unwrap_or(0.0);
                *at = Some(round3(heard + at.unwrap_or(0.0)));
                on.clear();
            }
            Scene::Drawing(d)
        }
        other => other,
    }
}

fn with_pictures(p: &Project, mut d: Drawing) -> Result<Drawing> {
    for (i, part) in d.parts.iter_mut().enumerate() {
        let Some(given) = &part.image else {
            continue;
        };
        let file = match p.media(given) {
            Ok(m) if m.kind == MediaKind::Image => p.media_path(m),
            Ok(_) => {
                return Err(invalid(format!(
                    "part {}: {given} isn't a picture: a drawing's image is a still",
                    i + 1
                )))
            }
            Err(_) => {
                let f = PathBuf::from(given);
                if f.is_absolute() {
                    f
                } else {
                    p.root.join(f)
                }
            }
        };
        if !file.is_file() {
            return Err(not_found(format!(
                "part {}: there's no picture at {}",
                i + 1,
                file.display()
            )));
        }
        part.image = Some(file.display().to_string());
    }
    Ok(d)
}

/// In seconds from `start`.
fn said_at(words: &str, said: &[(String, f64)], start: f64, end: f64) -> Option<f64> {
    let plain = |w: &str| {
        w.trim_matches(|c: char| !c.is_alphanumeric())
            .to_lowercase()
    };
    let wanted: Vec<String> = words
        .split_whitespace()
        .map(plain)
        .filter(|w| !w.is_empty())
        .collect();
    let heard: Vec<(String, f64)> = said
        .iter()
        .filter(|(_, at)| *at >= start - 0.5 && *at < end)
        .map(|(w, at)| (plain(w), *at))
        .collect();
    if wanted.is_empty() {
        return None;
    }
    heard
        .windows(wanted.len())
        .find(|run| run.iter().map(|(w, _)| w).eq(wanted.iter()))
        .map(|run| (run[0].1 - start).max(0.0))
}

pub(crate) fn unsaid(p: &Project, edit: &Edit, segs: &[TimelineSegment], id: &str) -> Vec<String> {
    let (shown, _) = layout::resolve(edit, segs);
    let Some(r) = shown.iter().find(|r| r.placed.id == id) else {
        return Vec::new();
    };
    let Some(d) = r.placed.graphic.as_ref().and_then(|g| g.drawing.as_ref()) else {
        return Vec::new();
    };
    let said: Vec<(String, f64)> = crate::captions::output_words(p, edit, segs)
        .unwrap_or_default()
        .into_iter()
        .map(|w| (w.text, w.start))
        .collect();
    let mut out: Vec<String> = Vec::new();
    let waited = d
        .parts
        .iter()
        .flat_map(|part| std::iter::once(&part.on).chain(part.then.iter().map(|s| &s.on)))
        .chain(d.then.iter().map(|s| &s.on));
    for on in waited {
        if !on.is_empty()
            && !out.contains(on)
            && said_at(on, &said, r.out_start, r.out_end).is_none()
        {
            out.push(on.clone());
        }
    }
    out
}

/// Where a placed graphic sits so it keeps off the speaker's face and the
/// captions. When nothing is clear, the shot makes room for it (`room_for`);
/// failing that it goes where it covers the least of the face, then of the
/// captions. `usual` is its plate where its layout puts it, as fractions of
/// the frame.
#[allow(clippy::too_many_arguments)]
pub(crate) fn place_for(
    p: &Project,
    edit: &Edit,
    segs: &[TimelineSegment],
    shown: &[Resolved],
    r: &Resolved,
    (width, height): (u32, u32),
    fit: &str,
    usual: (f64, f64, f64, f64),
) -> Place {
    if r.placed
        .graphic
        .as_ref()
        .is_some_and(|g| g.layout == "stage")
    {
        return stage_side(p, edit, segs, r, (width, height), fit);
    }
    if let Some((place, _)) = beside_of(p, edit, segs, shown, r, (width, height), fit) {
        return place;
    }
    let Some((g, mut faces, captions)) = around(p, edit, segs, shown, r, (width, height), fit)
    else {
        return Place::Usual;
    };
    let tall = height > width;
    let behind = g.blend.iter().any(|b| b == "behind");
    if behind && g.layout == "phrase" {
        return phrase_behind(&faces);
    }
    if behind {
        // Behind the speaker, the whole person hides it, not just the face:
        // head and hair above it, shoulders and body down to the frame's edge.
        for f in &mut faces {
            let (x, y) = (f.x - 0.6 * f.w, f.y - 0.35 * f.h);
            f.w *= 2.2;
            f.h = 1.0 - y;
            f.x = x;
            f.y = y;
        }
    } else if let Some(room) = room_for(&g.layout, usual, &faces, &captions, tall) {
        faces = faces.iter().map(|f| room.moves(f)).collect();
    }
    spot_for(&g.layout, usual, &faces, &captions, tall, behind)
}

fn phrase_behind(faces: &[crate::faces::Face]) -> Place {
    let thousandths = |v: f64| (v.clamp(0.0, 1.0) * 1000.0).round() as i32;
    match faces
        .iter()
        .max_by(|a, b| (a.w * a.h).total_cmp(&(b.w * b.h)))
    {
        Some(f) => Place::Behind {
            x: thousandths(f.x),
            y: thousandths(f.y),
            w: thousandths(f.w),
            h: thousandths(f.h),
        },
        None => Place::Behind {
            x: 450,
            y: 250,
            w: 100,
            h: 180,
        },
    }
}

/// A stage's headline goes on the side away from the speaker: where their
/// face is once their piece's own move (its transform) has played, most of
/// the way through.
fn stage_side(
    p: &Project,
    edit: &Edit,
    segs: &[TimelineSegment],
    r: &Resolved,
    frame: (u32, u32),
    fit: &str,
) -> Place {
    let at = r.out_start + 0.7 * (r.out_end - r.out_start);
    let Some(s) = segs.iter().find(|s| at >= s.out_start && at < s.out_end) else {
        return Place::Usual;
    };
    let (Ok(item), Some(face)) = (
        p.media(&s.media_id),
        crate::faces::cached(p, &s.media_id).and_then(|f| f.main_face(s.src_start, s.src_end)),
    ) else {
        return Place::Usual;
    };
    let (Some(w), Some(h)) = (item.info.width, item.info.height) else {
        return Place::Usual;
    };
    let face = crate::faces::in_frame(&face, (w, h), frame, fit);
    let t = crate::piece::transform_at(&crate::piece::piece_effects(edit, s), at - s.out_start);
    let x = 0.5 + (face.x + face.w / 2.0 - 0.5) * t.scale / 100.0 + t.x / 100.0;
    if x < 0.5 {
        Place::Right
    } else {
        Place::Usual
    }
}

type Around = (Graphic, Vec<crate::faces::Face>, Vec<(f64, f64)>);

/// What a graphic keeps off in a frame. `None` when it stays where its
/// layout puts it.
fn around(
    p: &Project,
    edit: &Edit,
    segs: &[TimelineSegment],
    shown: &[Resolved],
    r: &Resolved,
    (width, height): (u32, u32),
    fit: &str,
) -> Option<Around> {
    let g = r.placed.graphic.as_ref()?;
    if g.over_face || g.layout == "mark" || g.layout == "drawing" {
        return None;
    }
    if picture_over(edit, shown, r) {
        return None;
    }
    let faces = faces_under(p, segs, r, (width, height), fit);
    if faces.is_empty() {
        return None;
    }
    let captions: Vec<(f64, f64)> = faces
        .iter()
        .filter_map(|f| crate::captions::band_with(Some(f), (width, height), &edit.captions))
        .collect();
    Some(((**g).clone(), faces, captions))
}

fn track_shows(edit: &Edit, track: &str) -> bool {
    edit.tracks
        .iter()
        .any(|t| t.id == track && t.kind == TrackKind::Video && !t.hidden)
}

fn picture_over(edit: &Edit, shown: &[Resolved], r: &Resolved) -> bool {
    shown.iter().any(|o| {
        o.placed.graphic.is_none()
            && track_shows(edit, &o.placed.track)
            && o.placed.transform == crate::model::Transform::default()
            && o.placed.keyframes.is_empty()
            && o.out_start <= r.out_start + 0.05
            && o.out_end >= r.out_end - 0.05
    })
}

fn faces_under(
    p: &Project,
    segs: &[TimelineSegment],
    r: &Resolved,
    (width, height): (u32, u32),
    fit: &str,
) -> Vec<crate::faces::Face> {
    let mut faces = Vec::new();
    for s in segs
        .iter()
        .filter(|s| s.out_end > r.out_start && s.out_start < r.out_end)
    {
        let Ok(item) = p.media(&s.media_id) else {
            continue;
        };
        let (Some(w), Some(h)) = (item.info.width, item.info.height) else {
            continue;
        };
        let src = |t: f64| s.src_start + (t.clamp(s.out_start, s.out_end) - s.out_start) * s.speed;
        let Some(face) = crate::faces::cached(p, &s.media_id).and_then(|f| {
            f.main_face(src(r.out_start), src(r.out_end).max(src(r.out_start) + 0.5))
        }) else {
            continue;
        };
        // Probe's size is already the picture as shown.
        faces.push(crate::faces::in_frame(&face, (w, h), (width, height), fit));
    }
    faces
}

const BESIDE_WIDE: f64 = 0.58;
pub(crate) const BESIDE_TALL: f64 = 0.47;

fn beside(faces: &[crate::faces::Face], tall: bool) -> (Place, Room) {
    let face = faces
        .iter()
        .max_by(|a, b| (a.w * a.h).total_cmp(&(b.w * b.h)));
    let thousandths = |v: f64| (v * 1000.0).round() as i32;
    if tall {
        // Their hair starts above the box around their face.
        let top = face.map_or(0.2, |f| f.y - 0.2 * f.h);
        let dy = (BESIDE_TALL + 0.02 - top).clamp(0.0, BESIDE_TALL);
        let place = Place::Beside {
            x: 0,
            y: 0,
            w: 1000,
            h: thousandths(BESIDE_TALL),
        };
        return (
            place,
            Room {
                scale: 1.0,
                dx: 0.0,
                dy: round3(dy),
            },
        );
    }
    let centre = face.map_or(0.5, |f| f.x + f.w / 2.0);
    let free = 1.0 - BESIDE_WIDE;
    // Never moved the way that would uncover the frame's edge on their side.
    let (x, dx) = if centre <= 0.55 {
        (free, (free / 2.0 - centre).min(0.0))
    } else {
        (0.0, (1.0 - free / 2.0 - centre).max(0.0))
    };
    let place = Place::Beside {
        x: thousandths(x),
        y: 0,
        w: thousandths(BESIDE_WIDE),
        h: 1000,
    };
    (
        place,
        Room {
            scale: 1.0,
            dx: round3(dx),
            dy: 0.0,
        },
    )
}

fn beside_of(
    p: &Project,
    edit: &Edit,
    segs: &[TimelineSegment],
    shown: &[Resolved],
    r: &Resolved,
    frame: (u32, u32),
    fit: &str,
) -> Option<(Place, Room)> {
    let g = r.placed.graphic.as_ref()?;
    if g.layout != "drawing"
        || !g.blend.iter().any(|b| b == "beside")
        || picture_over(edit, shown, r)
    {
        return None;
    }
    Some(beside(
        &faces_under(p, segs, r, frame, fit),
        frame.1 > frame.0,
    ))
}

pub(crate) struct DrawingAbove {
    pub from: f64,
    pub to: f64,
    /// How far the shot moves down, as a fraction of the height.
    pub down: f64,
}

pub(crate) fn drawings_above(
    p: &Project,
    edit: &Edit,
    segs: &[TimelineSegment],
    frame: (u32, u32),
    fit: &str,
) -> Vec<DrawingAbove> {
    if frame.1 <= frame.0 {
        return Vec::new();
    }
    let (shown, _) = layout::resolve(edit, segs);
    shown
        .iter()
        .filter(|r| track_shows(edit, &r.placed.track))
        .filter_map(|r| {
            let (_, room) = beside_of(p, edit, segs, &shown, r, frame, fit)?;
            // Halfway through its move in and out, the shot counts as moved.
            Some(DrawingAbove {
                from: r.out_start + ROOM_EASE / 2.0,
                to: r.out_end - ROOM_EASE / 2.0,
                down: room.dy,
            })
        })
        .collect()
}

/// Seconds the shot takes to move into its room and back.
const ROOM_EASE: f64 = 0.4;

/// The keyframes of a piece starting at `start` on the output: (seconds into
/// the piece, values).
fn room_keys(
    start: f64,
    len: f64,
    windows: &[&(f64, f64, Room)],
) -> Vec<(f64, crate::model::TransformValues)> {
    let still = Room {
        scale: 1.0,
        dx: 0.0,
        dy: 0.0,
    };
    let at = |t: f64| -> (f64, Room) {
        windows
            .iter()
            .map(|(a, b, room)| {
                let (a, b) = (a - start, b - start);
                let e = ROOM_EASE.min((b - a) / 2.0).max(1e-3);
                let k = ((t - a) / e).min((b - t) / e).clamp(0.0, 1.0);
                (k * k * (3.0 - 2.0 * k), *room)
            })
            .max_by(|x, y| x.0.total_cmp(&y.0))
            .unwrap_or((0.0, still))
    };
    let mut times = vec![0.0, len];
    for (a, b, _) in windows {
        let (a, b) = (a - start, b - start);
        let e = ROOM_EASE.min((b - a) / 2.0);
        for k in 0..=4 {
            let f = k as f64 / 4.0;
            times.push(a + e * f);
            times.push(b - e * f);
        }
    }
    times.retain(|t| (0.0..=len).contains(t));
    times.sort_by(f64::total_cmp);
    times.dedup_by(|x, y| (*x - *y).abs() < 1e-3);
    times
        .into_iter()
        .map(|t| {
            let (k, room) = at(t);
            let v = crate::model::TransformValues {
                x: Some(round3(room.dx * 100.0 * k)),
                y: Some(round3(room.dy * 100.0 * k)),
                scale: Some(round3(100.0 + (room.scale * 100.0 - 100.0) * k)),
                ..Default::default()
            };
            (round3(t), v)
        })
        .collect()
}

/// The shot scaled about the frame's centre to `scale`, then moved by `dx`
/// and `dy` (fractions of the frame).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Room {
    pub scale: f64,
    pub dx: f64,
    pub dy: f64,
}

impl Room {
    fn moves(&self, f: &crate::faces::Face) -> crate::faces::Face {
        crate::faces::Face {
            x: 0.5 + (f.x - 0.5) * self.scale + self.dx,
            y: 0.5 + (f.y - 0.5) * self.scale + self.dy,
            w: f.w * self.scale,
            h: f.h * self.scale,
            score: f.score,
        }
    }
}

/// The smallest move of the shot that clears a place for the graphic. A move
/// that keeps the frame covered comes first; one that only uncovers a strip
/// at one edge never happens: it reads as a mistake.
fn room_for(
    layout: &str,
    usual: (f64, f64, f64, f64),
    faces: &[crate::faces::Face],
    captions: &[(f64, f64)],
    tall: bool,
) -> Option<Room> {
    if best_spot(layout, usual, faces, captions, tall, false)?.1 {
        return None;
    }
    let steps = |from: i32, to: i32| (from..=to).map(|k| k as f64 * 0.05);
    let mut best: Option<(f64, Room)> = None;
    for scale in [1.0, 1.15, 1.3, 0.85, 0.75] {
        for dx in steps(-6, 6) {
            for dy in steps(-6, 0) {
                let room = Room { scale, dx, dy };
                let moved: Vec<_> = faces.iter().map(|f| room.moves(f)).collect();
                let whole = moved
                    .iter()
                    .all(|f| f.x >= 0.0 && f.x + f.w <= 1.0 && f.y >= 0.02);
                // Changing size counts more than moving; uncovering an
                // edge most.
                let grown = (scale - 1.0) / 2.0 + 1e-9;
                let uncovers = dx.abs() > grown || dy.abs() > grown;
                let cost = (scale - 1.0).abs() * 2.0
                    + dx.abs()
                    + dy.abs()
                    + if uncovers { 1.0 } else { 0.0 };
                let strip = uncovers && scale > 0.9;
                if cost < 1e-9 || strip || !whole || best.is_some_and(|(c, _)| c <= cost) {
                    continue;
                }
                if best_spot(layout, usual, &moved, captions, tall, false).is_some_and(|b| b.1) {
                    best = Some((cost, room));
                }
            }
        }
    }
    best.map(|(_, room)| room)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn room_at(
    p: &Project,
    edit: &Edit,
    segs: &[TimelineSegment],
    shown: &[Resolved],
    r: &Resolved,
    (width, height): (u32, u32),
    fit: &str,
    usual: (f64, f64, f64, f64),
) -> Option<Room> {
    if let Some((_, room)) = beside_of(p, edit, segs, shown, r, (width, height), fit) {
        return (room.dx != 0.0 || room.dy != 0.0).then_some(room);
    }
    let (g, faces, captions) = around(p, edit, segs, shown, r, (width, height), fit)?;
    if g.blend.iter().any(|b| b == "behind") {
        return None;
    }
    room_for(&g.layout, usual, &faces, &captions, height > width)
}

/// `behind`: `faces` are the whole people, and a plate may tuck a little
/// behind them but no more.
fn spot_for(
    layout: &str,
    usual: (f64, f64, f64, f64),
    faces: &[crate::faces::Face],
    captions: &[(f64, f64)],
    tall: bool,
    behind: bool,
) -> Place {
    let (x0, y0, x1, _) = usual;
    let Some(((x, y), _)) = best_spot(layout, usual, faces, captions, tall, behind) else {
        return Place::Usual;
    };
    let thousandths = |v: f64| (v * 1000.0).round() as i32;
    let (dx, dy) = (thousandths(x - x0), thousandths(y - y0));
    if dy == 0 && dx == 0 {
        Place::Usual
    } else if dy == 0
        && (x - (1.0 - x1)).abs() < 1e-9
        && matches!(layout, "lower" | "stat" | "list" | "chart")
        && !behind
    {
        Place::Right
    } else {
        Place::Moved { dx, dy }
    }
}

/// The plate's top left (fractions of the frame), and whether it's clear.
fn best_spot(
    layout: &str,
    usual: (f64, f64, f64, f64),
    faces: &[crate::faces::Face],
    captions: &[(f64, f64)],
    tall: bool,
    behind: bool,
) -> Option<((f64, f64), bool)> {
    let (x0, y0, x1, y1) = usual;
    let (w, h) = (x1 - x0, y1 - y0);
    // How much of the faces and of the captions a plate at (x, y) covers:
    // over a tenth of a face counts, as anywhere else in the engine. Behind
    // the speaker: how much of the plate the person hides, over 15%.
    let cost = |x: f64, y: f64| {
        let face = faces
            .iter()
            .map(|f| {
                let across = ((x + w).min(f.x + f.w) - x.max(f.x)).max(0.0);
                let down = ((y + h).min(f.y + f.h) - y.max(f.y)).max(0.0);
                let (share, allowed) = if behind {
                    (across * down / (w * h).max(1e-9), 0.15)
                } else {
                    (across * down / (f.w * f.h).max(1e-9), 0.1)
                };
                if share > allowed {
                    share
                } else {
                    0.0
                }
            })
            .sum::<f64>();
        let caption = captions
            .iter()
            .map(|(top, bottom)| ((y + h).min(*bottom) - y.max(*top)).max(0.0))
            .sum::<f64>();
        (face, caption)
    };
    const SAFE: f64 = 0.05;
    const GAP: f64 = 0.02;
    let mut xs = vec![x0];
    if matches!(layout, "lower" | "stat" | "list" | "chart") {
        xs.push(1.0 - x1);
    }
    xs.push((1.0 - w) / 2.0);
    let top = faces.iter().map(|f| f.y).fold(f64::MAX, f64::min);
    let bottom = faces.iter().map(|f| f.y + f.h).fold(f64::MIN, f64::max);
    let mut ys = vec![y0, top - GAP - h, bottom + GAP];
    if behind {
        xs.extend([SAFE, 1.0 - SAFE - w]);
        ys.push(if tall { apps::TOP } else { SAFE });
    }
    // In order of preference: where its layout puts it, its side swapped,
    // centred; then above the face, then below it.
    let spots = ys
        .iter()
        .flat_map(|y| xs.iter().map(move |x| (*x, *y)))
        .filter(|&(x, y)| {
            let (top, bottom) = if tall {
                (apps::TOP, apps::BOTTOM)
            } else {
                (SAFE, 1.0 - SAFE)
            };
            let right = if tall && y + h > apps::RAIL_TOP {
                apps::RAIL
            } else {
                1.0 - SAFE
            };
            x >= SAFE - 1e-9 && x + w <= right + 1e-9 && y >= top - 1e-9 && y + h <= bottom + 1e-9
        })
        .collect::<Vec<_>>();
    if let Some(&clear) = spots.iter().find(|(x, y)| cost(*x, *y) == (0.0, 0.0)) {
        return Some((clear, true));
    }
    spots
        .iter()
        .min_by(|a, b| {
            let (fa, ca) = cost(a.0, a.1);
            let (fb, cb) = cost(b.0, b.1);
            fa.total_cmp(&fb).then(ca.total_cmp(&cb))
        })
        .map(|&spot| (spot, false))
}

#[allow(clippy::too_many_arguments)]
fn as_placed(
    renderer: &mut denkocut_motion::Renderer,
    p: &Project,
    edit: &Edit,
    segs: &[TimelineSegment],
    shown: &[Resolved],
    r: Option<&Resolved>,
    mut d: denkocut_motion::Graphic,
    frame: (u32, u32),
    fit: &str,
) -> denkocut_motion::Graphic {
    let Some(r) = r else {
        return d;
    };
    d.scene = timed(p, edit, segs, r, d.scene);
    if let (Scene::Mark { area }, Some(g)) = (&mut d.scene, &r.placed.graphic) {
        if let (Some(on), Some(given)) = (&g.on, g.area) {
            *area = marked_area(p, edit, on, given, frame, fit);
        }
    }
    if let Ok(plate) = renderer.plate(&d) {
        d.place = place_for(p, edit, segs, shown, r, frame, fit, plate);
    }
    d
}

fn as_placed_by_id(
    p: &Project,
    edit: &Edit,
    id: &str,
    d: denkocut_motion::Graphic,
    frame: (u32, u32),
    fit: &str,
) -> denkocut_motion::Graphic {
    let segs = crate::render::segments(p, edit);
    let (shown, _) = layout::resolve(edit, &segs);
    let r = shown.iter().find(|r| r.placed.id == id);
    let mut renderer = denkocut_motion::Renderer::new();
    as_placed(&mut renderer, p, edit, &segs, &shown, r, d, frame, fit)
}

/// A preset's shape that no target has is cropped to fill, as its export is.
fn framing(p: &Project, name: &str, size: (u32, u32)) -> ((u32, u32), String) {
    match p.target(name) {
        Ok(t) => ((t.width, t.height), t.fit.clone()),
        Err(_) => (size, "fill".into()),
    }
}

pub fn render_key(d: &denkocut_motion::Graphic) -> String {
    // A picture changed in place keeps its path, so its size and time count too.
    let pictures: Vec<Value> = match &d.scene {
        Scene::Drawing(drawing) => drawing
            .parts
            .iter()
            .filter_map(|part| part.image.as_ref())
            .map(|file| {
                let stamp = fs::metadata(file).ok().map(|m| {
                    let at = m
                        .modified()
                        .ok()
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map(|t| t.as_millis());
                    (m.len(), at)
                });
                json!([file, stamp])
            })
            .collect(),
        _ => Vec::new(),
    };
    let ingredients =
        json!({ "renderer": denkocut_motion::RENDERER, "graphic": d, "pictures": pictures });
    Sha256::digest(ingredients.to_string().as_bytes())
        .iter()
        .take(16)
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn render_paths(p: &Project, key: &str) -> (PathBuf, PathBuf) {
    let dir = renders_dir(p);
    (
        dir.join(format!("{key}.mov")),
        dir.join(format!("{key}.checks.json")),
    )
}

/// The Custom preset has no shape of its own: its graphics draw at whatever
/// size it's set to.
pub(crate) fn render_shapes(p: &Project) -> Vec<(String, (u32, u32))> {
    let mut shapes: Vec<(String, (u32, u32))> = p
        .file
        .targets
        .iter()
        .map(|t| (t.name.clone(), (t.width, t.height)))
        .collect();
    for preset in crate::presets::list(p) {
        let (Some(w), Some(h)) = (preset.width, preset.height) else {
            continue;
        };
        if preset.aspect == "custom" {
            continue;
        }
        if !shapes.iter().any(|(name, _)| *name == preset.aspect) {
            shapes.push((preset.aspect, (w, h)));
        }
    }
    shapes
}

/// Renders at half size (previews) and presets set smaller use the full-size
/// graphic of the same shape.
pub(crate) fn render_size(p: &Project, size: (u32, u32), name: &str) -> (u32, u32) {
    let same_shape = |(w, h): (u32, u32)| {
        let a = size.0 as f64 * h as f64;
        let b = size.1 as f64 * w as f64;
        (a - b).abs() <= 0.01 * a.max(b)
    };
    let shapes = render_shapes(p);
    shapes
        .iter()
        .find(|(n, s)| n == name && same_shape(*s))
        .or_else(|| shapes.iter().find(|(_, s)| same_shape(*s)))
        .map(|(_, s)| *s)
        .unwrap_or(size)
}

pub(crate) fn item_json(
    item: &Placed,
    g: &Graphic,
    out_start: f64,
    out_end: f64,
    status: &str,
) -> Value {
    let mut value = json!({
        "id": item.id,
        "track": item.track,
        "kind": "graphic",
        "media_id": null,
        "file": null,
        "media_kind": null,
        "at": item.at,
        "src_in": round3(item.src_in),
        "length": round3(item.length),
        "gain_db": item.gain_db,
        "speed": item.speed,
        "out_start": round3(out_start),
        "out_end": round3(out_end),
        "status": status,
        "graphic": graphic_json(g),
    });
    crate::piece::extend_placed_json(&mut value, item, out_start);
    value
}

fn graphic_json(g: &Graphic) -> Value {
    let mut out = json!({
        "layout": g.layout,
        "main": g.main,
        "small": g.small,
        "seconds": round3(g.seconds),
        "blend": g.blend,
        "moment": g.moment,
    });
    if let (Some(on), Some(area)) = (&g.on, g.area) {
        out["on"] = json!(on);
        out["box"] = json!(area);
    }
    if let Some(d) = &g.drawing {
        out["drawing"] = json!(d);
    }
    out
}

pub(crate) fn add_renders(
    p: &Project,
    edit: &Edit,
    target: &Target,
    tracks: &mut [Value],
) -> Result<()> {
    let proposals = p.proposals()?;
    let look = current_style(edit).look;
    let fps = fps(p, edit);
    let size = render_size(p, (target.width, target.height), &target.name);
    let segs = crate::render::segments(p, edit);
    let (shown, _) = layout::resolve(edit, &segs);
    let mut renderer = denkocut_motion::Renderer::new();
    for track in tracks.iter_mut() {
        let Some(items) = track.get_mut("items").and_then(Value::as_array_mut) else {
            continue;
        };
        for item in items.iter_mut().filter(|i| i["kind"] == "graphic") {
            let id = item["id"].as_str().unwrap_or_default().to_string();
            let Ok(g) = find(edit, &proposals, &id) else {
                continue;
            };
            let Some(d) = drawn(&g, &look, size, fps, Place::Usual) else {
                continue;
            };
            let r = shown.iter().find(|r| r.placed.id == id);
            let frame = (target.width, target.height);
            let d = as_placed(
                &mut renderer,
                p,
                edit,
                &segs,
                &shown,
                r,
                d,
                frame,
                &target.fit,
            );
            let (mov, _) = render_paths(p, &render_key(&d));
            item["render"] = json!({
                "status": if mov.is_file() { "ready" } else { "missing" },
                "path": mov.display().to_string(),
                "width": d.width,
                "height": d.height,
                "fps": d.fps,
                "frames": d.frames(),
                "place": d.place,
            });
        }
    }
    Ok(())
}

fn shape(p: &Project, target: &str) -> Result<(String, (u32, u32))> {
    let wanted = target.replace([':', '/'], "x");
    let shapes = render_shapes(p);
    shapes
        .iter()
        .find(|(name, _)| *name == wanted)
        .cloned()
        .ok_or_else(|| {
            let names: Vec<&str> = shapes.iter().map(|(n, _)| n.as_str()).collect();
            invalid(format!(
                "unknown target '{target}'. Shapes: {}",
                names.join(", ")
            ))
        })
}

pub(crate) fn frame_target(p: &Project, name: &str) -> Result<Target> {
    let (name, size) = shape(p, name)?;
    let ((width, height), fit) = framing(p, &name, size);
    Ok(Target {
        name,
        width,
        height,
        fit,
    })
}

pub fn render_now(
    tools: &Tools,
    p: &Project,
    id: &str,
    target: &str,
    dry_run: bool,
) -> Result<Value> {
    let edit = p.edit()?;
    let proposals = p.proposals()?;
    let g = find(&edit, &proposals, id)?;
    let (name, size) = shape(p, target)?;
    let style = current_style(&edit);
    let (frame, fit) = framing(p, &name, size);
    let d = drawn(&g, &style.look, size, fps(p, &edit), Place::Usual)
        .ok_or_else(|| conflict(retired_message(id)))?;
    let segs = crate::render::segments(p, &edit);
    let (shown, _) = layout::resolve(&edit, &segs);
    let mut renderer = denkocut_motion::Renderer::new();
    let (d, cut, note, _) = match shown.iter().find(|r| r.placed.id == id) {
        Some(r) => placed_with_cut(
            tools,
            &mut renderer,
            p,
            &edit,
            &segs,
            &shown,
            r,
            d,
            frame,
            &fit,
        ),
        None => (d, None, None, None),
    };
    let (mov, checks) = render_paths(p, &render_key(&d));
    let status = if mov.is_file() {
        "ready"
    } else if dry_run {
        "missing"
    } else {
        draw(tools, &d, &mov, &checks, cut.as_ref(), note)?;
        "drawn"
    };
    Ok(json!({
        "item": id,
        "target": name,
        "status": status,
        "path": mov.display().to_string(),
        "width": d.width,
        "height": d.height,
        "fps": d.fps,
        "frames": d.frames(),
        "seconds": round3(d.seconds),
        "place": d.place,
        "checks": read_checks(&checks),
        "warnings": style.warning.into_iter().collect::<Vec<_>>(),
    }))
}

pub fn tall_unchecked(p: &Project) -> Option<String> {
    let video = p.file.media.iter().find(|m| m.info.has_video)?;
    let tall = video.info.height? > video.info.width?;
    (tall && render_shapes(p).iter().any(|(name, _)| name == "9x16")).then(|| {
        "Checked in 16x9, but this video is vertical: run it with --target 9x16 too, where text must be bigger and clear of the apps' buttons.".to_string()
    })
}

fn retired_message(id: &str) -> String {
    format!("{id} is a custom HTML graphic, which DenkoCut no longer draws: place a stat, title, lower third or quote instead")
}

/// Most of a graphic behind the speaker must still show.
const MOST_HIDDEN: f64 = 0.4;

fn behind_check(hidden: f64, in_front: bool) -> denkocut_motion::Check {
    let pct = (hidden * 100.0).round();
    denkocut_motion::Check {
        name: "Seen behind the speaker".into(),
        passed: true,
        detail: if in_front {
            format!(
                "In front of the speaker in this format: behind them, they'd hide {pct}% of it (over {}%), as the shot has no room around them.",
                MOST_HIDDEN * 100.0
            )
        } else {
            format!("The speaker hides {pct}% of it.")
        },
    }
}

fn hidden_share(
    tools: &Tools,
    d: &denkocut_motion::Graphic,
    cut: &crate::cutout::Cut,
) -> Result<f64> {
    let i = d.shown() as usize;
    let t = i as f64 / d.fps as f64;
    let frame = denkocut_motion::Renderer::new()
        .frame(d, t, 0.25)
        .map_err(drawing_error)?;
    let only = cut.only(i);
    let masks = only.masks(tools)?;
    let mut rgba = frame.rgba.clone();
    only.apply(&masks, i, (frame.width, frame.height), &mut rgba);
    // Only the words count: the dimmed room around them is fainter than this.
    let least = match d.place {
        Place::Behind { .. } => 230,
        _ => 0,
    };
    let alpha = |px: &[u8]| {
        px.as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[3] > least || least == 0)
            .map(|p| p[3] as f64)
            .sum::<f64>()
    };
    Ok(1.0 - alpha(&rgba) / alpha(&frame.rgba).max(1.0))
}

/// Behind the speaker, where they'd hide too much of it in this frame, it's
/// in front of them instead. A cut that can't be measured is kept: drawing
/// it says why.
#[allow(clippy::too_many_arguments)]
fn placed_with_cut(
    tools: &Tools,
    renderer: &mut denkocut_motion::Renderer,
    p: &Project,
    edit: &Edit,
    segs: &[TimelineSegment],
    shown: &[Resolved],
    r: &Resolved,
    d: denkocut_motion::Graphic,
    frame: (u32, u32),
    fit: &str,
) -> (
    denkocut_motion::Graphic,
    Option<crate::cutout::Cut>,
    Option<denkocut_motion::Check>,
    Option<Room>,
) {
    let room =
        |renderer: &mut denkocut_motion::Renderer, r: &Resolved, d: &denkocut_motion::Graphic| {
            let usual = denkocut_motion::Graphic {
                place: Place::Usual,
                ..d.clone()
            };
            let plate = renderer.plate(&usual).ok()?;
            room_at(p, edit, segs, shown, r, frame, fit, plate)
        };
    let stage = r
        .placed
        .graphic
        .as_ref()
        .is_some_and(|g| g.layout == "stage");
    // A stage fills the frame: without the speaker cut out, it would hide them.
    let is_behind = |r: &Resolved| {
        stage
            || r.placed
                .graphic
                .as_ref()
                .is_some_and(|g| g.blend.iter().any(|b| b == "behind"))
    };
    let mut placed = as_placed(
        renderer,
        p,
        edit,
        segs,
        shown,
        Some(r),
        d.clone(),
        frame,
        fit,
    );
    if !is_behind(r) {
        let room = room(renderer, r, &placed);
        return (placed, None, None, room);
    }
    let Some(mut cut) =
        crate::cutout::Cut::plan(p, edit, segs, r, placed.fps, placed.frames(), frame, fit)
    else {
        return (placed, None, None, None);
    };
    cut.outline = stage;
    placed.cut = Some(cut.key());
    match hidden_share(tools, &placed, &cut) {
        Ok(hidden) if hidden > MOST_HIDDEN && !stage => {
            let mut front = r.clone();
            if let Some(g) = &mut front.placed.graphic {
                g.blend.retain(|b| b != "behind");
            }
            let mut d = as_placed(renderer, p, edit, segs, shown, Some(&front), d, frame, fit);
            // Its own render, so its note is kept with it.
            d.cut = Some(format!("in-front-{}", cut.key()));
            let room = room(renderer, &front, &d);
            (d, None, Some(behind_check(hidden, true)), room)
        }
        Ok(hidden) => (placed, Some(cut), Some(behind_check(hidden, false)), None),
        Err(_) => (placed, Some(cut), None, None),
    }
}

fn draw(
    tools: &Tools,
    d: &denkocut_motion::Graphic,
    mov: &Path,
    checks: &Path,
    cut: Option<&crate::cutout::Cut>,
    note: Option<denkocut_motion::Check>,
) -> Result<()> {
    if let Some(dir) = mov.parent() {
        fs::create_dir_all(dir)?;
    }
    // Found before FFmpeg starts, so a missing model leaves nothing behind.
    let masks = cut.map(|c| c.masks(tools)).transpose()?;

    let partial = temp_beside(mov, "mov");
    let mut child = command(tools.ffmpeg()?)
        .args(["-y", "-hide_banner", "-v", "error", "-nostdin"])
        .args(["-f", "rawvideo", "-pix_fmt", "rgba", "-s"])
        .arg(format!("{}x{}", d.width, d.height))
        .arg("-r")
        .arg(d.fps.to_string())
        .args(["-i", "-", "-c:v", "qtrle", "-pix_fmt", "argb"])
        .arg(&partial)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| tool_missing(format!("could not start ffmpeg: {e}")))?;
    let drawn = match child.stdin.take() {
        Some(mut stdin) => {
            let mut i = 0;
            denkocut_motion::Renderer::new().render(d, 1.0, |f| match (cut, &masks) {
                (Some(cut), Some(masks)) => {
                    let mut rgba = f.rgba.clone();
                    cut.apply(masks, i, (f.width, f.height), &mut rgba);
                    i += 1;
                    stdin.write_all(&rgba)
                }
                _ => stdin.write_all(&f.rgba),
            })
        }
        None => Err(denkocut_motion::Error::Invalid(
            "ffmpeg took no input".into(),
        )),
    };
    let out = child.wait_with_output()?;
    if !out.status.success() {
        let _ = fs::remove_file(&partial);
        return Err(Error::ToolFailed {
            tool: "ffmpeg (graphic)".into(),
            code: out.status.code(),
            stderr: last_lines(&String::from_utf8_lossy(&out.stderr), 15),
        });
    }
    let mut found = match drawn {
        Ok(found) => found,
        Err(e) => {
            let _ = fs::remove_file(&partial);
            return Err(drawing_error(e));
        }
    };
    found.extend(note);
    crate::util::write_atomic(checks, json!({ "checks": found }).to_string().as_bytes())?;
    fs::rename(&partial, mov)?;
    Ok(())
}

fn drawing_error(e: denkocut_motion::Error) -> Error {
    match e {
        denkocut_motion::Error::Font { .. } => not_found(e.to_string()),
        denkocut_motion::Error::Write(e) => e.into(),
        e => invalid(e.to_string()),
    }
}

pub const PREVIEW_SIZE: u32 = 960;

pub struct PreviewArgs {
    pub item: Option<String>,
    pub layout: Option<String>,
    pub main: Option<String>,
    pub small: Option<String>,
    pub icon: Option<String>,
    pub drawing: Option<Drawing>,
    pub seconds: Option<f64>,
    pub target: String,
    pub still: bool,
    pub at: Option<f64>,
    pub size: Option<u32>,
    pub strip: bool,
}

fn previews_dir(p: &Project) -> PathBuf {
    p.dir.join("cache").join("graphics")
}

fn unplaced(a: &PreviewArgs) -> Result<Graphic> {
    let layout = a.layout.clone().unwrap_or_else(|| "title".into());
    if !LAYOUTS.contains(&layout.as_str()) {
        return Err(invalid(format!(
            "--layout is one of {}",
            LAYOUTS.join(", ")
        )));
    }
    if layout == "mark" {
        return Err(invalid(
            "a mark is drawn on its picture: place it (`graphic --layout mark --on <item> --box x,y,w,h`), then look at it with --item",
        ));
    }
    let main = text_arg("main", &a.main, 200)?.unwrap_or_default();
    let drawing = a.drawing.clone();
    if (layout == "drawing") != drawing.is_some() {
        return Err(invalid(
            "--layout drawing goes with --drawing (its parts, as JSON), and only with it",
        ));
    }
    if main.is_empty() && drawing.is_none() {
        return Err(invalid(
            "give --item (a graphic on the timeline) or --main (the text of one not placed yet)",
        ));
    }
    let seconds = a.seconds.unwrap_or(DEFAULT_SECONDS);
    if !seconds.is_finite() || !(MIN_SECONDS..=MAX_SECONDS).contains(&seconds) {
        return Err(invalid("--seconds is 1 to 20"));
    }
    let small = text_arg("small", &a.small, 300)?.unwrap_or_default();
    let icons = a.icon.as_deref().map(parse_icons).unwrap_or_default();
    check_parts(&layout, &main, &small, &icons)?;
    Ok(Graphic {
        layout,
        main,
        small,
        seconds: round3(seconds),
        blend: Vec::new(),
        moment: None,
        over_face: false,
        on: None,
        area: None,
        icons,
        drawing,
    })
}

/// The long side of the stills an agent looks at.
const LOOK_SIZE: u32 = 640;

pub fn preview(tools: &Tools, p: &Project, a: &PreviewArgs) -> Result<Value> {
    let edit = p.edit()?;
    let proposals = p.proposals()?;
    let g = match &a.item {
        Some(id)
            if a.layout.is_some()
                || a.main.is_some()
                || a.small.is_some()
                || a.drawing.is_some()
                || a.seconds.is_some() =>
        {
            return Err(invalid(format!(
                "give --item {id} or a graphic's --layout and text, not both"
            )))
        }
        Some(id) => find(&edit, &proposals, id)?,
        None => unplaced(a)?,
    };
    let (name, size) = shape(p, &a.target)?;
    let long = a.size.unwrap_or(PREVIEW_SIZE);
    if !(64..=3840).contains(&long) {
        return Err(invalid("--size is 64 to 3840 pixels"));
    }
    let style = current_style(&edit);
    let mut d = drawn(&g, &style.look, size, fps(p, &edit), Place::Usual)
        .ok_or_else(|| conflict(retired_message(a.item.as_deref().unwrap_or("it"))))?;
    if a.item.is_none() {
        if let Scene::Drawing(drawing) = &mut d.scene {
            *drawing = with_pictures(p, drawing.clone())?;
        }
        denkocut_motion::Renderer::new()
            .plate(&d)
            .map_err(drawing_error)?;
    }
    let d = match &a.item {
        Some(id) => {
            let (frame, fit) = framing(p, &name, size);
            as_placed_by_id(p, &edit, id, d, frame, &fit)
        }
        None => d,
    };
    let scale = long as f64 / d.width.max(d.height) as f64;
    let (width, height) = d.size_at(scale);
    let key = render_key(&d);
    // The graphic's own key comes first: `clear_old_previews` keeps by it.
    let cut = match (&a.item, a.still) {
        (Some(id), false) => played_cut(tools, p, &edit, id, &g, &style.look, &name, size),
        _ => None,
    };
    let stem = match &cut {
        Some((d, _)) => {
            let cut_key: String = render_key(d).chars().take(8).collect();
            previews_dir(p).join(format!("{key}-{cut_key}-{width}x{height}"))
        }
        None => previews_dir(p).join(format!("{key}-{width}x{height}")),
    };
    let at = match a.at {
        Some(_) if !a.still => return Err(invalid("--at picks the moment of a --still")),
        Some(t) if !(0.0..=d.seconds).contains(&t) => {
            return Err(invalid(format!(
                "--at is a moment of the graphic, 0 to {} seconds",
                round3(d.seconds)
            )))
        }
        at => at,
    };
    let frames = if a.still {
        vec![still_png(p, &d, scale, None, at)?]
    } else {
        if !stem.is_dir() {
            match &cut {
                Some((d, cut)) => draw_previews(d, scale, &stem, Some((tools, cut)))?,
                None => draw_previews(&d, scale, &stem, None)?,
            }
            clear_old_previews(p, &edit, &proposals, &key);
        }
        (0..d.frames())
            .map(|i| stem.join(format!("{i:04}.png")))
            .collect()
    };
    let mut out = json!({
        "target": name,
        "width": width,
        "height": height,
        "fps": d.fps,
        "seconds": round3(d.seconds),
        "still": a.still,
        "frames": frames.iter().map(|f| f.display().to_string()).collect::<Vec<_>>(),
        "warnings": style.warning.into_iter().collect::<Vec<_>>(),
    });
    if let Some(id) = &a.item {
        out["item"] = json!(id);
        if a.still {
            let (stills, warnings) = over_frames(tools, p, &edit, &proposals, id, &g, &style.look);
            out["stills"] = json!(stills);
            out["stills_allowed"] = json!(p.file.agents_see_stills);
            if let Some(list) = out["warnings"].as_array_mut() {
                list.extend(warnings.into_iter().map(Value::from));
            }
        }
    }
    if !a.still {
        out["shown"] = json!(d.shown());
    }
    if a.strip {
        out["strip"] = strip(p, &d)?;
        out["stills_allowed"] = json!(p.file.agents_see_stills);
    }
    Ok(out)
}

const STRIP_SIZE: u32 = 400;
const MAX_SHEET: usize = 36;
const GREY: [u8; 3] = [72, 72, 72];

/// Its pictures go to an agent's AI service only when stills are allowed.
fn has_pictures(d: &denkocut_motion::Graphic) -> bool {
    matches!(&d.scene, Scene::Drawing(x) if x.parts.iter().any(|p| p.image.is_some()))
}

fn strip(p: &Project, d: &denkocut_motion::Graphic) -> Result<Value> {
    let scale = (STRIP_SIZE as f64 / d.width.max(d.height) as f64).min(1.0);
    let times: Vec<f64> = (1..=8)
        .map(|i| round3(d.seconds * i as f64 / 9.0))
        .collect();
    let (w, h) = d.size_at(scale);
    let file = previews_dir(p).join(format!("{}-strip-{w}x{h}.png", render_key(d)));
    if !file.is_file() {
        let mut renderer = denkocut_motion::Renderer::new();
        let frames = times
            .iter()
            .map(|t| renderer.frame(d, *t, scale))
            .collect::<std::result::Result<Vec<_>, _>>()
            .map_err(drawing_error)?;
        fs::create_dir_all(previews_dir(p))?;
        let tiled = denkocut_motion::Frame::tiled(&frames, 4, 8, GREY);
        crate::util::write_atomic(&file, &tiled.png()?)?;
    }
    Ok(json!({ "path": file.display().to_string(), "times": times, "footage": has_pictures(d) }))
}

pub fn sheet(p: &Project, a: &PreviewArgs) -> Result<Value> {
    let alone = a.item.is_none()
        && a.layout.is_none()
        && a.main.is_none()
        && a.small.is_none()
        && a.icon.is_none()
        && a.drawing.is_none()
        && a.seconds.is_none()
        && !a.still
        && a.at.is_none()
        && !a.strip;
    if !alone {
        return Err(invalid(
            "--sheet shows every graphic on the timeline: it takes only --target and --size",
        ));
    }
    let edit = p.edit()?;
    let style = current_style(&edit);
    let (name, size) = shape(p, &a.target)?;
    let (frame, fit) = framing(p, &name, size);
    let fps = fps(p, &edit);
    let segs = crate::render::segments(p, &edit);
    let (shown, _) = layout::resolve(&edit, &segs);
    let mut order: Vec<&Resolved> = shown
        .iter()
        .filter(|r| r.placed.graphic.is_some())
        .collect();
    order.sort_by(|x, y| x.out_start.total_cmp(&y.out_start));
    let mut warnings: Vec<String> = style.warning.into_iter().collect();
    if order.len() > MAX_SHEET {
        warnings.push(format!(
            "The sheet shows the first {MAX_SHEET} of the {} graphics.",
            order.len()
        ));
        order.truncate(MAX_SHEET);
    }
    let long = a.size.unwrap_or(match order.len() {
        0..=4 => 480,
        5..=9 => 400,
        _ => 320,
    });
    if !(64..=3840).contains(&long) {
        return Err(invalid("--size is 64 to 3840 pixels"));
    }
    let mut renderer = denkocut_motion::Renderer::new();
    let mut graphics = Vec::new();
    for r in order {
        let Some(g) = r.placed.graphic.as_deref() else {
            continue;
        };
        let Some(d) = drawn(g, &style.look, size, fps, Place::Usual) else {
            continue;
        };
        let d = as_placed(
            &mut renderer,
            p,
            &edit,
            &segs,
            &shown,
            Some(r),
            d,
            frame,
            &fit,
        );
        graphics.push((r.placed.id.clone(), d));
    }
    if graphics.is_empty() {
        return Err(not_found("there are no graphics on the timeline to show"));
    }
    let keys: Vec<String> = graphics.iter().map(|(_, d)| render_key(d)).collect();
    let hash: String = Sha256::digest(format!("{long} {}", keys.join(" ")).as_bytes())
        .iter()
        .take(8)
        .map(|b| format!("{b:02x}"))
        .collect();
    let file = previews_dir(p).join(format!("sheet-{hash}.png"));
    if !file.is_file() {
        let mut frames = Vec::with_capacity(graphics.len());
        for (_, d) in &graphics {
            let scale = (long as f64 / d.width.max(d.height) as f64).min(1.0);
            let t = d.shown() as f64 / d.fps as f64;
            frames.push(renderer.frame(d, t, scale).map_err(drawing_error)?);
        }
        let columns = (frames.len() as f64).sqrt().ceil() as usize;
        fs::create_dir_all(previews_dir(p))?;
        let tiled = denkocut_motion::Frame::tiled(&frames, columns, 12, GREY);
        crate::util::write_atomic(&file, &tiled.png()?)?;
    }
    Ok(json!({
        "target": name,
        "sheet": {
            "path": file.display().to_string(),
            "items": graphics.iter().map(|(id, _)| id.clone()).collect::<Vec<_>>(),
            "footage": graphics.iter().any(|(_, d)| has_pictures(d)),
        },
        "stills_allowed": p.file.agents_see_stills,
        "warnings": warnings,
    }))
}

fn still_png(
    p: &Project,
    d: &denkocut_motion::Graphic,
    scale: f64,
    cut: Option<(&Tools, &crate::cutout::Cut)>,
    at: Option<f64>,
) -> Result<PathBuf> {
    let (width, height) = d.size_at(scale);
    let frame = at.map_or(d.shown(), |t| {
        ((t * d.fps as f64).round() as u64).min(d.frames() - 1)
    });
    let moment = at.map_or(String::new(), |_| format!("-f{frame}"));
    let file = previews_dir(p).join(format!("{}{moment}-{width}x{height}.png", render_key(d)));
    if !file.is_file() {
        // As `render` times its frames, so this is that frame exactly.
        let t = frame as f64 * (1.0 / d.fps as f64);
        let mut picture = denkocut_motion::Renderer::new()
            .frame(d, t, scale)
            .map_err(drawing_error)?;
        if let Some((tools, cut)) = cut {
            let masks = cut.masks(tools)?;
            let size = (picture.width, picture.height);
            cut.apply(&masks, frame as usize, size, &mut picture.rgba);
        }
        fs::create_dir_all(previews_dir(p))?;
        crate::util::write_atomic(&file, &picture.png()?)?;
    }
    Ok(file)
}

/// With `id`'s waiting proposal applied, so a graphic waiting for review is
/// seen where it will land.
fn edit_with(edit: &Edit, proposals: &[ProposalView], id: &str) -> Edit {
    let mut out = edit.clone();
    if !edit.placed.iter().any(|x| x.id == id) {
        let waiting = proposals
            .iter()
            .find(|x| x.id == id && x.status == ProposalStatus::Proposed);
        if let Some(x) = waiting {
            crate::edit::apply_operation(&mut out, id, &x.operation);
        }
    }
    out
}

fn over_frames(
    tools: &Tools,
    p: &Project,
    edit: &Edit,
    proposals: &[ProposalView],
    id: &str,
    g: &Graphic,
    look: &Look,
) -> (Vec<Value>, Vec<String>) {
    let edit = edit_with(edit, proposals, id);
    let segs = crate::render::segments(p, &edit);
    let (shown, _) = layout::resolve(&edit, &segs);
    let Some(r) = shown.iter().find(|r| r.placed.id == id) else {
        return (Vec::new(), Vec::new());
    };
    let fps = fps(p, &edit);
    let mut renderer = denkocut_motion::Renderer::new();
    let (mut stills, mut warnings) = (Vec::new(), Vec::new());
    for target in &p.file.targets {
        let frame = (target.width, target.height);
        let size = render_size(p, frame, &target.name);
        let Some(d) = drawn(g, look, size, fps, Place::Usual) else {
            continue;
        };
        // Behind the speaker: the still shows them in front of it.
        let (d, cut, note, room) = placed_with_cut(
            tools,
            &mut renderer,
            p,
            &edit,
            &segs,
            &shown,
            r,
            d,
            frame,
            &target.fit,
        );
        let cut = cut.map(|c| c.only(d.shown() as usize));
        match over_frame(tools, p, &edit, r, &d, &target.fit, cut.as_ref(), room) {
            Ok(path) => {
                let mut still =
                    json!({ "target": target.name, "path": path.display().to_string() });
                if let Some(note) = &note {
                    still["behind"] = json!(note.detail);
                }
                if let Some(room) = room {
                    still["room"] = json!({
                        "scale": round3(room.scale * 100.0),
                        "x": round3(room.dx * 100.0),
                        "y": round3(room.dy * 100.0),
                    });
                }
                stills.push(still)
            }
            Err(e) => warnings.push(format!(
                "{id} couldn't be drawn over the video for {}: {e}",
                target.name
            )),
        }
    }
    (stills, warnings)
}

/// A mark is drawn over its own picture instead, framed and moved as the
/// render places it, on black.
#[allow(clippy::too_many_arguments)]
fn over_frame(
    tools: &Tools,
    p: &Project,
    edit: &Edit,
    r: &Resolved,
    d: &denkocut_motion::Graphic,
    fit: &str,
    cut: Option<&crate::cutout::Cut>,
    room: Option<Room>,
) -> Result<PathBuf> {
    let scale = LOOK_SIZE as f64 / d.width.max(d.height) as f64;
    let (w, h) = d.size_at(scale);
    let graphic = still_png(p, d, scale, cut.map(|c| (tools, c)), None)?;
    let step = 1.0 / d.fps as f64;
    let t = d.shown() as f64 * step;
    let at = (r.out_start + (t - r.placed.src_in).max(0.0))
        .min(r.out_end - step / 2.0)
        .max(r.out_start);
    let picture = r
        .placed
        .graphic
        .as_ref()
        .filter(|g| g.layout == "mark")
        .and_then(|g| g.on.as_deref())
        .and_then(|id| edit.placed.iter().find(|x| x.id == id));
    let (shot, moved) = match picture {
        Some(pic) => {
            let segs = crate::render::segments(p, edit);
            let (shown, _) = layout::resolve(edit, &segs);
            let start = shown
                .iter()
                .find(|x| x.placed.id == pic.id)
                .map_or(at, |x| x.out_start);
            let time = pic.src_in + (at - start).max(0.0) * pic.speed;
            let shot = crate::scopes::shot_of(p, edit, &pic.media_id, time, true)?;
            (shot, Some(pic.transform.clone()))
        }
        None => {
            let segs = crate::render::segments(p, edit);
            let moved = segs
                .iter()
                .find(|s| at >= s.out_start && at < s.out_end)
                .map(|s| {
                    crate::piece::transform_at(
                        &crate::piece::piece_effects(edit, s),
                        at - s.out_start,
                    )
                })
                .filter(|t| *t != crate::model::Transform::default());
            (crate::scopes::shot_at(p, edit, at, true)?, moved)
        }
    };
    let grade = shot.grade.clone().unwrap_or_default();
    let recipe = format!(
        "{}\n{}\n{:.3}\n{grade}\n{w}x{h}\n{fit}\n{moved:?}\n{room:?}",
        render_key(d),
        shot.fingerprint,
        shot.time
    );
    let hash: String = Sha256::digest(recipe.as_bytes())
        .iter()
        .take(8)
        .map(|b| format!("{b:02x}"))
        .collect();
    let path = previews_dir(p).join(format!("{}-over-{hash}.jpg", render_key(d)));
    if path.is_file() {
        return Ok(path);
    }
    let framed = if fit == "fit" {
        format!("scale={w}:{h}:force_original_aspect_ratio=decrease,pad={w}:{h}:(ow-iw)/2:(oh-ih)/2:black")
    } else {
        format!("scale={w}:{h}:force_original_aspect_ratio=increase,crop={w}:{h}")
    };
    let grade = if grade.is_empty() {
        String::new()
    } else {
        format!("{grade},")
    };
    let under = match &moved {
        Some(t) => format!(
            // The black ground is made from the frame itself, so it has the
            // frame's timestamp: a separate colour source can be drawn alone.
            "[0:v]{grade}{framed},setsar=1,split[a][b];[b]drawbox=c=black:t=fill[ground];[a]scale=iw*{k:.4}:ih*{k:.4}[pic];[ground][pic]overlay=x=(W-w)/2+{x:.4}*W:y=(H-h)/2+{y:.4}*H[bg]",
            k = t.scale / 100.0,
            x = t.x / 100.0,
            y = t.y / 100.0
        ),
        None => match room {
            // Moved to make room, over itself blurred, as the export does.
            Some(room) => format!(
                "[0:v]{grade}{framed},setsar=1,split[a][b];[b]gblur=sigma={sigma:.1},eq=brightness=-0.06[g];[a]scale=iw*{k:.4}:ih*{k:.4}[p];[g][p]overlay=x=(W-w)/2+{x:.4}*W:y=(H-h)/2+{y:.4}*H[bg]",
                sigma = 40.0 * w.max(h) as f64 / 1920.0,
                k = room.scale,
                x = room.dx,
                y = room.dy
            ),
            None => format!("[0:v]{grade}{framed},setsar=1[bg]"),
        },
    };
    let part = temp_beside(&path, "part.jpg");
    let mut cmd = command(tools.ffmpeg()?);
    cmd.args(["-y", "-hide_banner", "-loglevel", "error", "-nostdin"]);
    if !shot.still {
        cmd.args(["-ss", &format!("{:.3}", shot.time)]);
    }
    cmd.arg("-i").arg(&shot.file).arg("-i").arg(&graphic).args([
        "-filter_complex",
        &format!("{under};[bg][1:v]overlay=0:0:format=auto,format=yuvj420p"),
        "-frames:v",
        "1",
        "-q:v",
        "3",
        "-f",
        "image2",
    ]);
    cmd.arg(&part);
    crate::util::run(&mut cmd, "ffmpeg (graphic over the video)")?;
    fs::rename(&part, &path)?;
    Ok(path)
}

/// Made in a folder of its own and renamed when complete, so a failed or
/// interrupted drawing leaves nothing.
/// The graphic as it plays and its cut, when the speaker stands in front of
/// it in this shape.
#[allow(clippy::too_many_arguments)]
fn played_cut(
    tools: &Tools,
    p: &Project,
    edit: &Edit,
    id: &str,
    g: &Graphic,
    look: &Look,
    name: &str,
    size: (u32, u32),
) -> Option<(denkocut_motion::Graphic, crate::cutout::Cut)> {
    if g.layout != "stage" && !g.blend.iter().any(|b| b == "behind") {
        return None;
    }
    let segs = crate::render::segments(p, edit);
    let (shown, _) = layout::resolve(edit, &segs);
    let r = shown.iter().find(|r| r.placed.id == id)?;
    let d = drawn(g, look, size, fps(p, edit), Place::Usual)?;
    let (frame, fit) = framing(p, name, size);
    let mut renderer = denkocut_motion::Renderer::new();
    let (d, cut, _, _) = placed_with_cut(
        tools,
        &mut renderer,
        p,
        edit,
        &segs,
        &shown,
        r,
        d,
        frame,
        &fit,
    );
    Some((d, cut?))
}

fn draw_previews(
    d: &denkocut_motion::Graphic,
    scale: f64,
    dir: &Path,
    cut: Option<(&Tools, &crate::cutout::Cut)>,
) -> Result<()> {
    let masks = cut.map(|(tools, c)| c.masks(tools)).transpose()?;
    let partial = temp_beside(dir, "partial");
    fs::create_dir_all(&partial)?;
    let mut i = 0;
    let drawn = denkocut_motion::Renderer::new().render(d, scale, |f| {
        let png = match (cut, &masks) {
            (Some((_, cut)), Some(masks)) => {
                let mut rgba = f.rgba.clone();
                cut.apply(masks, i, (f.width, f.height), &mut rgba);
                denkocut_motion::Frame {
                    width: f.width,
                    height: f.height,
                    rgba,
                }
                .png()?
            }
            _ => f.png()?,
        };
        fs::write(partial.join(format!("{i:04}.png")), png)?;
        i += 1;
        Ok::<(), io::Error>(())
    });
    if let Err(e) = drawn {
        let _ = fs::remove_dir_all(&partial);
        return Err(drawing_error(e));
    }
    if let Err(e) = fs::rename(&partial, dir) {
        let _ = fs::remove_dir_all(&partial);
        // Another call drew the same frames first.
        if !dir.is_dir() {
            return Err(e.into());
        }
    }
    Ok(())
}

/// Remove the frames of graphics that aren't in the edit or waiting in it,
/// in any shape, except `keep`'s (single pictures are small and stay).
fn clear_old_previews(p: &Project, edit: &Edit, proposals: &[ProposalView], keep: &str) {
    let look = current_style(edit).look;
    let fps = fps(p, edit);
    let shapes = render_shapes(p);
    let mut keys = vec![keep.to_string()];
    let placed = edit.placed.iter().filter_map(|x| x.graphic.as_deref());
    let waiting = proposals
        .iter()
        .filter(|x| x.status == ProposalStatus::Proposed)
        .filter_map(|x| match &x.operation {
            Operation::PlaceGraphic { graphic, .. } => Some(&**graphic),
            _ => None,
        });
    for g in placed.chain(waiting) {
        for (_, size) in &shapes {
            for place in [Place::Usual, Place::Right] {
                keys.extend(drawn(g, &look, *size, fps, place).map(|d| render_key(&d)));
            }
        }
    }
    // Placed graphics are drawn as they play: moved off the face, a phrase
    // or a list timed to the voice, a mark on its picture.
    let segs = crate::render::segments(p, edit);
    let (shown, _) = layout::resolve(edit, &segs);
    let mut renderer = denkocut_motion::Renderer::new();
    for (name, size) in &shapes {
        let (frame, fit) = framing(p, name, *size);
        for r in &shown {
            let Some(g) = r.placed.graphic.as_deref() else {
                continue;
            };
            if let Some(d) = drawn(g, &look, *size, fps, Place::Usual) {
                let d = as_placed(
                    &mut renderer,
                    p,
                    edit,
                    &segs,
                    &shown,
                    Some(r),
                    d,
                    frame,
                    &fit,
                );
                keys.push(render_key(&d));
            }
        }
    }
    let Ok(entries) = fs::read_dir(previews_dir(p)) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        let current = name
            .split('-')
            .next()
            .is_some_and(|k| keys.iter().any(|x| x == k));
        if path.is_dir() && !name.starts_with('.') && !current {
            let _ = fs::remove_dir_all(&path);
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Blend {
    pub grade: bool,
    pub drift: bool,
    pub grain: bool,
    pub out_start: f64,
}

#[derive(Debug, Clone, Default)]
pub struct JobGraphics {
    /// (item id, its .mov, its checks file)
    ready: Vec<(String, PathBuf, PathBuf)>,
    missing: Vec<Missing>,
    skipped: Vec<String>,
    retired: Vec<String>,
    /// A graphic's start and end on the output, and the move.
    rooms: Vec<(f64, f64, Room)>,
}

#[derive(Debug, Clone)]
struct Missing {
    id: String,
    d: denkocut_motion::Graphic,
    mov: PathBuf,
    checks: PathBuf,
    /// Behind the speaker: the person to cut out of its frames.
    cut: Option<crate::cutout::Cut>,
    note: Option<denkocut_motion::Check>,
}

pub(crate) fn for_job(
    tools: &Tools,
    p: &Project,
    edit: &Edit,
    segs: &[TimelineSegment],
    size: (u32, u32),
    target: &str,
    fit: &str,
) -> JobGraphics {
    let mut out = JobGraphics::default();
    let (shown, _) = layout::resolve(edit, segs);
    let graphics: Vec<&Resolved> = shown
        .iter()
        .filter(|r| r.placed.graphic.is_some() && track_shows(edit, &r.placed.track))
        .collect();
    if graphics.is_empty() {
        return out;
    }
    let fps = fps(p, edit);
    let look = current_style(edit).look;
    let gsize = render_size(p, size, target);
    let mut renderer = denkocut_motion::Renderer::new();
    for r in graphics {
        let Some(g) = &r.placed.graphic else {
            continue;
        };
        let id = r.placed.id.clone();
        let Some(d) = drawn(g, &look, gsize, fps, Place::Usual) else {
            out.retired.push(id);
            continue;
        };
        let (d, cut, note, room) =
            placed_with_cut(tools, &mut renderer, p, edit, segs, &shown, r, d, size, fit);
        if let Some(room) = room {
            out.rooms.push((r.out_start, r.out_end, room));
        }
        let (mov, checks) = render_paths(p, &render_key(&d));
        if mov.is_file() {
            out.ready.push((id, mov, checks));
        } else if !out.missing.iter().any(|m| m.mov == mov) {
            out.missing.push(Missing {
                id,
                d,
                mov,
                checks,
                cut,
                note,
            });
        } else {
            // The same graphic twice: drawn once.
            out.ready.push((id, mov, checks));
        }
    }
    out
}

impl JobGraphics {
    pub(crate) fn draw_missing(
        &mut self,
        tools: &Tools,
        skip: bool,
        dry_run: bool,
        progress: &dyn Fn(&str),
    ) -> Result<()> {
        let missing = std::mem::take(&mut self.missing);
        let n = missing.len();
        for (i, m) in missing.into_iter().enumerate() {
            if skip {
                self.skipped.push(m.id);
                continue;
            }
            if !dry_run && !m.mov.is_file() {
                progress(&format!("Drawing graphic {} of {n} ({})...", i + 1, m.id));
                draw(tools, &m.d, &m.mov, &m.checks, m.cut.as_ref(), m.note)?;
            }
            self.ready.push((m.id, m.mov, m.checks));
        }
        Ok(())
    }

    pub(crate) fn layer(&self, r: &Resolved) -> Option<(crate::render::Layer, Blend)> {
        let g = r.placed.graphic.as_ref()?;
        let (_, mov, _) = self.ready.iter().find(|(id, _, _)| id == &r.placed.id)?;
        let has = |b: &str| g.blend.iter().any(|x| x == b);
        let layer = crate::render::Layer {
            duck_db: 0.0,
            path: mov.clone(),
            media_id: String::new(),
            kind: MediaKind::Video,
            src_in: r.placed.src_in,
            out_start: r.out_start,
            out_end: r.out_end,
            skip: 0.0,
            gain_db: 0.0,
            fade_in: 0.0,
            fade_out: 0.0,
            speed: 1.0,
            effects: crate::piece::placed_effects(&r.placed),
            // An RGBA render: only the output side of the conversion matters.
            to709: crate::probe::MediaInfo::default().to_rec709(),
            hdr: None,
        };
        let blend = Blend {
            grade: has("grade"),
            drift: has("drift"),
            grain: has("grain"),
            out_start: r.out_start,
        };
        Some((layer, blend))
    }

    /// A piece with a transform or keyframes of its own keeps them instead.
    pub(crate) fn make_room(&self, segs: &[TimelineSegment], layers: &mut crate::render::Layers) {
        if self.rooms.is_empty() {
            return;
        }
        layers.blurred.resize(segs.len(), false);
        for (i, s) in segs.iter().enumerate() {
            let windows: Vec<&(f64, f64, Room)> = self
                .rooms
                .iter()
                .filter(|(a, b, _)| *a < s.out_end && *b > s.out_start)
                .collect();
            let Some(fx) = layers.effects.get_mut(i) else {
                continue;
            };
            if windows.is_empty() || fx.has_look() {
                continue;
            }
            fx.keys = room_keys(s.out_start, s.out_len(), &windows);
            layers.blurred[i] = true;
        }
    }

    pub(crate) fn warnings(&self) -> Vec<String> {
        let mut out = Vec::new();
        match self.skipped.len() {
            0 => {}
            1 => {
                out.push("1 graphic isn't drawn yet, so it was left out (--skip-graphics).".into())
            }
            n => out.push(format!(
                "{n} graphics aren't drawn yet, so they were left out (--skip-graphics)."
            )),
        }
        if !self.retired.is_empty() {
            out.push(format!(
                "Left out custom HTML graphics, which DenkoCut no longer draws: {}. Place a stat, title, lower third or quote instead.",
                self.retired.join(", ")
            ));
        }
        out
    }

    pub(crate) fn check(&self) -> Option<CheckItem> {
        if self.ready.is_empty() && self.skipped.is_empty() && self.retired.is_empty() {
            return None;
        }
        let mut failed: Vec<String> = Vec::new();
        let mut covered: Vec<String> = Vec::new();
        let mut unchecked: Vec<&str> = Vec::new();
        let mut passed = 0;
        for (id, mov, checks) in &self.ready {
            match read_checks(checks) {
                Some(list) => {
                    for c in list {
                        if c.passed {
                            passed += 1;
                        } else if c.name == denkocut_motion::CLEAR_OF_APPS {
                            covered.push(format!("{id}: {}", c.detail));
                        } else {
                            failed.push(format!("{id} {}: {}", c.name, c.detail));
                        }
                    }
                }
                // A dry run leaves it undrawn: nothing to check yet.
                None if !mov.is_file() => {}
                None => unchecked.push(id),
            }
        }
        let item = |passed: bool, severity: &str, detail: String| CheckItem {
            name: "graphics".into(),
            passed,
            severity: severity.into(),
            detail,
        };
        Some(if !failed.is_empty() {
            item(false, "error", format!("Failed: {}", failed.join("; ")))
        } else if !self.skipped.is_empty() || !self.retired.is_empty() {
            let left: Vec<&str> = self
                .skipped
                .iter()
                .chain(&self.retired)
                .map(String::as_str)
                .collect();
            item(
                false,
                "warning",
                format!("Left out {} graphic(s): {}", left.len(), left.join(", ")),
            )
        } else if !unchecked.is_empty() {
            item(
                false,
                "warning",
                format!("No checks were recorded for {}", unchecked.join(", ")),
            )
        } else if !covered.is_empty() {
            item(false, "warning", covered.join(" "))
        } else {
            item(
                true,
                "error",
                format!("{} graphic(s), {passed} check(s) passed", self.ready.len()),
            )
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct GraphicCheck {
    name: String,
    passed: bool,
    #[serde(default)]
    detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct GraphicChecks {
    checks: Vec<GraphicCheck>,
}

fn read_checks(path: &Path) -> Option<Vec<GraphicCheck>> {
    let bytes = fs::read(path).ok()?;
    serde_json::from_slice::<GraphicChecks>(&bytes)
        .ok()
        .map(|c| c.checks)
}

const DRIFT_ZOOM: f64 = 1.04;
const DEFAULT_GRAIN: u32 = 6;

/// Blend filters go in the place of a placed picture's grade (between its
/// scaling and the letterbox).
pub(crate) fn attach(
    p: &Project,
    layers: &mut crate::render::Layers,
    size: (u32, u32),
    write: bool,
) -> Result<()> {
    if layers.blends.iter().all(Option::is_none) {
        return Ok(());
    }
    layers
        .picture_grades
        .resize(layers.pictures.len(), String::new());
    for k in 0..layers.pictures.len() {
        let Some(Some(b)) = layers.blends.get(k) else {
            continue;
        };
        let grade = layers.under.get(k).cloned().unwrap_or_default();
        layers.picture_grades[k] = blend_filters(p, b, &grade, size, write)?;
    }
    Ok(())
}

pub(crate) fn blend_filters(
    p: &Project,
    b: &Blend,
    grade: &crate::grade::Grade,
    (w, h): (u32, u32),
    write: bool,
) -> Result<String> {
    let mut out = String::from(",format=yuva420p");
    if b.grade && crate::lut::has_colour(grade) {
        let file = crate::lut::lut_file(p, grade, crate::lut::DEFAULT_SIZE, write)?;
        // FFmpeg runs inside renders/.
        out.push_str(&crate::lut::lut_filters(
            &format!("../cache/luts/{}", file.name),
            true,
        ));
    }
    if b.drift {
        // A few pixels of slow movement in a slightly larger frame, on two
        // unrelated periods so it doesn't look like a loop. On full chroma
        // so it moves a pixel at a time.
        let even = |x: f64| ((x / 2.0).ceil() * 2.0) as u32;
        let (sw, sh) = (even(w as f64 * DRIFT_ZOOM), even(h as f64 * DRIFT_ZOOM));
        let (mx, my) = ((sw - w) as f64 / 2.0, (sh - h) as f64 / 2.0);
        let s = b.out_start;
        out.push_str(&format!(
            ",format=yuva444p,scale={sw}:{sh},crop=w={w}:h={h}:x='{mx:.1}*(1+0.6*sin(2*PI*(t-{s:.3})/5.3))':y='{my:.1}*(1+0.6*sin(2*PI*(t-{s:.3})/7.1+1.3))',format=yuva420p"
        ));
    }
    if b.grain {
        let strength = if grade.grain > 0.0 {
            crate::lut::grain_strength(grade)
        } else {
            DEFAULT_GRAIN
        };
        // Brightness only: noise on the alpha plane would speckle the edges.
        out.push_str(&format!(",noise=c0s={strength}:c0f=t:all_seed=7919"));
    }
    Ok(out)
}

#[derive(Debug, Clone, Default)]
pub(crate) struct PlaceArgs {
    pub moment: Option<String>,
    pub at: Option<f64>,
    pub layout: Option<String>,
    pub main: Option<String>,
    pub small: Option<String>,
    pub seconds: Option<f64>,
    pub blend: Option<String>,
    pub track: Option<String>,
    pub item: Option<String>,
    pub over_face: Option<bool>,
    pub on: Option<String>,
    pub area: Option<String>,
    pub icon: Option<String>,
    pub drawing: Option<Drawing>,
}

pub fn read_drawing(text: &str) -> std::result::Result<Drawing, String> {
    let text = text.trim();
    let read;
    let json = if text.starts_with('{') {
        text
    } else {
        read = std::fs::read_to_string(text).map_err(|e| {
            format!("a drawing is its JSON ({{\"parts\": [...]}}) or a file that holds it; {text} couldn't be read: {e}")
        })?;
        read.as_str()
    };
    serde_json::from_str(json).map_err(|e| format!("this isn't a drawing: {e}"))
}

fn parse_icons(text: &str) -> Vec<String> {
    text.split([';', ','])
        .map(|x| x.trim().to_lowercase())
        .filter(|x| !x.is_empty() && x != "none")
        .collect()
}

fn check_parts(layout: &str, main: &str, small: &str, icons: &[String]) -> Result<()> {
    let parts = list_items(main).len();
    match layout {
        "list" if !(2..=6).contains(&parts) => {
            return Err(invalid(format!(
                "a list shows 2 to 6 points in --main, separated by semicolons; this has {parts}. Split a longer one into two lists, or put one point in a title"
            )))
        }
        "flow" if !(2..=4).contains(&parts) => {
            return Err(invalid(format!(
                "a flow shows 2 to 4 steps in --main, separated by semicolons (\"Your clips; Transcript; Finished video\"); this has {parts}. Use a list for more"
            )))
        }
        "compare" if parts != 2 => {
            return Err(invalid(format!(
                "a before and after has two sides in --main, separated by a semicolon (\"3 days in the editor; 10 minutes\"); this has {parts}"
            )))
        }
        "compare" if list_items(small).len() > 2 => {
            return Err(invalid(
                "--small is a before and after's two labels, separated by a semicolon (\"Then; Now\"); left out: Before and After",
            ))
        }
        "chart" => {
            let bars = chart_bars(main).map_err(invalid)?;
            if !(2..=6).contains(&bars.len()) {
                return Err(invalid(format!(
                    "a chart shows 2 to 6 bars in --main, separated by semicolons (\"2024: 31k; 2025: 85k\"); this has {}",
                    bars.len()
                )));
            }
        }
        "stage" => {
            let known: Vec<&str> = denkocut_motion::art_names().collect();
            match icons {
                [art] if known.contains(&art.as_str()) => {}
                _ => {
                    return Err(invalid(format!(
                        "a stage shows one illustration, named in --icon: {}",
                        known.join(", ")
                    )))
                }
            }
            check_marked(main, small)?;
            return Ok(());
        }
        "phrase" => check_marked(main, small)?,
        _ => {}
    }
    if icons.is_empty() {
        return Ok(());
    }
    let wanted = match layout {
        "title" => 1,
        "list" | "flow" | "compare" => parts,
        _ => {
            return Err(invalid(format!(
                "a {layout} has no icon: --icon goes with title, list, flow and compare"
            )))
        }
    };
    if icons.len() != 1 && icons.len() != wanted {
        return Err(invalid(format!(
            "--icon gives one icon for each of the {wanted} parts, separated by semicolons, or one for all; this has {}",
            icons.len()
        )));
    }
    let known: Vec<&str> = denkocut_motion::icon_names().collect();
    if let Some(bad) = icons.iter().find(|i| !known.contains(&i.as_str())) {
        return Err(invalid(format!(
            "there's no icon called \"{bad}\"; the icons are: {}",
            known.join(", ")
        )));
    }
    Ok(())
}

/// `small` marks runs of `main`'s words with the highlighter.
fn check_marked(main: &str, small: &str) -> Result<()> {
    let words: Vec<String> = main.split_whitespace().map(String::from).collect();
    for group in small.split(',').map(str::trim).filter(|g| !g.is_empty()) {
        if !denkocut_motion::marked_words(&words, group).contains(&true) {
            return Err(invalid(format!(
                "--small marks words of --main (comma-separated runs of them): \"{group}\" isn't in \"{main}\""
            )));
        }
    }
    Ok(())
}

fn parse_blend(text: &str) -> Result<Vec<String>> {
    let mut out: Vec<String> = Vec::new();
    for b in text.split(',').map(str::trim).filter(|b| !b.is_empty()) {
        if b == "none" {
            continue;
        }
        if !BLENDS.contains(&b) {
            return Err(invalid(format!(
                "--blend takes {} (comma-separated), or none",
                BLENDS.join(", ")
            )));
        }
        if !out.iter().any(|x| x == b) {
            out.push(b.to_string());
        }
    }
    let has = |name: &str| out.iter().any(|b| b == name);
    if has("behind") && has("drift") {
        return Err(invalid(
            "--blend behind can't drift: the speaker's outline would slide off them. Leave out drift",
        ));
    }
    if has("beside") && has("drift") {
        return Err(invalid(
            "--blend beside can't drift: its edge would slide over the speaker. Leave out drift",
        ));
    }
    if has("beside") && has("behind") {
        return Err(invalid(
            "--blend takes beside or behind, not both: beside the speaker or behind them",
        ));
    }
    // Stored in one order, so the same blend is always the same.
    out.sort_by_key(|b| BLENDS.iter().position(|x| x == b));
    Ok(out)
}

fn text_arg(name: &str, value: &Option<String>, max: usize) -> Result<Option<String>> {
    match value {
        Some(v) if v.chars().count() > max => {
            Err(invalid(format!("--{name} is at most {max} characters")))
        }
        Some(v) => Ok(Some(v.trim().to_string())),
        None => Ok(None),
    }
}

fn anchor(
    p: &Project,
    edit: &Edit,
    segs: &[TimelineSegment],
    moment: &Option<String>,
    at: Option<f64>,
) -> Result<Option<SourcePoint>> {
    match (moment, at) {
        (Some(_), Some(_)) => Err(invalid("give --moment or --at, not both")),
        (Some(id), None) => crate::moments::anchor(p, edit, segs, id).map(Some),
        (None, Some(t)) => {
            if !t.is_finite() || t < 0.0 {
                return Err(invalid("--at must be a time in seconds, 0 or more"));
            }
            let duration = segs.last().map(|s| s.out_end).unwrap_or(0.0);
            if !segs.is_empty() && t > duration + 0.01 {
                return Err(invalid(format!(
                    "--at {t} is past the end: the video is {duration:.2} s long"
                )));
            }
            layout::source_at(segs, t).map(Some).ok_or_else(|| {
                conflict("the main video is empty. Put a video on V1 first: everything else is timed against it.")
            })
        }
        (None, None) => Ok(None),
    }
}

fn parse_area(text: &str) -> Result<[f64; 4]> {
    let bad = || {
        invalid(format!(
            "--box '{text}' isn't a box: give x,y,w,h as fractions of the picture (0,0 is its top left, 1,1 its bottom right), e.g. 0.1,0.4,0.5,0.08"
        ))
    };
    let n: Vec<f64> = text
        .split(',')
        .map(|v| v.trim().parse::<f64>().map_err(|_| bad()))
        .collect::<Result<_>>()?;
    let [x, y, w, h] = <[f64; 4]>::try_from(n).map_err(|_| bad())?;
    let inside = [x, y, w, h].iter().all(|v| v.is_finite())
        && x >= 0.0
        && y >= 0.0
        && w > 0.0
        && h > 0.0
        && x + w <= 1.001
        && y + h <= 1.001;
    if !inside {
        return Err(bad());
    }
    Ok([round3(x), round3(y), round3(w), round3(h)])
}

fn picture<'a>(edit: &'a Edit, id: &str) -> Result<&'a Placed> {
    let item = edit.placed.iter().find(|x| x.id == id).ok_or_else(|| {
        not_found(format!(
            "nothing placed has the id {id}: --on takes a placed picture's id"
        ))
    })?;
    let on_video = edit
        .tracks
        .iter()
        .any(|t| t.id == item.track && t.kind == TrackKind::Video);
    if item.graphic.is_some() || !on_video {
        return Err(invalid(format!(
            "{id} isn't a picture: a mark goes on one of the person's own clips or stills on a video track"
        )));
    }
    Ok(item)
}

fn rest_of(edit: &Edit, segs: &[TimelineSegment], pic: &Placed, at: &SourcePoint) -> f64 {
    let (shown, _) = layout::resolve(edit, segs);
    let end = shown
        .iter()
        .find(|r| r.placed.id == pic.id)
        .map(|r| r.out_end);
    match (end, layout::out_time(segs, at)) {
        (Some(end), Ok(start)) if end > start => end - start,
        _ => pic.length,
    }
}

fn track_above(edit: &Edit, segs: &[TimelineSegment], pic: &Placed) -> String {
    let n: u32 = pic.track.trim_start_matches('v').parse().unwrap_or(1);
    let above = format!("v{}", n + 1);
    if !edit.tracks.iter().any(|t| t.id == above) {
        return "new".into();
    }
    let (shown, _) = layout::resolve(edit, segs);
    let span = shown
        .iter()
        .find(|r| r.placed.id == pic.id)
        .map(|r| (r.out_start, r.out_end));
    let busy = shown.iter().any(|r| {
        let its_mark = r
            .placed
            .graphic
            .as_ref()
            .is_some_and(|g| g.layout == "mark" && g.on.as_deref() == Some(pic.id.as_str()));
        r.placed.track == above
            && !its_mark
            && span.is_none_or(|(a, b)| r.out_start < b && r.out_end > a)
    });
    if busy {
        "new".into()
    } else {
        above
    }
}

pub(crate) fn place_op(
    p: &Project,
    edit: &Edit,
    segs: &[TimelineSegment],
    a: &PlaceArgs,
) -> Result<(Operation, String)> {
    let existing: Option<&Placed> = match &a.item {
        Some(id) => {
            let found = edit
                .placed
                .iter()
                .find(|x| &x.id == id)
                .ok_or_else(|| not_found(format!("nothing placed has the id {id}")))?;
            if found.graphic.is_none() {
                return Err(invalid(format!(
                    "{id} isn't a graphic: change clips with trim, transform and place --move"
                )));
            }
            Some(found)
        }
        None => None,
    };
    let old = existing.and_then(|x| x.graphic.as_deref());

    // A custom graphic from an older version changes to a template.
    let kept = old
        .map(|g| g.layout.clone())
        .filter(|l| LAYOUTS.contains(&l.as_str()));
    let layout = a.layout.clone().or(kept).unwrap_or_else(|| "title".into());
    if !LAYOUTS.contains(&layout.as_str()) {
        return Err(invalid(format!(
            "--layout is one of {}",
            LAYOUTS.join(", ")
        )));
    }
    let main = text_arg("main", &a.main, 200)?
        .or_else(|| old.map(|g| g.main.clone()))
        .unwrap_or_default();
    let small = text_arg("small", &a.small, 300)?
        .or_else(|| old.map(|g| g.small.clone()))
        .unwrap_or_default();
    let drawing = match (&a.drawing, layout.as_str()) {
        (Some(d), "drawing") => Some(d.clone()),
        (None, "drawing") => Some(old.and_then(|g| g.drawing.clone()).ok_or_else(|| {
            invalid("a drawing needs --drawing: its parts, as JSON or a file that holds it")
        })?),
        (Some(_), _) => {
            return Err(invalid(
                "--drawing goes with --layout drawing: the other layouts lay themselves out",
            ))
        }
        (None, _) => None,
    };
    if let Some(d) = &drawing {
        if a.main.is_some() || a.small.is_some() {
            return Err(invalid(
                "a drawing's words are text parts of --drawing: it takes no --main or --small",
            ));
        }
        let scene = Scene::Drawing(with_pictures(p, d.clone())?);
        let try_out = denkocut_motion::Graphic {
            scene,
            look: built_in(DEFAULT_STYLE),
            width: 1920,
            height: 1080,
            fps: 30,
            seconds: DEFAULT_SECONDS,
            place: Place::Usual,
            cut: None,
        };
        denkocut_motion::Renderer::new()
            .plate(&try_out)
            .map_err(drawing_error)?;
    } else if main.is_empty() && layout != "mark" {
        return Err(invalid(format!(
            "a {layout} graphic needs --main (its main text)"
        )));
    }
    let (main, small) = match drawing {
        Some(_) => (String::new(), String::new()),
        None => (main, small),
    };
    let (on, area) = if layout == "mark" {
        let on = a.on.clone().or_else(|| old.and_then(|g| g.on.clone()));
        let area = match &a.area {
            Some(text) => Some(parse_area(text)?),
            None => old.and_then(|g| g.area),
        };
        let (Some(on), Some(area)) = (on, area) else {
            return Err(invalid(
                "a mark needs --on (the picture it marks, by its id) and --box x,y,w,h (the box to mark, as fractions of the picture: 0,0 is its top left)",
            ));
        };
        (Some(on), Some(area))
    } else {
        (None, None)
    };
    let marked = on.as_deref().map(|id| picture(edit, id)).transpose()?;
    // New text with more or fewer parts drops kept icons, rather than
    // refusing a change that didn't name them.
    let icons = match &a.icon {
        Some(text) => parse_icons(text),
        None => old
            .filter(|g| g.layout == layout)
            .map(|g| g.icons.clone())
            .filter(|kept| kept.len() == 1 || kept.len() == list_items(&main).len())
            .unwrap_or_default(),
    };
    check_parts(&layout, &main, &small, &icons)?;
    let blend = match &a.blend {
        Some(b) => parse_blend(b)?,
        None => old.map(|g| g.blend.clone()).unwrap_or_default(),
    };
    if layout != "drawing" && blend.iter().any(|b| b == "beside") {
        return Err(invalid(
            "--blend beside is for a drawing: the other layouts keep off the speaker by themselves",
        ));
    }
    if let Some(m) = &a.moment {
        crate::moments::find(p, m)?;
    }
    let moment = a
        .moment
        .clone()
        .or_else(|| old.and_then(|g| g.moment.clone()));

    let at = match anchor(p, edit, segs, &a.moment, a.at)? {
        Some(at) => at,
        None => match (existing, marked) {
            (Some(x), _) => x.at.clone(),
            (None, Some(pic)) => pic.at.clone(),
            (None, None) => {
                return Err(invalid(
                    "give --moment <id> or --at <seconds>: where the graphic starts",
                ))
            }
        },
    };
    let seconds = match a.seconds {
        Some(s) if !s.is_finite() || !(MIN_SECONDS..=MAX_SECONDS).contains(&s) => {
            return Err(invalid("--seconds is 1 to 20"))
        }
        Some(s) => round3(s),
        None => match (old, marked) {
            (Some(g), _) => g.seconds,
            (None, Some(pic)) => {
                round3(rest_of(edit, segs, pic, &at).clamp(MIN_SECONDS, MAX_SECONDS))
            }
            (None, None) => DEFAULT_SECONDS,
        },
    };
    let requested = a
        .track
        .clone()
        .or_else(|| existing.map(|x| x.track.clone()))
        .or_else(|| marked.map(|pic| track_above(edit, segs, pic)))
        .unwrap_or_else(|| "v2".into());
    if requested == "v1" {
        return Err(invalid(
            "graphics go on a track above the main video: V2, another video track or new",
        ));
    }
    let (track, new_track) = crate::timeline_ops::target_track(edit, &requested, MediaKind::Image)?;

    let over_face = a
        .over_face
        .or_else(|| old.map(|g| g.over_face))
        .unwrap_or(false);
    let graphic = Graphic {
        layout,
        main,
        small,
        seconds,
        blend,
        moment,
        over_face,
        on,
        area,
        icons,
        drawing,
    };
    let what = match &a.item {
        Some(id) => format!("Changed graphic {id}: {}", graphic.describe()),
        None => format!(
            "Placed a {} on {}",
            graphic.describe(),
            track.to_uppercase()
        ),
    };
    Ok((
        Operation::PlaceGraphic {
            item: a.item.clone(),
            track,
            new_track,
            at,
            graphic: Box::new(graphic),
        },
        what,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn g(layout: &str, main: &str) -> Graphic {
        Graphic {
            layout: layout.into(),
            main: main.into(),
            small: String::new(),
            seconds: 4.0,
            blend: Vec::new(),
            moment: None,
            over_face: false,
            on: None,
            area: None,
            icons: Vec::new(),
            drawing: None,
        }
    }

    #[test]
    fn text_under_an_apps_buttons_is_a_warning_and_other_faults_are_errors() {
        let dir = std::env::temp_dir().join(format!("denkocut-apps-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let report = |failing: &[&str]| {
            let checks: Vec<Value> = ["Contrast", denkocut_motion::CLEAR_OF_APPS]
                .iter()
                .map(|name| json!({ "name": name, "passed": !failing.contains(name), "detail": "why" }))
                .collect();
            let file = dir.join("g.checks.json");
            fs::write(&file, json!({ "checks": checks }).to_string()).unwrap();
            let job = JobGraphics {
                ready: vec![("p1".into(), PathBuf::new(), file)],
                ..JobGraphics::default()
            };
            let check = job.check().unwrap();
            (check.passed, check.severity, check.detail)
        };
        assert!(report(&[]).0);
        let covered = report(&[denkocut_motion::CLEAR_OF_APPS]);
        assert_eq!(covered, (false, "warning".into(), "p1: why".into()));
        assert_eq!(
            report(&["Contrast", denkocut_motion::CLEAR_OF_APPS]).1,
            "error"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_stage_needs_one_illustration_and_marks_its_own_words() {
        let ok = |small: &str, icons: &[&str]| {
            let icons: Vec<String> = icons.iter().map(|x| x.to_string()).collect();
            check_parts("stage", "Reviews sell for you", small, &icons)
        };
        assert!(ok("sell for you", &["reviews"]).is_ok());
        assert!(ok("", &[]).is_err(), "no illustration");
        assert!(ok("", &["reviews", "chat"]).is_err(), "two");
        assert!(ok("", &["laptop"]).is_err(), "an icon, not an illustration");
        assert!(ok("buy now", &["reviews"]).is_err(), "not its words");
    }

    #[test]
    fn illustrations_check_their_parts_and_icons() {
        let ok = |layout: &str, main: &str, small: &str, icons: &[&str]| {
            let icons: Vec<String> = icons.iter().map(|x| x.to_string()).collect();
            check_parts(layout, main, small, &icons)
        };
        assert!(ok(
            "flow",
            "Clips; Transcript; Video",
            "",
            &["folder", "text", "film"]
        )
        .is_ok());
        assert!(
            ok("flow", "Clips; Video", "", &["folder"]).is_ok(),
            "one icon for all"
        );
        assert!(ok("flow", "Only one", "", &[]).is_err());
        assert!(ok("flow", "a; b; c; d; e", "", &[]).is_err());
        assert!(
            ok("flow", "a; b; c", "", &["folder", "film"]).is_err(),
            "two icons, three steps"
        );
        assert!(ok(
            "compare",
            "3 days; 10 minutes",
            "Then; Now",
            &["hourglass", "lightning"]
        )
        .is_ok());
        assert!(ok("compare", "3 days", "", &[]).is_err());
        assert!(ok("compare", "3 days; 10 minutes", "a; b; c", &[]).is_err());
        assert!(ok("chart", "2024: 31k; 2025: $1.2M", "Viewers", &[]).is_ok());
        assert!(ok("chart", "2024: 31k; 2025: lots", "", &[]).is_err());
        assert!(
            ok("chart", "2024 31k; 2025: 85k", "", &[]).is_err(),
            "no colon"
        );
        assert!(ok("chart", "2025: 85k", "", &[]).is_err(), "one bar");
        assert!(
            ok("chart", "a: 1; b: 2", "", &["growth"]).is_err(),
            "no icons on a chart"
        );
        assert!(ok("title", "Private", "", &["lock"]).is_ok());
        assert!(ok("title", "Private", "", &["person"]).is_err());
        assert!(ok("stat", "40%", "", &["growth"]).is_err());
        let bars = chart_bars("Last year: 12k; This year, so far: 85k").unwrap();
        assert_eq!(
            (bars[1].label.as_str(), bars[1].value.as_str()),
            ("This year, so far", "85k")
        );
        assert_eq!(parse_icons("Folder; text,none"), vec!["folder", "text"]);
    }

    #[test]
    fn every_icon_is_named_in_the_agent_guide() {
        let guide = crate::guide::text();
        for name in denkocut_motion::icon_names() {
            assert!(
                guide.contains(&format!(" {name},")) || guide.contains(&format!(" {name}.")),
                "{name} isn't in the agent guide's list of icons"
            );
        }
    }

    #[test]
    fn every_style_has_its_name_and_look() {
        for (id, name, display, accent) in [
            (
                "editorial",
                "Quiet editorial",
                "Instrument Serif",
                "#e3b55b",
            ),
            ("punchy", "Bold and fast", "Geist", "#ffd60a"),
            ("clean", "Clean and clear", "Geist", "#2563eb"),
        ] {
            let s = style(id, None).unwrap();
            assert_eq!(s.name, name);
            assert_eq!(s.look.display.family, display, "{id}");
            assert_eq!(s.look.accent.to_string(), accent, "{id}");
            assert!(s.warning.is_none());
        }
        assert_eq!(
            style("brand", None).unwrap_err().code(),
            crate::error::Code::Conflict
        );
        assert!(style("loud", None).is_err());
    }

    #[test]
    fn the_brand_style_takes_the_kits_font_and_colours() {
        let kit = BrandKit {
            logo: Some("C:/brand/logo.svg".into()),
            font: Some("Inter".into()),
            colors: vec!["#ff5500".into(), "#101010".into()],
            caption_style: None,
        };
        let s = style("brand", Some(&kit)).unwrap();
        assert_eq!(s.name, "Your brand");
        assert_eq!(
            (s.look.display.family.as_str(), s.look.text.family.as_str()),
            ("Inter", "Inter")
        );
        assert_eq!(s.look.accent.to_string(), "#ff5500");
        assert_eq!(s.look.ink.to_string(), "#101010");
        assert_eq!(s.look.surface, built_in("clean").surface, "no third colour");
        let file = BrandKit {
            font: Some("C:/fonts/Brand.ttf".into()),
            ..kit.clone()
        };
        let look = style("brand", Some(&file)).unwrap().look;
        assert_eq!(
            look.display.file.as_deref(),
            Some(Path::new("C:/fonts/Brand.ttf"))
        );
        assert_eq!(look.text.file, look.display.file);
        let woff = BrandKit {
            font: Some("C:/fonts/Brand.woff2".into()),
            ..kit
        };
        let s = style("brand", Some(&woff)).unwrap();
        assert_eq!(
            (s.look.display.family.as_str(), s.look.display.file.as_ref()),
            ("Geist", None)
        );
        assert!(s.warning.unwrap().contains(".woff2"));
    }

    #[test]
    fn a_render_key_changes_with_what_changes_the_frames_and_not_the_blend() {
        let t = built_in("editorial");
        let key = |g: &Graphic, look: &Look, size: (u32, u32), fps: u32| {
            render_key(&drawn(g, look, size, fps, Place::Usual).unwrap())
        };
        let base = key(&g("stat", "40%"), &t, (1920, 1080), 30);
        assert_eq!(base.len(), 32);
        assert_eq!(base, key(&g("stat", "40%"), &t, (1920, 1080), 30));
        let mut blended = g("stat", "40%");
        blended.blend = vec!["drift".into()];
        assert_eq!(base, key(&blended, &t, (1920, 1080), 30));
        let mut longer = g("stat", "40%");
        longer.seconds = 6.0;
        for other in [
            key(&g("stat", "41%"), &t, (1920, 1080), 30),
            key(&g("title", "40%"), &t, (1920, 1080), 30),
            key(&g("stat", "40%"), &built_in("punchy"), (1920, 1080), 30),
            key(&g("stat", "40%"), &t, (1080, 1920), 30),
            key(&g("stat", "40%"), &t, (1920, 1080), 25),
            key(&longer, &t, (1920, 1080), 30),
        ] {
            assert_ne!(base, other);
        }
        assert!(drawn(&g("custom", ""), &t, (1920, 1080), 30, Place::Usual).is_none());
    }

    #[test]
    fn a_phrase_behind_the_speaker_is_set_around_the_largest_face() {
        let face = |x: f64, y: f64, w: f64, h: f64| crate::faces::Face {
            x,
            y,
            w,
            h,
            score: 0.9,
        };
        let faces = [face(0.1, 0.1, 0.05, 0.08), face(0.509, 0.208, 0.135, 0.32)];
        assert_eq!(
            phrase_behind(&faces),
            Place::Behind {
                x: 509,
                y: 208,
                w: 135,
                h: 320
            }
        );
        assert!(matches!(phrase_behind(&[]), Place::Behind { .. }));
    }

    #[test]
    fn a_drawing_beside_the_speaker_takes_the_side_they_are_not_on() {
        let face = |x: f64, y: f64| crate::faces::Face {
            x,
            y,
            w: 0.1,
            h: 0.2,
            score: 0.9,
        };
        let on_the_right = Place::Beside {
            x: 420,
            y: 0,
            w: 580,
            h: 1000,
        };
        let (place, room) = beside(&[face(0.45, 0.3)], false);
        assert_eq!(place, on_the_right);
        assert_eq!((room.scale, room.dx, room.dy), (1.0, -0.29, 0.0));
        assert_eq!(beside(&[], false), (place, room));
        assert_eq!(beside(&[face(0.05, 0.3)], false).1.dx, 0.0);
        let (place, room) = beside(&[face(0.75, 0.3)], false);
        assert_eq!(
            place,
            Place::Beside {
                x: 0,
                y: 0,
                w: 580,
                h: 1000
            }
        );
        assert_eq!(room.dx, 0.0, "they're inside the free part already");
        assert_eq!(beside(&[face(0.55, 0.3)], false).1.dx, 0.19);
        let (place, room) = beside(&[face(0.45, 0.3)], true);
        assert_eq!(
            place,
            Place::Beside {
                x: 0,
                y: 0,
                w: 1000,
                h: 470
            }
        );
        assert_eq!((room.dx, room.dy), (0.0, 0.23));
        assert_eq!(beside(&[face(0.45, 0.7)], true).1.dy, 0.0);
    }

    #[test]
    fn blends_are_checked_and_behind_the_speaker_never_drifts() {
        assert_eq!(
            parse_blend("grain, grade,drift,grade").unwrap(),
            vec!["grade", "drift", "grain"]
        );
        assert!(parse_blend("none").unwrap().is_empty());
        assert_eq!(
            parse_blend("behind,grade").unwrap(),
            vec!["grade", "behind"]
        );
        let e = parse_blend("behind,drift").unwrap_err();
        assert_eq!(e.code(), crate::error::Code::InvalidInput);
        assert!(parse_blend("glow").is_err());
        assert_eq!(
            parse_blend("beside,grade").unwrap(),
            vec!["grade", "beside"]
        );
        for both in ["beside,drift", "beside,behind"] {
            let e = parse_blend(both).unwrap_err();
            assert_eq!(e.code(), crate::error::Code::InvalidInput, "{both}");
        }
    }

    #[test]
    fn placing_and_changing_a_graphic_keeps_its_id_and_restyling_sets_the_style() {
        let mut edit = Edit::default();
        let at = SourcePoint {
            media_id: "m1".into(),
            time: 2.0,
        };
        let place = |item: Option<&str>, graphic: Graphic| Operation::PlaceGraphic {
            item: item.map(String::from),
            track: "v2".into(),
            new_track: false,
            at: at.clone(),
            graphic: Box::new(graphic),
        };
        apply(&mut edit, "p3", &place(None, g("stat", "40%")));
        assert_eq!(edit.placed.len(), 1);
        assert_eq!(edit.placed[0].id, "p3");
        assert_eq!(edit.placed[0].length, 4.0);
        assert!(edit.placed[0].media_id.is_empty());
        edit.placed[0].length = 3.0; // trimmed
        apply(&mut edit, "p4", &place(Some("p3"), g("stat", "45%")));
        assert_eq!(edit.placed.len(), 1);
        assert_eq!(edit.placed[0].graphic.as_ref().unwrap().main, "45%");
        assert_eq!(edit.placed[0].length, 3.0, "same length keeps the trim");
        let mut longer = g("stat", "45%");
        longer.seconds = 6.0;
        apply(&mut edit, "p5", &place(Some("p3"), longer));
        assert_eq!(edit.placed[0].length, 6.0);
        assert_eq!(style_id(&edit), "editorial");
        apply(
            &mut edit,
            "p6",
            &Operation::SetGraphicsStyle {
                style: "punchy".into(),
                look: None,
                ground: None,
            },
        );
        assert_eq!(style_id(&edit), "punchy");
        assert_eq!(
            summarize(&place(None, g("stat", "40%"))),
            "Place a stat \"40%\" on V2"
        );
        assert_eq!(
            summarize(&Operation::SetGraphicsStyle {
                style: "clean".into(),
                look: None,
                ground: None,
            }),
            "Graphics style: Clean and clear"
        );
        let restyle = Operation::SetGraphicsStyle {
            style: "clean".into(),
            look: None,
            ground: None,
        };
        assert_eq!(restyle.tracks_touched(&edit), vec!["v2".to_string()]);
    }

    #[test]
    fn blend_filters_follow_the_blend() {
        let p = Project {
            root: PathBuf::from("r"),
            dir: PathBuf::from("r/.denkocut"),
            file: crate::project::ProjectFile {
                format_version: 2,
                name: "t".into(),
                engine_version: String::new(),
                created: String::new(),
                media: Vec::new(),
                targets: crate::model::default_targets(),
                current_version: None,
                default_crossfade_frames: None,
                agents_see_stills: false,
            },
        };
        let b = |grade: bool, drift: bool, grain: bool| Blend {
            grade,
            drift,
            grain,
            out_start: 2.0,
        };
        let plain = crate::grade::Grade::default();
        let none = blend_filters(&p, &b(false, false, false), &plain, (1920, 1080), false).unwrap();
        assert_eq!(none, ",format=yuva420p");
        // Nothing to match on an ungraded shot.
        let graded =
            blend_filters(&p, &b(true, false, false), &plain, (1920, 1080), false).unwrap();
        assert_eq!(graded, none);
        let warm = crate::grade::Grade {
            temperature: 30.0,
            grain: 40.0,
            ..Default::default()
        };
        let graded = blend_filters(&p, &b(true, false, false), &warm, (1920, 1080), false).unwrap();
        assert!(graded.contains("lut3d=file=../cache/luts/"), "{graded}");
        assert!(
            graded.ends_with("format=yuva420p"),
            "alpha is kept: {graded}"
        );
        let drift = blend_filters(&p, &b(false, true, false), &plain, (1920, 1080), false).unwrap();
        assert!(
            drift.contains("scale=1998:1124,crop=w=1920:h=1080"),
            "{drift}"
        );
        assert!(drift.contains("sin(2*PI*(t-2.000)/5.3)"), "{drift}");
        let grain = blend_filters(&p, &b(false, false, true), &plain, (1920, 1080), false).unwrap();
        assert!(grain.contains("noise=c0s=6:"), "a light default: {grain}");
        let matched =
            blend_filters(&p, &b(false, false, true), &warm, (1920, 1080), false).unwrap();
        assert!(
            matched.contains("noise=c0s=12:"),
            "the shot's grain: {matched}"
        );
    }

    #[test]
    fn graphics_render_at_their_targets_full_size() {
        let p = Project {
            root: PathBuf::from("r"),
            dir: PathBuf::from("r/.denkocut"),
            file: crate::project::ProjectFile {
                format_version: 2,
                name: "t".into(),
                engine_version: String::new(),
                created: String::new(),
                media: Vec::new(),
                targets: crate::model::default_targets(),
                current_version: None,
                default_crossfade_frames: None,
                agents_see_stills: false,
            },
        };
        assert_eq!(render_size(&p, (960, 540), "16x9"), (1920, 1080));
        assert_eq!(render_size(&p, (1080, 1920), "vertical"), (1080, 1920));
        assert_eq!(render_size(&p, (3840, 2160), "youtube-4k"), (1920, 1080));
        // No target is 4:5: the Instagram feed preset's size, also when the
        // preset is set smaller.
        assert_eq!(
            render_size(&p, (1080, 1350), "instagram-feed"),
            (1080, 1350)
        );
        assert_eq!(render_size(&p, (864, 1080), "instagram-feed"), (1080, 1350));
        let names: Vec<String> = render_shapes(&p).into_iter().map(|(n, _)| n).collect();
        assert_eq!(names, ["16x9", "9x16", "1x1", "4x5"]);
        let square = frame_target(&p, "1:1").unwrap();
        assert_eq!(
            (
                square.name.as_str(),
                square.width,
                square.height,
                square.fit.as_str()
            ),
            ("1x1", 1080, 1080, "fill")
        );
        assert_eq!(frame_target(&p, "16x9").unwrap().fit, "fit");
        assert!(frame_target(&p, "2x1").is_err());
        assert_eq!(render_size(&p, (1000, 700), "wide"), (1000, 700));
        assert_eq!(render_size(&p, (1000, 700), "custom"), (1000, 700));
        assert_eq!(render_size(&p, (1000, 1000), "custom"), (1080, 1080));
    }

    fn face(x: f64, y: f64, w: f64, h: f64) -> crate::faces::Face {
        crate::faces::Face {
            x,
            y,
            w,
            h,
            score: 1.0,
        }
    }

    #[test]
    fn a_graphic_over_the_face_moves_below_it_instead_of_hiding_the_speaker() {
        // 9:16: the face fills the width, so neither side is clear.
        let faces = [face(0.15, 0.2, 0.7, 0.3)];
        let place = spot_for(
            "stat",
            (0.08, 0.4, 0.78, 0.6),
            &faces,
            &[(0.8, 0.9)],
            true,
            false,
        );
        assert_eq!(place, Place::Moved { dx: 0, dy: 120 });
    }

    #[test]
    fn a_clear_place_stays_and_a_clear_other_side_is_taken() {
        let faces = [face(0.6, 0.2, 0.3, 0.4)];
        assert_eq!(
            spot_for("stat", (0.065, 0.4, 0.4, 0.6), &faces, &[], false, false),
            Place::Usual
        );
        let faces = [face(0.05, 0.2, 0.35, 0.4)];
        assert_eq!(
            spot_for("stat", (0.065, 0.4, 0.4, 0.6), &faces, &[], false, false),
            Place::Right
        );
    }

    #[test]
    fn a_graphic_keeps_off_the_captions_too() {
        // The other side is clear of the face but on the captions: below the face is clear of both.
        let faces = [face(0.05, 0.2, 0.35, 0.4)];
        let place = spot_for(
            "stat",
            (0.065, 0.4, 0.4, 0.6),
            &faces,
            &[(0.45, 0.55)],
            false,
            false,
        );
        assert_eq!(place, Place::Moved { dx: 0, dy: 220 });
    }

    #[test]
    fn with_no_clear_place_it_covers_the_least_and_never_fills_the_frame() {
        let faces = [face(0.0, 0.0, 1.0, 1.0)];
        let place = spot_for("title", (0.1, 0.3, 0.9, 0.7), &faces, &[], true, false);
        assert!(
            matches!(place, Place::Usual | Place::Moved { .. }),
            "{place:?}"
        );
    }

    #[test]
    fn a_clear_place_needs_no_room() {
        let faces = [face(0.6, 0.2, 0.3, 0.4)];
        assert_eq!(
            room_for("stat", (0.065, 0.4, 0.4, 0.6), &faces, &[], false),
            None
        );
    }

    #[test]
    fn a_close_up_makes_room_as_a_card_and_never_uncovers_a_strip() {
        // 9:16, the face filling the middle: nothing is clear around it.
        let faces = [face(0.3, 0.39, 0.44, 0.33)];
        let stat = (0.08, 0.4, 0.78, 0.68);
        assert!(!best_spot("stat", stat, &faces, &[], true, false).unwrap().1);
        let room = room_for("stat", stat, &faces, &[], true).unwrap();
        let grown = (room.scale - 1.0) / 2.0 + 1e-9;
        let covered = room.dx.abs() <= grown && room.dy.abs() <= grown;
        assert!(covered || room.scale <= 0.85, "{room:?}");
        let moved: Vec<_> = faces.iter().map(|f| room.moves(f)).collect();
        assert!(best_spot("stat", stat, &moved, &[], true, false).unwrap().1);
    }

    #[test]
    fn the_shot_eases_into_its_room_and_back() {
        let room = Room {
            scale: 0.85,
            dx: 0.0,
            dy: -0.15,
        };
        // The graphic plays from 1 s to 5 s of a 6 s piece.
        let keys = room_keys(10.0, 6.0, &[&(11.0, 15.0, room)]);
        let at = |t: f64| {
            keys.iter()
                .find(|(k, _)| (k - t).abs() < 1e-6)
                .map(|(_, v)| (v.scale.unwrap(), v.y.unwrap()))
        };
        assert_eq!(at(0.0), Some((100.0, 0.0)));
        assert_eq!(at(1.0), Some((100.0, 0.0)));
        assert_eq!(at(1.4), Some((85.0, -15.0)));
        assert_eq!(at(4.6), Some((85.0, -15.0)));
        assert_eq!(at(5.0), Some((100.0, 0.0)));
        assert_eq!(at(6.0), Some((100.0, 0.0)));
        // Halfway into the move, eased: halfway.
        assert_eq!(at(1.2), Some((92.5, -7.5)));
    }

    #[test]
    fn behind_the_speaker_it_keeps_off_their_body_not_just_their_face() {
        // 16:9, the speaker on the left. The face's own box is clear of a
        // phrase across the lower middle, but their body isn't: behind them
        // it moves to the right, beside them.
        let face_only = [face(0.1, 0.2, 0.16, 0.3)];
        let phrase = (0.2, 0.6, 0.8, 0.75);
        assert_eq!(
            spot_for("phrase", phrase, &face_only, &[], false, false),
            Place::Usual
        );
        let person = [face(0.004, 0.095, 0.352, 0.905)];
        assert_eq!(
            spot_for("phrase", phrase, &person, &[], false, true),
            Place::Moved { dx: 150, dy: 0 }
        );
    }
}

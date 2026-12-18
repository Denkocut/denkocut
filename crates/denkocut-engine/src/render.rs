//! Sound on other tracks is mixed under the main audio before loudness is
//! measured, so the measurement matches what ships. Segment boundaries are
//! snapped to the frame grid so picture and sound always stay in sync.

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::time::Instant;

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::captions;
use crate::edit::timeline;
use crate::error::{conflict, not_found, Result};
use crate::layout;
use crate::model::{Edit, MediaKind, Side, TimelineSegment, TrackKind};
use crate::project::Project;
use crate::tools::{version_line, Tools};
use crate::util::{command, round3, run_ffmpeg_progress, write_json, FFMPEG_PROGRESS};
use crate::ENGINE_VERSION;

/// Loudness target for social video (integrated LUFS).
pub const TARGET_LUFS: f64 = -14.0;
/// Loudness target for sound on its own (podcasts, audio-only exports).
pub const AUDIO_ONLY_LUFS: f64 = -16.0;

pub fn target_lufs(audio_only: bool) -> f64 {
    if audio_only {
        AUDIO_ONLY_LUFS
    } else {
        TARGET_LUFS
    }
}
/// The leveller's ceiling for true peak (dBTP) and its loudness range (LU).
const TARGET_TP: f64 = -1.5;
const TARGET_LRA: f64 = 11.0;

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum, serde::Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
#[schemars(inline)]
/// "burn" into the picture, a separate "srt" file beside the video, "both",
/// or "none".
pub enum CaptionsMode {
    Burn,
    Srt,
    Both,
    None,
}

#[derive(Debug, Clone)]
pub struct RenderOptions {
    /// Target name: "16x9" or "9x16".
    pub target: String,
    /// Full resolution and quality (export) instead of a fast preview.
    pub final_quality: bool,
    /// For exports: slower encoding and larger files that hold up to re-editing.
    pub high_quality: bool,
    pub captions: CaptionsMode,
    /// Exact output file. Overrides `output_dir`.
    pub output: Option<PathBuf>,
    /// Folder for exports (defaults to the project's exports folder).
    pub output_dir: Option<PathBuf>,
    pub dry_run: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct RenderReport {
    pub output: String,
    pub srt: Option<String>,
    pub target: String,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub quality: String,
    pub captions_burned: bool,
    pub planned_duration: f64,
    pub segments: usize,
    /// Things placed on other tracks that were rendered.
    pub layers: usize,
    /// Where stills are on screen, which the frozen-frame check allows.
    pub still_windows: Vec<(f64, f64)>,
    /// Where the picture is black on purpose (blanked, or a dip to black),
    /// which the black-frame check allows.
    pub black_windows: Vec<(f64, f64)>,
    pub seconds_taken: f64,
    pub dry_run: bool,
    pub ffmpeg_args: Vec<String>,
    /// Checks of what was asked of FFmpeg (cut points, caption timing),
    /// which `export` reports with the checks of the file.
    #[serde(skip)]
    pub plan_checks: Vec<crate::check::CheckItem>,
    /// Things worth knowing about the render, such as graphics left out.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
    /// How the sound was brought to the target loudness (none on a dry run,
    /// or when there's no sound to measure).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub loudness: Option<LoudnessReport>,
    /// None for an export, and for a preview that had to be rendered whole.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stretches: Option<crate::stretches::Count>,
    /// The filter graph FFmpeg is given (single-pass loudness on a dry run).
    #[serde(skip)]
    pub graph: String,
}

/// The output frame rate: the first clip's rate rounded to a standard
/// value, or 30.
pub fn choose_fps(project: &Project, edit: &Edit) -> u32 {
    let first = edit
        .clips
        .iter()
        .filter(|c| c.enabled)
        .find_map(|c| project.media(&c.media_id).ok().and_then(|m| m.info.fps));
    match first {
        Some(f) if f > 0.0 => [24u32, 25, 30, 50, 60]
            .into_iter()
            .min_by(|a, b| ((*a as f64) - f).abs().total_cmp(&((*b as f64) - f).abs()))
            .unwrap_or(30),
        _ => 30,
    }
}

/// The start of the frame after a file's last whole frame: as far as a
/// piece of it can run on the frame grid. A clip 5.02 s long at 30 fps has
/// 150 whole frames, so this is 5.0.
pub fn last_frame_end(duration: f64, fps: u32) -> f64 {
    let f = fps as f64;
    (duration * f + 1e-6).floor() / f
}

/// Segments that collapse to nothing are dropped. A piece never ends past
/// its file's last whole frame.
pub fn snap(
    tl: &[TimelineSegment],
    fps: u32,
    length: impl Fn(&str) -> Option<f64>,
) -> Vec<TimelineSegment> {
    let f = fps as f64;
    let mut out = Vec::new();
    let mut t = 0.0;
    let mut prev_end = 0.0;
    for s in tl {
        // A gap before the piece (black and silence) stays, in whole frames.
        let gap = s.out_start - prev_end;
        prev_end = s.out_end;
        if gap > 1e-6 {
            t += (gap * f).round() / f;
        }
        let limit = length(&s.media_id).map_or(f64::INFINITY, |d| last_frame_end(d, fps));
        if s.freeze {
            if let Some((held, len)) = crate::piece::snap_freeze(tl, s, fps, limit, t) {
                out.push(held);
                t += len;
            }
            continue;
        }
        let a = (s.src_start * f).round() / f;
        let speed = if s.speed > 0.0 { s.speed } else { 1.0 };
        // At normal speed both ends sit on source frames; at another speed
        // the piece is a whole number of output frames.
        let (b, len) = if (speed - 1.0).abs() < 1e-9 {
            let b = ((s.src_end * f).round() / f).min(limit);
            (b, b - a)
        } else {
            let len = ((s.src_end.min(limit) - a) / speed * f).floor() / f;
            (a + len * speed, len)
        };
        if len < 1.0 / f {
            continue;
        }
        out.push(TimelineSegment {
            media_id: s.media_id.clone(),
            src_start: round3(a),
            src_end: round3(b),
            out_start: round3(t),
            out_end: round3(t + len),
            speed,
            freeze: false,
        });
        t += len;
    }
    out
}

/// Captions, checks, the timeline view and every edit command work from
/// these, so they agree with the render.
pub fn segments(project: &Project, edit: &Edit) -> Vec<TimelineSegment> {
    snap(&timeline(edit), choose_fps(project, edit), |id| {
        project.media(id).ok().map(|m| m.info.duration)
    })
}

pub fn snapped_duration(project: &Project, edit: &Edit) -> f64 {
    round3(crate::edit::output_length(&segments(project, edit)))
}

pub(crate) struct Input {
    pub options: Vec<String>,
    pub path: PathBuf,
}

pub(crate) struct Plan {
    pub graph: String,
    pub inputs: Vec<Input>,
}

impl Plan {
    /// The same recipe makes the same picture or sound.
    pub(crate) fn recipe(&self) -> String {
        let mut out = self.graph.clone();
        for input in &self.inputs {
            out.push_str(&format!(
                "{:?} {} {:?}\n",
                input.options,
                input.path.display(),
                stamp(&input.path)
            ));
        }
        out
    }
}

pub(crate) fn stamp(path: &std::path::Path) -> Option<(u64, std::time::SystemTime)> {
    let m = fs::metadata(path).ok()?;
    Some((m.len(), m.modified().ok()?))
}

pub(crate) fn fingerprint(recipe: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(recipe.as_bytes())
        .iter()
        .take(8)
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[derive(Debug, Clone)]
pub struct Layer {
    pub path: PathBuf,
    /// The clip it plays (empty for a graphic's render).
    pub media_id: String,
    pub kind: MediaKind,
    pub src_in: f64,
    pub out_start: f64,
    pub out_end: f64,
    /// Seconds already over where a preview's stretch starts, so not read.
    pub skip: f64,
    pub gain_db: f64,
    /// A sound's fades, in seconds of the timeline.
    pub fade_in: f64,
    pub fade_out: f64,
    /// How far a sound dips under speech, in dB (duck.rs; 0 doesn't).
    pub duck_db: f64,
    pub speed: f64,
    pub effects: crate::piece::Effects,
    /// The `scale` filter that reads its picture as stored and gives
    /// Rec. 709 video range (`MediaInfo::to_rec709`); empty for sound.
    pub to709: String,
    /// Its HDR colour space when its file says it's HDR (`MediaInfo::hdr`).
    pub hdr: Option<&'static str>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Join {
    /// A cut: a short fade on the sound so it doesn't click.
    Cut,
    /// The same footage carries on (a split or a speed change): no fade.
    Continuous,
    /// A cross-dissolve of this many seconds, centred on the cut, using
    /// footage just past each side of it.
    Dissolve(f64),
    /// A dip to black of this many seconds, centred on the cut.
    Dip(f64),
    /// A dip to white of this many seconds, centred on the cut.
    DipWhite(f64),
    /// A wipe or a push from the left, overlapping like a dissolve.
    Wipe(f64),
    Push(f64),
}

#[derive(Debug, Clone, Default)]
pub struct Layers {
    /// Pictures, from the lowest track up.
    pub pictures: Vec<Layer>,
    pub sounds: Vec<Layer>,
    pub main_hidden: bool,
    pub main_muted: bool,
    /// For each piece of the main video, how it joins the one before.
    pub joins: Vec<Join>,
    /// For each piece, stretches (seconds from its start) with the picture
    /// blanked or the sound silenced.
    pub picture_off: Vec<Vec<(f64, f64)>>,
    /// For the sound: seconds from the start of each piece's sound, which
    /// a J or L cut or a crossfade moves (see `sound`).
    pub sound_off: Vec<Vec<(f64, f64)>>,
    pub sound: crate::join::Sound,
    pub effects: Vec<crate::piece::Effects>,
    /// For each piece, the filters of its grade (lut.rs), each starting
    /// with a comma; empty or missing when it has none.
    pub grades: Vec<String>,
    /// The same for each picture in `pictures`.
    pub picture_grades: Vec<String>,
    /// Clips of the main video whose pieces are padded to the frame after
    /// their grade (so letterbox bars stay black), not before.
    pub unpadded: Vec<String>,
    /// For each picture in `pictures`, how it blends with the shot when
    /// it's a graphic (graphics.rs); empty without graphics.
    pub blends: Vec<Option<crate::graphics::Blend>>,
    /// With `blends`: the grade of the shot each starts over.
    pub under: Vec<crate::grade::Grade>,
    /// Where the main video's words play, for sounds that dip under them
    /// (duck.rs); empty when none does.
    pub speech: Vec<(f64, f64)>,
    /// For each piece, its main face (faces.rs), as fractions of its
    /// picture: a `fill` render frames the piece on its centre, and its
    /// grade's face and background exposure go inside and around it.
    pub faces: Vec<Option<crate::faces::Face>>,
    /// Clips with a face in any piece: a `fill` render crops piece by piece.
    pub reframed: Vec<String>,
    /// Seconds into its file each picture starts, for clips read from the middle.
    pub starts: HashMap<String, f64>,
    /// Clips whose sound comes from their cleaned-up file (voice.rs).
    pub voices: HashMap<String, PathBuf>,
    /// Clips' room tone (room_tone.rs), for those with a hole to fill.
    pub rooms: HashMap<String, PathBuf>,
    /// For each piece, whether it moves to make room for a graphic: what
    /// it uncovers shows the same shot, blurred, not black.
    pub blurred: Vec<bool>,
}

/// atempo filters for a speed (each step stays within 0.5–2).
pub(crate) fn atempo(speed: f64) -> String {
    let mut parts = Vec::new();
    let mut s = speed;
    while s > 2.0 {
        parts.push("atempo=2".to_string());
        s /= 2.0;
    }
    while s < 0.5 {
        parts.push("atempo=0.5".to_string());
        s /= 0.5;
    }
    parts.push(format!("atempo={s:.6}"));
    parts.join(",")
}

fn is_normal(speed: f64) -> bool {
    (speed - 1.0).abs() < 1e-9
}

pub fn joins(
    edit: &Edit,
    segs: &[TimelineSegment],
    fps: u32,
    length: impl Fn(&str) -> Option<f64>,
) -> Vec<Join> {
    crate::join::picture_joins(edit, segs, fps, length)
        .into_iter()
        .map(|j| j.join)
        .collect()
}

fn main_details(
    project: &Project,
    edit: &Edit,
    segs: &[TimelineSegment],
    fps: u32,
    layers: &mut Layers,
) {
    let length = |id: &str| project.media(id).ok().map(|m| m.info.duration);
    layers.joins = joins(edit, segs, fps, length);
    layers.sound = crate::join::sound(
        edit,
        segs,
        &layers.joins,
        fps,
        crate::join::crossfade_seconds(project, edit, fps),
        length,
        |id| project.media(id).is_ok_and(|m| m.info.has_audio),
    );
    for (i, s) in segs.iter().enumerate() {
        // Seconds from where it starts: the picture at the piece's start,
        // the sound where its J or L cut or crossfade starts it.
        let local = |side: Side, (pre, post): (f64, f64)| -> Vec<(f64, f64)> {
            let (from, to) = (s.src_start - pre * s.speed, s.src_end + post * s.speed);
            crate::edit::sides_off(edit, side, &s.media_id)
                .iter()
                .filter_map(|(a, b)| {
                    let x = a.max(from);
                    let y = b.min(to);
                    (y > x).then(|| ((x - from) / s.speed, (y - from) / s.speed))
                })
                .collect()
        };
        layers.picture_off.push(local(Side::Picture, (0.0, 0.0)));
        layers
            .sound_off
            .push(local(Side::Sound, layers.sound.extend_at(i)));
        // The clip's own level adds to the piece's volume (a freeze is silent).
        let mut fx = crate::piece::piece_effects(edit, s);
        if !s.freeze {
            fx.gain_db += crate::voice::level_of(edit, &s.media_id);
        }
        layers.effects.push(fx);
    }
    // Faces found before (never looked for here: that's `faces` or `analyze`).
    let mut found: HashMap<String, Option<crate::faces::Faces>> = HashMap::new();
    layers.faces = segs
        .iter()
        .map(|s| {
            found
                .entry(s.media_id.clone())
                .or_insert_with(|| crate::faces::cached(project, &s.media_id))
                .as_ref()
                .and_then(|f| f.main_face(s.src_start, s.src_end))
        })
        .collect();
    layers.reframed = segs
        .iter()
        .zip(&layers.faces)
        .filter(|(_, face)| face.is_some())
        .map(|(s, _)| s.media_id.clone())
        .collect();
}

/// The placed items that show and sound in a render: hidden video tracks
/// and muted audio tracks are left out. A missing file stops the render
/// before FFmpeg runs, with a sentence that names it. `segs` sit on the
/// `fps` frame grid. Graphics come from their renders in `graphics`.
pub fn layers(
    project: &Project,
    edit: &Edit,
    segs: &[TimelineSegment],
    fps: u32,
    graphics: &crate::graphics::JobGraphics,
) -> Result<Layers> {
    let (shown, _) = layout::resolve(edit, segs);
    let track = |id: &str| edit.tracks.iter().find(|t| t.id == id);
    let mut out = Layers {
        main_hidden: track("v1").map(|t| t.hidden).unwrap_or(false),
        main_muted: track("a1").map(|t| t.muted).unwrap_or(false),
        ..Layers::default()
    };
    main_details(project, edit, segs, fps, &mut out);
    let mut pictures: Vec<(u32, Layer, Option<crate::graphics::Blend>)> = Vec::new();
    for r in shown {
        let Some(t) = track(&r.placed.track) else {
            continue;
        };
        let off = match t.kind {
            TrackKind::Video => t.hidden,
            TrackKind::Audio => t.muted,
            TrackKind::Captions => true,
        };
        if off {
            continue;
        }
        if r.placed.graphic.is_some() {
            // Graphics without a render are left out (for_job said so).
            if let Some((layer, blend)) = graphics.layer(&r) {
                pictures.push((t.number(), layer, Some(blend)));
            }
            continue;
        }
        let media = project.media(&r.placed.media_id)?;
        let path = project.media_path(media);
        if !path.is_file() {
            return Err(not_found(format!(
                "{} is placed on {} but the file is missing. Put it back, or take it off the track.",
                media.path,
                t.id.to_uppercase()
            )));
        }
        let layer = Layer {
            path,
            media_id: media.id.clone(),
            kind: media.kind,
            src_in: r.placed.src_in,
            out_start: r.out_start,
            out_end: r.out_end,
            skip: 0.0,
            gain_db: r.placed.gain_db + crate::voice::level_of(edit, &r.placed.media_id),
            fade_in: r.placed.fade_in,
            fade_out: r.placed.fade_out,
            duck_db: r.placed.duck_db,
            speed: r.placed.speed,
            effects: crate::piece::placed_effects(&r.placed),
            to709: if t.kind == TrackKind::Video {
                media.info.to_rec709()
            } else {
                String::new()
            },
            hdr: media.info.hdr(),
        };
        if t.kind == TrackKind::Video {
            pictures.push((t.number(), layer, None));
        } else {
            out.sounds.push(layer);
        }
    }
    pictures.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.out_start.total_cmp(&b.1.out_start)));
    if out.sounds.iter().any(|l| l.duck_db < 0.0) {
        out.speech = crate::duck::speech(project, edit, segs)?;
    }
    if pictures.iter().any(|p| p.2.is_some()) {
        out.blends = pictures.iter().map(|p| p.2.clone()).collect();
        out.under = pictures
            .iter()
            .map(|p| grade_at(segs, &out, p.1.out_start))
            .collect();
    }
    out.pictures = pictures.into_iter().map(|(_, l, _)| l).collect();
    Ok(out)
}

fn grade_at(segs: &[TimelineSegment], layers: &Layers, t: f64) -> crate::grade::Grade {
    segs.iter()
        .position(|s| t >= s.out_start - 1e-6 && t < s.out_end)
        .or_else(|| segs.len().checked_sub(1))
        .and_then(|i| layers.effects.get(i))
        .map(|fx| fx.grade.clone())
        .unwrap_or_default()
}

/// Windows where the picture is black on purpose: blanked stretches of the
/// main video and dips to black, or all of it while V1 is hidden.
pub fn black_windows(segs: &[TimelineSegment], layers: &Layers) -> Vec<(f64, f64)> {
    if layers.main_hidden {
        return vec![(0.0, segs.last().map_or(0.0, |s| s.out_end))];
    }
    let mut out = Vec::new();
    for (i, s) in segs.iter().enumerate() {
        for (x, y) in layers.picture_off.get(i).map(Vec::as_slice).unwrap_or(&[]) {
            out.push((s.out_start + x, s.out_start + y));
        }
        if let Some(Join::Dip(d)) = layers.joins.get(i) {
            out.push((s.out_start - d / 2.0, s.out_start + d / 2.0));
        }
        let gap = crate::edit::gap_before(segs, i);
        if gap > 1e-6 {
            out.push((s.out_start - gap, s.out_start));
        }
    }
    out
}

/// Windows where a still is on screen, so the frozen-frame check doesn't
/// count them as a stuck picture.
pub fn still_windows(layers: &Layers) -> Vec<(f64, f64)> {
    layers
        .pictures
        .iter()
        .filter(|l| l.kind == MediaKind::Image)
        .map(|l| (l.out_start, l.out_end))
        .collect()
}

/// Half a frame early: times rounded to the millisecond can fall just past
/// their frame.
pub(crate) fn on_frames((start, end): (f64, f64), fps: u32) -> String {
    let f = fps as f64;
    let edge = |t: f64| ((t * f).round() - 0.5) / f;
    format!("enable='between(t,{:.4},{:.4})'", edge(start), edge(end))
}

fn even(x: u32) -> u32 {
    (x / 2) * 2
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Only {
    Sound,
    Picture,
}

pub(crate) struct GraphSpec<'a> {
    pub size: (u32, u32),
    pub fit: &'a str,
    pub fps: u32,
    /// Burn these ASS captions (file name inside renders/).
    pub ass_file: Option<&'a str>,
    /// Their font file is in renders/fonts/ (the brand kit's).
    pub fonts_dir: bool,
    pub loudnorm: String,
    pub only: Option<Only>,
    pub sound: Sound,
    /// Meter the voice and the bed on their own into files named from this
    /// (`<name>-voice.txt`, `<name>-bed.txt`) in the folder FFmpeg runs in
    /// (mix_report.rs).
    pub taps: Option<&'a str>,
}

/// Everything is mixed at 48 kHz stereo; a mono file is folded down before the loudness filter, so
/// it still reaches the loudness target.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sound {
    /// 48000 or 44100.
    pub sample_rate: u32,
    /// 2 (stereo) or 1 (mono).
    pub channels: u32,
}

impl Default for Sound {
    fn default() -> Self {
        Self {
            sample_rate: 48000,
            channels: 2,
        }
    }
}

pub(crate) fn build_plan(
    project: &Project,
    segs: &[TimelineSegment],
    layers: &Layers,
    spec: &GraphSpec,
) -> Result<Plan> {
    let mut plan = Plan {
        graph: String::new(),
        inputs: Vec::new(),
    };
    let (picture, sound) = (
        spec.only != Some(Only::Sound),
        spec.only != Some(Only::Picture),
    );
    let scale = scale_filter(spec);
    let (sources, copies) = sources(segs, layers);
    let has_audio = source_inputs(project, &sources, spec, (&scale, layers), &mut plan)?;

    // Output length of each piece's video, with any dissolve handles.
    let mut video_len: Vec<f64> = Vec::new();
    let xfades = (1..segs.len()).any(|i| crate::join::xfade(join_at(layers, i)).is_some());
    let exact = !sound || segs.iter().any(|s| !is_normal(s.speed)) || xfades;
    for (i, s) in segs.iter().enumerate() {
        let (n, j) = copies[i];
        if picture {
            let crop = reframed(layers, spec, &s.media_id).then(|| {
                face_crop(
                    spec.size,
                    layers.faces.get(i).copied().flatten().map(|f| f.centre()),
                )
            });
            let (chain, len) = piece_video(s, i, (n, j), layers, (spec.fps, crop), exact);
            plan.graph.push_str(&chain);
            video_len.push(len);
        }
        if !sound {
            continue;
        }
        let audio = if has_audio[&s.media_id] {
            let own = piece_audio(segs, i, (n, j), layers);
            room_under(segs, i, layers, &mut plan, own)
        } else {
            let (pre, post) = layers.sound.extend_at(i);
            format!(
                "anullsrc=r=48000:cl=stereo,atrim=duration={:.3}[sa{i}];\n",
                s.out_len() + pre + post
            )
        };
        plan.graph.push_str(&audio);
    }

    // Picture and sound join separately when the sound leads, trails or
    // crossfades, a transition overlaps pieces, or there are gaps.
    let separate = xfades || !layers.sound.is_plain() || crate::join::has_gaps(segs);
    if sound && (!picture || separate) {
        let rooms = gap_rooms(segs, layers, &mut plan);
        crate::join::sound_graph(segs, &layers.sound, &rooms, &mut plan.graph);
    }
    if picture {
        if separate || !sound {
            crate::join::picture_graph(
                segs,
                &layers.joins,
                spec.size,
                spec.fps,
                &video_len,
                &mut plan.graph,
            );
        } else {
            let pairs: String = (0..segs.len()).map(|i| format!("[sv{i}][sa{i}]")).collect();
            plan.graph.push_str(&format!(
                "{pairs}concat=n={}:v=1:a=1[vcat][acat];\n",
                segs.len()
            ));
        }
        picture_layers(layers, spec, &scale, &mut plan);
    }
    if sound {
        sound_mix(layers, spec, &mut plan);
    }
    Ok(plan)
}

fn scale_filter(spec: &GraphSpec) -> String {
    let (scale, pad) = scale_parts(spec.fit, spec.size);
    format!("{scale}{pad}")
}

/// The scaling of `scale_filter` in two parts: the scale (and crop), and
/// the letterbox padding (starting with a comma; empty when filling).
pub(crate) fn scale_parts(fit: &str, (w, h): (u32, u32)) -> (String, String) {
    if fit == "fill" {
        (
            format!("scale={w}:{h}:force_original_aspect_ratio=increase,crop={w}:{h}"),
            String::new(),
        )
    } else {
        (
            format!("scale={w}:{h}:force_original_aspect_ratio=decrease"),
            format!(",pad={w}:{h}:(ow-iw)/2:(oh-ih)/2:color=black"),
        )
    }
}

struct Source {
    media_id: String,
    /// Whole seconds, which are exact on any file's clock.
    from: f64,
    pieces: usize,
}

/// Seconds. Pieces of a clip further apart than this are read separately.
const FAR: f64 = 10.0;

/// Also, for each piece, its source and which copy of it.
fn sources(segs: &[TimelineSegment], layers: &Layers) -> (Vec<Source>, Vec<(usize, usize)>) {
    let mut out: Vec<Source> = Vec::new();
    let mut copies = Vec::new();
    for (i, s) in segs.iter().enumerate() {
        let from = if layers.starts.contains_key(&s.media_id) {
            (s.src_start - half_dissolve(join_at(layers, i)) * s.speed)
                .floor()
                .max(0.0)
        } else {
            0.0
        };
        let n = out
            .iter()
            .position(|x| x.media_id == s.media_id && (x.from - from).abs() <= FAR)
            .unwrap_or_else(|| {
                out.push(Source {
                    media_id: s.media_id.clone(),
                    from,
                    pieces: 0,
                });
                out.len() - 1
            });
        out[n].from = out[n].from.min(from);
        copies.push((n, out[n].pieces));
        out[n].pieces += 1;
    }
    (out, copies)
}

/// One input per source, its picture and sound each split into as many
/// copies as it has pieces. Returns whether each file has sound.
fn source_inputs(
    project: &Project,
    sources: &[Source],
    spec: &GraphSpec,
    (scale, layers): (&str, &Layers),
    plan: &mut Plan,
) -> Result<HashMap<String, bool>> {
    let fps = spec.fps;
    let mut has_audio: HashMap<String, bool> = HashMap::new();
    let unpadded = scale_parts(spec.fit, spec.size).0;
    // Cleaned-up sound comes in as inputs of its own, after the sources.
    let cleaned: Vec<&String> = sources
        .iter()
        .map(|s| &s.media_id)
        .filter(|m| spec.only != Some(Only::Picture) && layers.voices.contains_key(*m))
        .collect();
    let (w, h) = spec.size;
    let uncropped = format!("scale={w}:{h}:force_original_aspect_ratio=increase");
    for (n, source) in sources.iter().enumerate() {
        let media_id = &source.media_id;
        let item = project.media(media_id)?;
        let k = source.pieces;
        // A clip with a graded piece is padded after the grade (lut.rs); one
        // with a face is cropped piece by piece in a fill render.
        let scale = if reframed(layers, spec, media_id) {
            uncropped.as_str()
        } else if layers.unpadded.contains(media_id) {
            unpadded.as_str()
        } else {
            scale
        };
        let mut options = Vec::new();
        let mut pts = "PTS-STARTPTS".to_string();
        if source.from > 0.0 {
            // Keeps the frame still showing then when the frame rate varies.
            options = ["-noaccurate_seek", "-ss", &source.from.to_string()]
                .map(String::from)
                .to_vec();
            let start = layers.starts.get(media_id).copied().unwrap_or(0.0);
            pts = format!("'round(PTS+{:.6}/TB)'", source.from - start);
        }
        if spec.only != Some(Only::Sound) {
            let vouts: String = (0..k).map(|j| format!("[v{n}_{j}]")).collect();
            // FFmpeg can leave the flag that turns a phone clip on a frame it
            // already turned.
            // `fps` drops a last frame that scaling took the length of.
            plan.graph.push_str(&format!(
                "[{n}:v:0]sidedata=mode=delete:type=DISPLAYMATRIX,setpts={pts},fps={fps},tpad=stop_mode=clone:stop_duration=1,{},{scale},setsar=1,format=yuv420p,split={k}{vouts};\n",
                item.info.to_rec709()
            ));
        }
        if item.info.has_audio && spec.only != Some(Only::Picture) {
            let aouts: String = (0..k).map(|j| format!("[a{n}_{j}]")).collect();
            let from = match cleaned.iter().position(|m| *m == media_id) {
                Some(c) => sources.len() + c,
                None => n,
            };
            plan.graph.push_str(&format!(
                "[{from}:a:0]asetpts=PTS-STARTPTS,aformat=sample_fmts=fltp:sample_rates=48000:channel_layouts=stereo,asplit={k}{aouts};\n"
            ));
        }
        has_audio.insert(media_id.clone(), item.info.has_audio);
        plan.inputs.push(Input {
            options,
            path: project.media_path(item),
        });
    }
    for m in cleaned {
        plan.inputs.push(Input {
            options: Vec::new(),
            path: layers.voices[m].clone(),
        });
    }
    Ok(has_audio)
}

fn reframed(layers: &Layers, spec: &GraphSpec, media_id: &str) -> bool {
    spec.fit == "fill" && layers.reframed.iter().any(|m| m == media_id)
}

/// The crop that frames a piece on its face (the middle without one):
/// centred across, its centre 40% down, never past the picture's edge.
fn face_crop((w, h): (u32, u32), face: Option<(f64, f64)>) -> String {
    let (fx, fy) = face.unwrap_or((0.5, 0.5));
    format!(
        ",crop={w}:{h}:x='max(0,min(iw-ow,iw*{fx:.4}-ow/2))':y='max(0,min(ih-oh,ih*{fy:.4}-oh*0.4))'"
    )
}

pub(crate) fn join_at(layers: &Layers, i: usize) -> Join {
    layers.joins.get(i).copied().unwrap_or(Join::Cut)
}

/// Footage a piece needs past its end for a transition that overlaps it
/// with the next (a dissolve, wipe or push), in output seconds.
fn half_dissolve(j: Join) -> f64 {
    crate::join::xfade(j).map_or(0.0, |(_, d)| d / 2.0)
}

/// Returns the chain and its output length.
fn piece_video(
    s: &TimelineSegment,
    i: usize,
    (n, j): (usize, usize),
    layers: &Layers,
    (fps, crop): (u32, Option<String>),
    exact: bool,
) -> (String, f64) {
    let d = s.out_len();
    let (join_in, join_out) = (join_at(layers, i), join_at(layers, i + 1));
    let pts = if is_normal(s.speed) && !exact {
        "setpts=PTS-STARTPTS".to_string()
    } else if is_normal(s.speed) {
        // `setpts` forgets the frame rate, which the padding below needs.
        format!("setpts=PTS-STARTPTS,fps={fps}")
    } else {
        format!("setpts=(PTS-STARTPTS)/{:.6},fps={fps}", s.speed)
    };
    let (pre, post) = (half_dissolve(join_in), half_dissolve(join_out));
    let fx = layers.effects.get(i).cloned().unwrap_or_default();
    let mut chain = crate::piece_filters::piece_picture(s, &fx, (n, j), fps, (pre, post))
        .unwrap_or_else(|| {
            format!(
                "[v{n}_{j}]trim=start={:.4}:end={:.4},{pts}",
                s.src_start - pre * s.speed,
                s.src_end + post * s.speed
            )
        });
    if let Some(crop) = crop {
        chain.push_str(&crop);
    }
    // Its grade, before the transform puts it on black.
    if let Some(grade) = layers.grades.get(i) {
        chain.push_str(grade);
    }
    if layers.blurred.get(i).copied().unwrap_or(false) {
        chain.push_str(&format!(
            ",split[mr{i}a][mr{i}b];[mr{i}b]gblur=sigma=40,eq=brightness=-0.06[mr{i}g];[mr{i}a]format=yuva420p{}[mr{i}f];[mr{i}g][mr{i}f]overlay=format=auto",
            crate::piece_filters::look(&fx, fps, pre, pre, false)
        ));
    } else {
        chain.push_str(&crate::piece_filters::look(&fx, fps, pre, pre, true));
    }
    for (x, y) in layers.picture_off.get(i).map(Vec::as_slice).unwrap_or(&[]) {
        chain.push_str(&format!(
            ",drawbox=x=0:y=0:w=iw:h=ih:color=black:t=fill:{}",
            on_frames((x + pre, y + pre), fps)
        ));
    }
    if let Join::Dip(t) = join_in {
        chain.push_str(&format!(",fade=t=in:st=0:d={:.3}", t / 2.0));
    }
    if let Join::DipWhite(t) = join_in {
        chain.push_str(&format!(",fade=t=in:st=0:d={:.3}:color=white", t / 2.0));
    }
    if let Join::Dip(t) = join_out {
        chain.push_str(&format!(
            ",fade=t=out:st={:.3}:d={:.3}",
            (d - t / 2.0).max(0.0),
            t / 2.0
        ));
    }
    if let Join::DipWhite(t) = join_out {
        chain.push_str(&format!(
            ",fade=t=out:st={:.3}:d={:.3}:color=white",
            (d - t / 2.0).max(0.0),
            t / 2.0
        ));
    }
    let len = d + pre + post;
    if exact {
        chain.push_str(&format!(
            ",tpad=stop_mode=clone:stop_duration=1,trim=duration={len:.4},setpts=PTS-STARTPTS"
        ));
    }
    (format!("{chain}[sv{i}];\n"), len)
}

fn piece_audio(
    segs: &[TimelineSegment],
    i: usize,
    (n, j): (usize, usize),
    layers: &Layers,
) -> String {
    let s = &segs[i];
    // A J or L cut or a crossfade moves where its sound starts and ends.
    let (pre, post) = layers.sound.extend_at(i);
    let d = s.out_len() + pre + post;
    let (join_in, join_out) = (join_at(layers, i), join_at(layers, i + 1));
    let fx = layers.effects.get(i).cloned().unwrap_or_default();
    let mut chain = match crate::piece_filters::piece_sound(s, i, &fx, (n, j), (pre, post)) {
        Some(chain) => chain,
        None => {
            let mut chain = format!(
                "[a{n}_{j}]atrim=start={:.4}:end={:.4},asetpts=PTS-STARTPTS",
                s.src_start - pre * s.speed,
                s.src_end + post * s.speed
            );
            if !is_normal(s.speed) {
                chain.push_str(&format!(",{},apad,atrim=end={d:.4}", atempo(s.speed)));
            }
            chain
        }
    };
    chain.push_str(&crate::piece_filters::gain(&fx));
    let freeze = |k: usize| segs.get(k).is_some_and(|x| x.freeze);
    // Where the same footage carries on at a new volume (a split), start at
    // the volume before and ease to this one, so the level doesn't jump.
    let before = (i > 0 && join_in == Join::Continuous && !s.freeze && !freeze(i - 1))
        .then(|| layers.effects.get(i - 1).map_or(0.0, |p| p.gain_db))
        .filter(|db| (db - fx.gain_db).abs() > 0.01);
    let off = layers.sound_off.get(i).map(Vec::as_slice).unwrap_or(&[]);
    chain.push_str(&envelope(before.map(|db| db - fx.gain_db), off));
    // Fade only at real cuts: a split or speed change carries straight on,
    // and a crossfade fades by itself. A freeze frame's edges are splits,
    // but its silence would cut the sound off with a click.
    let fade = 0.012f64.min(d / 4.0);
    let cut_in = join_in != Join::Continuous || (i > 0 && freeze(i - 1));
    let cut_out = join_out != Join::Continuous || freeze(i + 1);
    if cut_in && layers.sound.crossfade_at(i) == 0.0 {
        chain.push_str(&format!(",afade=t=in:st=0:d={fade:.3}"));
    }
    if cut_out && layers.sound.crossfade_at(i + 1) == 0.0 {
        chain.push_str(&format!(
            ",afade=t=out:st={:.3}:d={fade:.3}",
            (d - fade).max(0.0)
        ));
    }
    format!("{chain}[sa{i}];\n")
}

/// Seconds a piece takes to ease from the volume before a split to its own.
const GAIN_EASE: f64 = 0.05;
/// Seconds a silenced stretch takes to fade out and back in, inside it.
const SILENCE_EASE: f64 = 0.015;

/// Volume changes inside a piece's sound, sample by sample so they don't
/// click (FFmpeg's volume filter changes only once per block of samples):
/// easing in from `from_db` (relative to the piece's own volume) at its
/// start, and fading out and back in at each silenced stretch (seconds
/// from the start of its sound). Empty when there's neither.
fn envelope(from_db: Option<f64>, off: &[(f64, f64)]) -> String {
    let mut parts = Vec::new();
    if let Some(db) = from_db {
        let r = 10f64.powf(db / 20.0);
        parts.push(format!("({r:.6}+{:.6}*min(t/{GAIN_EASE},1))", 1.0 - r));
    }
    parts.extend(sounding(off));
    if parts.is_empty() {
        return String::new();
    }
    format!(",aeval='val(ch)*{}':c=same", parts.join("*"))
}

/// How much of a piece's sound plays at each silenced stretch, as an
/// expression of `t`: 1 outside, 0 inside, fading over `SILENCE_EASE` just
/// inside its edges. None without silenced stretches.
fn sounding(off: &[(f64, f64)]) -> Option<String> {
    let parts: Vec<String> = off
        .iter()
        .map(|(x, y)| {
            let e = SILENCE_EASE.min((y - x) / 2.0).max(0.001);
            format!(
                "clip(max(({:.4}-t)/{e:.4},(t-{:.4})/{e:.4}),0,1)",
                x + e,
                y - e
            )
        })
        .collect();
    (!parts.is_empty()).then(|| parts.join("*"))
}

/// For each gap in the main video (by the piece after it), the input of
/// room tone that fills it and its volume: the room of the clip before it
/// (or after, for a gap at the start).
fn gap_rooms(
    segs: &[TimelineSegment],
    layers: &Layers,
    plan: &mut Plan,
) -> Vec<Option<(usize, f64)>> {
    (0..segs.len())
        .map(|i| {
            let gap = crate::edit::gap_before(segs, i);
            if gap <= 1e-6 {
                return None;
            }
            let k = if i > 0 { i - 1 } else { i };
            let room = layers.rooms.get(&segs[k].media_id)?;
            let n = plan.inputs.len();
            plan.inputs.push(Input {
                options: vec![
                    "-stream_loop".into(),
                    "-1".into(),
                    "-t".into(),
                    format!("{:.3}", gap + 0.1),
                ],
                path: room.clone(),
            });
            Some((n, layers.effects.get(k).map_or(0.0, |fx| fx.gain_db)))
        })
        .collect()
}

/// Room tone (room_tone.rs) under piece `i` when it has a hole: under a
/// freeze frame throughout, under silenced stretches exactly where its own
/// sound fades out. `chain` is the piece's sound, ending in `[sa{i}]`; the
/// room comes in as an input of its own, looped to the length needed.
fn room_under(
    segs: &[TimelineSegment],
    i: usize,
    layers: &Layers,
    plan: &mut Plan,
    chain: String,
) -> String {
    let s = &segs[i];
    let Some(room) = layers.rooms.get(&s.media_id) else {
        return chain;
    };
    let off = layers.sound_off.get(i).map(Vec::as_slice).unwrap_or(&[]);
    let (pre, post) = layers.sound.extend_at(i);
    let d = s.out_len() + pre + post;
    let shape = if s.freeze {
        format!(
            "afade=t=in:d={e},afade=t=out:st={:.4}:d={e}",
            (d - crate::room_tone::EDGE).max(0.0),
            e = crate::room_tone::EDGE
        )
    } else {
        match sounding(off) {
            Some(on) => format!("aeval='val(ch)*(1-{on})':c=same"),
            None => return chain,
        }
    };
    // At the clip's volume there: a freeze has none of its own, so it takes
    // the piece beside it.
    let gain = if s.freeze {
        [i.checked_sub(1), Some(i + 1)]
            .into_iter()
            .flatten()
            .find(|&k| {
                segs.get(k)
                    .is_some_and(|x| !x.freeze && x.media_id == s.media_id)
            })
            .and_then(|k| layers.effects.get(k))
            .map_or(0.0, |fx| fx.gain_db)
    } else {
        layers.effects.get(i).map_or(0.0, |fx| fx.gain_db)
    };
    let n = plan.inputs.len();
    plan.inputs.push(Input {
        options: vec![
            "-stream_loop".into(),
            "-1".into(),
            "-t".into(),
            format!("{:.3}", d + 0.1),
        ],
        path: room.clone(),
    });
    let own = chain.trim_end().trim_end_matches(';');
    let own = own.strip_suffix(&format!("[sa{i}]")).unwrap_or(own);
    format!(
        "{own}[sr{i}];\n[{n}:a:0]asetpts=PTS-STARTPTS,aformat=sample_fmts=fltp:sample_rates=48000:channel_layouts=stereo,atrim=duration={d:.4},volume={gain:.2}dB,{shape},aformat=channel_layouts=stereo[rt{i}];\n[sr{i}]aformat=channel_layouts=stereo[so{i}];\n[so{i}][rt{i}]amix=inputs=2:normalize=0:duration=first:dropout_transition=0[sa{i}];\n"
    )
}

/// Output options that say the file is Rec. 709 video range. Without them
/// players guess, and some (browsers, QuickTime) guess differently, so the
/// same file looks different from one to the next. They label the file;
/// they don't change its pixels.
pub(crate) const REC709_TAGS: [&str; 8] = [
    "-color_primaries",
    "bt709",
    "-color_trc",
    "bt709",
    "-colorspace",
    "bt709",
    "-color_range",
    "tv",
];

/// The same, on the frames: since FFmpeg 8 the encoder takes these two from
/// the frames and ignores the options above.
pub(crate) const REC709_FRAMES: &str = "setparams=color_primaries=bt709:color_trc=bt709";

/// From [vcat] to [vout]: V1 blacked out when hidden, the pictures on other
/// tracks laid over from the lowest track up (higher ones end up on top),
/// then the captions burned in.
fn picture_layers(layers: &Layers, spec: &GraphSpec, scale: &str, plan: &mut Plan) {
    let fps = spec.fps;
    let mut video = "vcat".to_string();
    if layers.main_hidden {
        plan.graph
            .push_str("[vcat]drawbox=x=0:y=0:w=iw:h=ih:color=black:t=fill[vhid];\n");
        video = "vhid".into();
    }
    if !layers.pictures.is_empty() {
        // Joined pieces are timed in microseconds, which makes pictures over
        // them skip and repeat frames.
        plan.graph
            .push_str(&format!("[{video}]settb=1/{fps}[vgrid];\n"));
        video = "vgrid".into();
    }
    for (k, l) in layers.pictures.iter().enumerate() {
        let n = plan.inputs.len();
        let length = l.out_end - l.out_start - l.skip;
        let shown_from = l.out_start + l.skip;
        let options = if l.kind == MediaKind::Image {
            vec![
                "-loop".into(),
                "1".into(),
                "-framerate".into(),
                fps.to_string(),
                "-t".into(),
                format!("{length:.3}"),
            ]
        } else {
            vec![
                "-ss".into(),
                format!("{:.3}", l.src_in + l.skip * l.speed),
                "-t".into(),
                format!("{:.3}", length * l.speed),
            ]
        };
        plan.inputs.push(Input {
            options,
            path: l.path.clone(),
        });
        let pts = if is_normal(l.speed) || l.kind == MediaKind::Image {
            format!("setpts=PTS-STARTPTS+{shown_from:.3}/TB")
        } else {
            format!("setpts=(PTS-STARTPTS)/{:.6}+{shown_from:.3}/TB", l.speed)
        };
        let fx = &l.effects;
        let (reverse, step) = crate::piece_filters::placed_timing(fx, l.kind, l.speed, fps);
        let look = crate::piece_filters::look(fx, fps, -l.skip, l.out_start, false);
        // Its grade goes between scaling and letterboxing.
        let scale = match layers.picture_grades.get(k) {
            Some(grade) if !grade.is_empty() => {
                let (fit, pad) = scale_parts(spec.fit, spec.size);
                format!("{fit}{grade}{pad}")
            }
            _ => scale.to_string(),
        };
        let to709 = if l.to709.is_empty() {
            String::new()
        } else {
            format!("{},", l.to709)
        };
        // Slow motion's in-between frames are quicker to make after scaling.
        let (first, then) = if step.starts_with("fps=") {
            (format!("{step},"), String::new())
        } else {
            (String::new(), format!("{step},"))
        };
        plan.graph.push_str(&format!(
            "[{n}:v:0]{reverse}{pts},{first}{to709}{scale},setsar=1,{then}format=yuva420p{look}[ov{k}];\n"
        ));
        let span = (l.out_start, l.out_end);
        match crate::piece_filters::blend(fx, &video, k, span, spec.size, fps) {
            Some(blended) => plan.graph.push_str(&blended),
            None => plan.graph.push_str(&format!(
                "[{video}][ov{k}]overlay=eof_action=pass:{},format=yuv420p[vo{k}];\n",
                on_frames(span, fps)
            )),
        }
        video = format!("vo{k}");
    }
    match spec.ass_file {
        Some(f) => {
            let fonts = if spec.fonts_dir {
                ":fontsdir=fonts"
            } else {
                ""
            };
            plan.graph.push_str(&format!(
                "[{video}]subtitles=filename={f}{fonts},{REC709_FRAMES}[vout];\n"
            ))
        }
        None => plan
            .graph
            .push_str(&format!("[{video}]{REC709_FRAMES}[vout];\n")),
    }
}

/// From [acat] to [aout]: A1 silenced when muted, the sound on other tracks
/// mixed under it at its place and volume, then loudness-normalized.
fn sound_mix(layers: &Layers, spec: &GraphSpec, plan: &mut Plan) {
    let mut audio = "acat".to_string();
    if layers.main_muted {
        plan.graph.push_str("[acat]volume=0[amut];\n");
        audio = "amut".into();
    }
    if let Some(name) = spec.taps {
        plan.graph.push_str(&format!(
            "[{audio}]asplit=2[{audio}0][vtap];\n[vtap]{}",
            meter(&format!("{name}-voice.txt"), "")
        ));
        audio = format!("{audio}0");
    }
    if !layers.sounds.is_empty() {
        let mut labels = format!("[{audio}]");
        for (k, l) in layers.sounds.iter().enumerate() {
            let n = plan.inputs.len();
            let length = l.out_end - l.out_start;
            plan.inputs.push(Input {
                options: vec![
                    "-ss".into(),
                    format!("{:.3}", l.src_in),
                    "-t".into(),
                    format!("{:.3}", length * l.speed),
                ],
                path: l.path.clone(),
            });
            let delay = (l.out_start * 1000.0).round() as i64;
            let tempo =
                crate::piece_filters::placed_tempo(&l.effects, l.speed).unwrap_or_else(|| {
                    if is_normal(l.speed) {
                        String::new()
                    } else {
                        format!("{},", atempo(l.speed))
                    }
                });
            // The fade out ends where it stops.
            let mut fades = String::new();
            if l.fade_in > 0.0 {
                fades.push_str(&format!("afade=t=in:st=0:d={:.3},", l.fade_in.min(length)));
            }
            if l.fade_out > 0.0 {
                let d = l.fade_out.min(length);
                fades.push_str(&format!("afade=t=out:st={:.3}:d={d:.3},", length - d));
            }
            let duck = crate::duck::filter(&layers.speech, l.out_start, l.out_end, l.duck_db);
            plan.graph.push_str(&format!(
                "[{n}:a:0]asetpts=PTS-STARTPTS,aformat=sample_fmts=fltp:sample_rates=48000:channel_layouts=stereo,{tempo}{fades}volume={:.2}dB{duck},adelay={delay}:all=1[snd{k}];\n",
                l.gain_db
            ));
            labels.push_str(&format!("[snd{k}]"));
        }
        if let Some(name) = spec.taps {
            let n = layers.sounds.len();
            labels = format!("[{audio}]");
            let mut bed = String::new();
            for k in 0..n {
                plan.graph
                    .push_str(&format!("[snd{k}]asplit=2[snd{k}m][snd{k}b];\n"));
                labels.push_str(&format!("[snd{k}m]"));
                bed.push_str(&format!("[snd{k}b]"));
            }
            let tap = meter(&format!("{name}-bed.txt"), "");
            plan.graph.push_str(&if n == 1 {
                format!("{bed}{tap}")
            } else {
                format!("{bed}amix=inputs={n}:normalize=0:dropout_transition=0,{tap}")
            });
        }
        plan.graph.push_str(&format!(
            "{labels}amix=inputs={}:normalize=0:duration=first:dropout_transition=0[amix];\n",
            layers.sounds.len() + 1
        ));
        audio = "amix".into();
    }
    // Mono: folded down first, and normalized as dual mono (it plays on both
    // speakers), so it sounds as loud as stereo would.
    let (fold, dual) = if spec.sound.channels == 1 {
        ("pan=mono|c0=0.5*c0+0.5*c1,", ":dual_mono=true")
    } else {
        ("", "")
    };
    plan.graph.push_str(&format!(
        "[{audio}]{fold}{}{dual},aresample={}[aout]\n",
        spec.loudnorm, spec.sound.sample_rate
    ));
}

/// A meter on a sound that ends there: its momentary loudness every 0.1 s,
/// printed to `file` (mix_report.rs), with `extra` options for the meter.
fn meter(file: &str, extra: &str) -> String {
    format!(
        "ebur128=metadata=1{extra},ametadata=mode=print:key=lavfi.r128.M:file={file},anullsink;\n"
    )
}

/// The basic loudness filter (single pass, used for previews).
fn loudnorm_single(target: f64) -> String {
    format!("loudnorm=I={target}:TP={TARGET_TP}:LRA={TARGET_LRA}")
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoudnessReport {
    /// What it was levelled to (LUFS): -14 with a picture, -16 sound only.
    pub target_lufs: f64,
    /// The mix before levelling: its loudness (LUFS), true peak (dBTP) and
    /// loudness range (LU).
    pub measured_lufs: f64,
    pub measured_true_peak_dbtp: f64,
    pub measured_range_lu: f64,
    /// The same mix measured only where words play (null without a
    /// transcript or speech).
    pub speech_lufs: Option<f64>,
    /// True when one steady gain brought it to the target; false when the
    /// leveller rode the volume up and down (the range or the peak was too
    /// big for plain gain), which lifts quiet stretches.
    pub plain_gain: bool,
    /// What a listener would notice in the mix, with its times
    /// (mix_report.rs).
    #[serde(default)]
    pub flags: Vec<crate::mix_report::MixFlag>,
}

/// The measuring pass's result: the exact filter for the second pass, and
/// what it measured (None for silence).
#[derive(Serialize, Deserialize)]
struct Measured {
    filter: String,
    report: Option<LoudnessReport>,
}

/// Speech and the whole mix this many LU apart are worth a warning.
const SPEECH_APART_LU: f64 = 2.0;

/// `loudnorm_two_pass`, or what it found before for the same mix.
#[allow(clippy::too_many_arguments)] // It takes the same as the pass itself.
fn measured_mix(
    ffmpeg: &std::path::Path,
    project: &Project,
    segs: &[TimelineSegment],
    layers: &Layers,
    renders: &std::path::Path,
    sound: Sound,
    target: f64,
    speech: &[(f64, f64)],
    name: &str,
    progress: &dyn Fn(&str),
) -> Result<Measured> {
    let spec = GraphSpec {
        size: (2, 2),
        fit: "fit",
        fps: 30,
        ass_file: None,
        fonts_dir: false,
        loudnorm: loudnorm_single(target),
        only: Some(Only::Sound),
        sound,
        taps: None,
    };
    let plan = build_plan(project, segs, layers, &spec)?;
    let hash = fingerprint(&format!("{MIX_VERSION}\n{speech:?}\n{}", plan.recipe()));
    let cache = project
        .dir
        .join("cache")
        .join("mix")
        .join(format!("{hash}.json"));
    if let Some(found) = fs::read(&cache)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
    {
        return Ok(found);
    }
    let measured = loudnorm_two_pass(
        ffmpeg, project, segs, layers, renders, sound, target, speech, name, progress,
    )?;
    if let Some(dir) = cache.parent() {
        fs::create_dir_all(dir)?;
    }
    write_json(&cache, &measured)?;
    Ok(measured)
}

/// Measure the edit's loudness (first pass of two-pass normalization) and
/// return the exact filter for the second pass. The voice, the bed and the
/// mix are metered on their own as well (files named from `name` in
/// renders/), for the speech's loudness (the mix where words play,
/// `speech`, output seconds) and the mix's flags (mix_report.rs).
#[allow(clippy::too_many_arguments)]
fn loudnorm_two_pass(
    ffmpeg: &std::path::Path,
    project: &Project,
    segs: &[TimelineSegment],
    layers: &Layers,
    renders: &std::path::Path,
    sound: Sound,
    target: f64,
    speech: &[(f64, f64)],
    name: &str,
    progress: &dyn Fn(&str),
) -> Result<Measured> {
    let dual = if sound.channels == 1 {
        ":dual_mono=true"
    } else {
        ""
    };
    // The mix splits before the leveller: one side is measured by it, the
    // other metered every 0.1 s.
    let spec = GraphSpec {
        size: (2, 2),
        fit: "fit",
        fps: 30,
        ass_file: None,
        fonts_dir: false,
        loudnorm: format!(
            "asplit=2[lmix][ltap];[lmix]{}:print_format=json",
            loudnorm_single(target)
        ),
        only: Some(Only::Sound),
        sound,
        taps: Some(name),
    };
    let mut plan = build_plan(project, segs, layers, &spec)?;
    plan.graph = format!(
        "{};\n[ltap]{}",
        plan.graph.trim_end(),
        meter(&format!("{name}-mix.txt"), dual)
    );
    let tap = |stem: &str| renders.join(format!("{name}-{stem}.txt"));
    for stem in ["voice", "bed", "mix"] {
        let _ = fs::remove_file(tap(stem));
    }
    let graph_file = renders.join(format!("graph-loudness-{name}.txt"));
    fs::write(&graph_file, &plan.graph)?;
    let mut cmd = command(ffmpeg);
    // In renders/, where the meters write their files.
    cmd.current_dir(renders)
        .args(FFMPEG_PROGRESS)
        .args(["-hide_banner", "-nostdin"]);
    for input in &plan.inputs {
        cmd.args(&input.options).arg("-i").arg(&input.path);
    }
    cmd.arg("-/filter_complex")
        .arg(&graph_file)
        .args(["-map", "[aout]", "-f", "null", "-"]);
    let out = run_ffmpeg_progress(
        &mut cmd,
        "ffmpeg (loudness measurement)",
        crate::edit::output_length(segs),
        "Measuring loudness",
        progress,
    )?;
    let log = String::from_utf8_lossy(&out.stderr);
    let read = |stem: &str| {
        let text = fs::read_to_string(tap(stem)).ok();
        let _ = fs::remove_file(tap(stem));
        text.map(|t| crate::mix_report::parse_meter(&t))
    };
    let (voice, bed, mix) = (read("voice"), read("bed"), read("mix"));
    // Silence (for example every audio track muted) measures as -inf:
    // there's nothing to correct, so the single-pass filter is enough.
    let Some(m) = parse_loudnorm_json(&log) else {
        return Ok(Measured {
            filter: loudnorm_single(target),
            report: None,
        });
    };
    let num = |v: &str| v.parse::<f64>().unwrap_or(0.0);
    let (lufs, peak, range) = (num(&m.0), num(&m.1), num(&m.2));
    // FFmpeg's leveller uses plain gain only when the range fits its target
    // and the gain wouldn't push the true peak over its ceiling; otherwise
    // it rides the volume (its documentation, `linear`).
    let plain_gain = range <= TARGET_LRA && peak + (target - lufs) <= TARGET_TP;
    let mix = mix.unwrap_or_default();
    let speech_lufs = crate::mix_report::talk(&mix, speech);
    // The main video's real cuts, where its room may step.
    let cuts: Vec<f64> = (1..segs.len())
        .filter(|&i| {
            join_at(layers, i) != Join::Continuous && crate::edit::gap_before(segs, i) <= 1e-6
        })
        .map(|i| segs[i].out_start)
        .collect();
    let flags = match &voice {
        Some(voice) => crate::mix_report::flags(
            &crate::mix_report::Stems {
                mix: &mix,
                voice,
                bed: bed.as_deref(),
            },
            speech,
            &cuts,
            crate::edit::output_length(segs),
        ),
        None => Vec::new(),
    };
    Ok(Measured {
        filter: format!(
            "{}:measured_I={}:measured_TP={}:measured_LRA={}:measured_thresh={}:offset={}:linear=true",
            loudnorm_single(target),
            m.0,
            m.1,
            m.2,
            m.3,
            m.4
        ),
        report: Some(LoudnessReport {
            target_lufs: target,
            measured_lufs: round3(lufs),
            measured_true_peak_dbtp: round3(peak),
            measured_range_lu: round3(range),
            speech_lufs: speech_lufs.map(round3),
            plain_gain,
            flags,
        }),
    })
}

/// A warning when the speech is much quieter or louder than the whole mix:
/// levelling the whole mix to the target then leaves the voice off it, as
/// when a loud music intro turns the voice down for the whole video.
fn speech_loudness_check(l: &LoudnessReport) -> Option<crate::check::CheckItem> {
    let speech = l.speech_lufs?;
    let apart = speech - l.measured_lufs;
    let passed = apart.abs() <= SPEECH_APART_LU;
    let target = l.target_lufs;
    let voice = round3(target + apart);
    Some(crate::check::CheckItem {
        name: "speech_loudness".into(),
        passed,
        severity: "warning".into(),
        detail: if passed {
            format!("the speech measures {speech:.1} LUFS, the whole mix {:.1}: the voice lands near {target} LUFS", l.measured_lufs)
        } else {
            format!(
                "the speech measures {speech:.1} LUFS but the whole mix {:.1}, so levelling the mix leaves the voice at about {voice:.1} LUFS: {} where nobody speaks (music, effects or the picture's own sound), or set those parts' level",
                l.measured_lufs,
                if apart < 0.0 { "something is loud" } else { "something is quiet" }
            )
        },
    })
}

/// (input_i, input_tp, input_lra, input_thresh, target_offset) from loudnorm's JSON.
fn parse_loudnorm_json(log: &str) -> Option<(String, String, String, String, String)> {
    let start = log.rfind('{')?;
    let end = start + log[start..].find('}')?;
    let v: serde_json::Value = serde_json::from_str(&log[start..=end]).ok()?;
    let get = |k: &str| -> Option<String> {
        let s = v.get(k)?.as_str()?.trim().to_string();
        // A silent edit measures as -inf; fall back to neutral values.
        if s.contains("inf") {
            None
        } else {
            Some(s)
        }
    };
    Some((
        get("input_i")?,
        get("input_tp")?,
        get("input_lra")?,
        get("input_thresh")?,
        get("target_offset")?,
    ))
}

pub fn render(
    tools: &Tools,
    project: &Project,
    opts: &RenderOptions,
    progress: &dyn Fn(&str),
) -> Result<RenderReport> {
    render_skip(tools, project, opts, false, progress)
}

/// `skip_graphics` leaves out graphics that aren't rendered yet instead of
/// refusing (with a warning).
pub fn render_skip(
    tools: &Tools,
    project: &Project,
    opts: &RenderOptions,
    skip_graphics: bool,
    progress: &dyn Fn(&str),
) -> Result<RenderReport> {
    let target = project.target(&opts.target)?.clone();
    let size = if opts.final_quality {
        (even(target.width), even(target.height))
    } else {
        (even(target.width / 2), even(target.height / 2))
    };
    let quality = match (opts.final_quality, opts.high_quality) {
        (true, true) => "high",
        (true, false) => "final",
        (false, _) => "preview",
    };
    let output = match &opts.output {
        Some(p) => p.clone(),
        None if opts.final_quality => opts
            .output_dir
            .clone()
            .unwrap_or_else(|| project.exports_dir())
            .join(format!(
                "{}-{}.mp4",
                sanitize(&project.file.name),
                target.name
            )),
        None => project
            .dir
            .join("renders")
            .join(format!("preview-{}.mp4", target.name)),
    };
    let encode: &[&str] = if opts.final_quality && opts.high_quality {
        &[
            "-c:v", "libx264", "-preset", "slow", "-crf", "16", "-pix_fmt", "yuv420p", "-c:a",
            "aac", "-b:a", "256k",
        ]
    } else if opts.final_quality {
        &[
            "-c:v", "libx264", "-preset", "medium", "-crf", "20", "-pix_fmt", "yuv420p", "-c:a",
            "aac", "-b:a", "192k",
        ]
    } else {
        &[
            "-c:v", "libx264", "-preset", "veryfast", "-crf", "28", "-pix_fmt", "yuv420p", "-c:a",
            "aac", "-b:a", "128k",
        ]
    };
    let mut encode: Vec<String> = encode.iter().map(|s| s.to_string()).collect();
    encode.extend(REC709_TAGS.map(String::from));
    encode.extend(["-movflags", "+faststart"].map(String::from));
    let job = Job {
        work_name: format!("{}-{quality}", target.name),
        target: target.name.clone(),
        quality: quality.to_string(),
        width: size.0,
        height: size.1,
        fit: target.fit.clone(),
        fps: None,
        audio_only: false,
        sound: Sound::default(),
        captions: opts.captions,
        encode,
        output,
        dry_run: opts.dry_run,
        skip_graphics,
        in_stretches: !opts.final_quality,
    };
    render_job(tools, project, &job, progress)
}

#[derive(Debug, Clone)]
pub struct Job {
    /// Names its working files in renders/ ("16x9-final", "shorts-export").
    pub work_name: String,
    pub target: String,
    /// As reported: "preview", "final", "high", or a preset's quality.
    pub quality: String,
    /// Frame size and framing ("fit" letterboxes, "fill" crops); unused
    /// for sound only.
    pub width: u32,
    pub height: u32,
    pub fit: String,
    /// Output frame rate; None takes the first clip's (`choose_fps`).
    pub fps: Option<u32>,
    pub audio_only: bool,
    pub sound: Sound,
    pub captions: CaptionsMode,
    /// FFmpeg options between the stream maps and the output file.
    pub encode: Vec<String>,
    pub output: PathBuf,
    pub dry_run: bool,
    pub skip_graphics: bool,
    /// `encode` is then only for a preview that has to be rendered whole.
    pub in_stretches: bool,
}

pub fn render_job(
    tools: &Tools,
    project: &Project,
    job: &Job,
    progress: &dyn Fn(&str),
) -> Result<RenderReport> {
    let ffmpeg = tools.ffmpeg()?;
    let edit = project.edit()?;
    let fps = job.fps.unwrap_or_else(|| choose_fps(project, &edit));
    let segs = snap(&timeline(&edit), fps, |id| {
        project.media(id).ok().map(|m| m.info.duration)
    });
    if segs.is_empty() {
        return Err(conflict(
            "nothing to render: every clip is left out or fully cut",
        ));
    }
    let size = (job.width, job.height);
    let renders = project.dir.join("renders");
    let output = job.output.clone();

    // Sound on its own can have an SRT, grouped as for 16:9.
    let mode = job.captions;
    let frame = if job.audio_only { (1920, 1080) } else { size };
    let cues = if edit.captions.enabled && mode != CaptionsMode::None {
        let mut cues = captions::build_cues(project, &edit, &segs, frame.0, frame.1)?;
        if !job.audio_only {
            captions::off_faces(project, &segs, &mut cues, frame, &job.fit, &edit.captions);
        }
        cues
    } else {
        Vec::new()
    };
    // Horizontal video shows captions only when they're on for it too.
    let shows = size.1 > size.0 || edit.captions.horizontal;
    let burn = !job.audio_only
        && shows
        && !cues.is_empty()
        && matches!(mode, CaptionsMode::Burn | CaptionsMode::Both);
    let ass_name = format!("captions-{}.ass", job.work_name);
    let srt_path = (!cues.is_empty() && matches!(mode, CaptionsMode::Srt | CaptionsMode::Both))
        .then(|| output.with_extension("srt"));

    // Burned in: all but those a phrase or quote graphic shows already.
    let aside = crate::graphic_notes::shown_by_graphics(&edit, &segs, &cues);
    let burned: Vec<captions::Cue> = cues
        .iter()
        .zip(&aside)
        .filter(|(_, aside)| !**aside)
        .map(|(c, _)| c.clone())
        .collect();
    let lettering = if burn {
        captions::lettering(&edit.captions)
    } else {
        captions::Lettering::default()
    };
    let mut spec = GraphSpec {
        size,
        fit: &job.fit,
        fps,
        ass_file: burn.then_some(ass_name.as_str()),
        fonts_dir: lettering.file.is_some(),
        loudnorm: loudnorm_single(target_lufs(job.audio_only)),
        only: job.audio_only.then_some(Only::Sound),
        sound: job.sound,
        taps: None,
    };
    let graphics = if job.audio_only {
        crate::graphics::JobGraphics::default()
    } else {
        let mut g =
            crate::graphics::for_job(tools, project, &edit, &segs, size, &job.target, &job.fit);
        g.draw_missing(tools, job.skip_graphics, job.dry_run, progress)?;
        g
    };
    let mut layers = layers(project, &edit, &segs, fps, &graphics)?;
    graphics.make_room(&segs, &mut layers);
    let room_warnings = prepare_sound(
        tools,
        project,
        &edit,
        &segs,
        &mut layers,
        job.dry_run,
        progress,
    )?;
    if !job.audio_only {
        crate::lut::attach(project, &segs, &mut layers, &job.fit, size, !job.dry_run)?;
        crate::graphics::attach(project, &mut layers, size, !job.dry_run)?;
    }
    let mut plan = build_plan(project, &segs, &layers, &spec)?;
    let graph_file = renders.join(format!("graph-{}.txt", job.work_name));

    let mut args: Vec<String> = ["-y", "-hide_banner", "-loglevel", "error", "-nostdin"]
        .map(String::from)
        .to_vec();
    for input in &plan.inputs {
        args.extend(input.options.iter().cloned());
        args.push("-i".into());
        args.push(input.path.display().to_string());
    }
    // FFmpeg 7.0's form; 8.0 removed -filter_complex_script.
    args.push("-/filter_complex".into());
    args.push(graph_file.display().to_string());
    if !job.audio_only {
        args.extend(["-map", "[vout]"].map(String::from));
        // The output's frame rate, stated: a filter such as setpts can leave
        // it unknown, and FFmpeg would then re-time the video to 25 fps.
        args.extend(["-r".to_string(), fps.to_string()]);
    }
    args.extend(["-map", "[aout]"].map(String::from));
    args.extend(job.encode.iter().cloned());
    let planned = round3(crate::edit::output_length(&segs));
    if !job.audio_only {
        // Not `-shortest`: sound a hair shorter would drop the last frame.
        let frames = (planned * fps as f64).round();
        args.extend(["-t".to_string(), format!("{:.6}", frames / fps as f64)]);
    }
    args.push(output.display().to_string());

    // Sound on its own has no cuts to see or captions on screen to check.
    let mut plan_checks = Vec::new();
    if !job.audio_only {
        plan_checks.push(crate::check::cut_points(&segs, fps));
        plan_checks.push(crate::cut_notes::check(tools, project, &segs));
        plan_checks.push(crate::graphic_notes::check(project, &edit, &segs));
        plan_checks.push(crate::scopes::log_check(tools, project, &edit, &segs));
        if !cues.is_empty() {
            let words = captions::output_words(project, &edit, &segs)?;
            let starts: Vec<f64> = words.iter().map(|w| w.start).collect();
            plan_checks.push(crate::check::caption_timing(&cues, &starts, planned));
            if burn {
                plan_checks.push(captions::notes(
                    project,
                    &segs,
                    &burned,
                    &words,
                    size,
                    &job.fit,
                    &edit.captions,
                ));
            }
        }
        plan_checks.extend(graphics.check());
    }
    plan_checks.extend(crate::speech_notes::check(
        project,
        &edit,
        &segs,
        &layers,
        !job.audio_only,
    )?);
    let mut report = RenderReport {
        output: output.display().to_string(),
        srt: srt_path.as_ref().map(|p| p.display().to_string()),
        target: job.target.clone(),
        width: size.0,
        height: size.1,
        fps,
        quality: job.quality.clone(),
        captions_burned: burn,
        planned_duration: planned,
        segments: segs.len(),
        layers: layers.pictures.len() + layers.sounds.len(),
        still_windows: [still_windows(&layers), crate::piece::freeze_windows(&segs)].concat(),
        black_windows: black_windows(&segs, &layers),
        seconds_taken: 0.0,
        dry_run: job.dry_run,
        ffmpeg_args: args.clone(),
        plan_checks,
        warnings: [graphics.warnings(), room_warnings].concat(),
        loudness: None,
        stretches: None,
        graph: plan.graph.clone(),
    };
    if job.dry_run {
        return Ok(report);
    }
    fs::create_dir_all(&renders)?;
    if let Some(parent) = output.parent() {
        fs::create_dir_all(parent)?;
    }

    if burn {
        // libass finds the brand font in its own folder, kept to that one file.
        if let Some(file) = &lettering.file {
            let fonts = renders.join("fonts");
            if fonts.is_dir() {
                fs::remove_dir_all(&fonts)?;
            }
            fs::create_dir_all(&fonts)?;
            fs::copy(file, fonts.join(file.file_name().unwrap_or_default()))?;
        }
    }
    if let Some(p) = &srt_path {
        fs::write(p, captions::to_srt(&cues))?;
    }
    // Two-pass loudness normalization, for previews too (so a preview
    // plays the export's mix): measure first, then correct exactly.
    let speech = crate::duck::speech(project, &edit, &segs)?;
    let measure = || {
        progress("Measuring loudness ...");
        measured_mix(
            ffmpeg,
            project,
            &segs,
            &layers,
            &renders,
            job.sound,
            target_lufs(job.audio_only),
            &speech,
            &job.work_name,
            progress,
        )
    };
    let saying = format!("Rendering {} {}", job.quality, job.target);
    let started = Instant::now();
    let mut made = None;
    if job.in_stretches {
        let burned = burn.then_some(crate::stretches::Burned {
            cues: &burned,
            settings: &edit.captions,
            lettering: &lettering,
        });
        crate::stretches::prepare(project)?;
        let stretches =
            crate::stretches::plan(tools, project, &segs, &layers, &spec, burned.as_ref())?;
        made =
            crate::stretches::make(ffmpeg, &renders, &stretches, fps, &saying, progress, || {
                let measured = measure()?;
                let sound = build_plan(
                    project,
                    &segs,
                    &layers,
                    &GraphSpec {
                        loudnorm: measured.filter.clone(),
                        only: Some(Only::Sound),
                        ..spec
                    },
                )?;
                let sound = crate::stretches::sound(ffmpeg, project, &renders, &sound)?;
                Ok((measured, sound))
            })?;
        if let Some((count, (_, sound))) = &made {
            crate::stretches::join(ffmpeg, &renders, &stretches, sound, fps, &output)?;
            crate::stretches::tidy(project, &stretches, sound);
            report.stretches = Some(*count);
        }
    }
    let measured = match made {
        Some((_, (measured, _))) => measured,
        None => {
            let measured = measure()?;
            spec.loudnorm = measured.filter.clone();
            plan = build_plan(project, &segs, &layers, &spec)?;
            fs::write(&graph_file, &plan.graph)?;
            if burn {
                let cues = captions::on_frames(&burned, 0..i64::MAX, fps);
                fs::write(
                    renders.join(&ass_name),
                    captions::to_ass_with(&cues, size.0, size.1, &edit.captions, &lettering),
                )?;
            }
            progress(&format!(
                "{saying} ({} segments, {planned:.1} s)...",
                segs.len()
            ));
            // FFmpeg runs inside renders/ so the subtitles filter can use a plain file name.
            run_ffmpeg_progress(
                command(ffmpeg)
                    .current_dir(&renders)
                    .args(FFMPEG_PROGRESS)
                    .args(&args),
                "ffmpeg (render)",
                planned,
                "Rendering",
                progress,
            )?;
            measured
        }
    };
    if let Some(check) = measured.report.as_ref().and_then(speech_loudness_check) {
        report.plan_checks.push(check);
    }
    report.loudness = measured.report;
    report.seconds_taken = round3(started.elapsed().as_secs_f64());

    let record = json!({
        "engine_version": ENGINE_VERSION,
        "ffmpeg_version": version_line(ffmpeg, "-version"),
        "edit_applied": edit.applied,
        "timeline": segs,
        "report": report,
    });
    write_json(&output.with_extension("render.json"), &record)?;
    Ok(report)
}

fn prepare_sound(
    tools: &Tools,
    project: &Project,
    edit: &Edit,
    segs: &[TimelineSegment],
    layers: &mut Layers,
    dry_run: bool,
    progress: &dyn Fn(&str),
) -> Result<Vec<String>> {
    // Cleaned-up sound, or one channel of it (voice.rs), made now if it
    // wasn't before: for the main video's clips and for clips placed on
    // sound tracks, which then play it instead of their own.
    let clips: Vec<String> = segs
        .iter()
        .map(|s| s.media_id.clone())
        .chain(layers.sounds.iter().map(|l| l.media_id.clone()))
        .collect();
    for id in clips {
        if let Some(t) = crate::voice::treatment(edit, &id) {
            if layers.voices.contains_key(&id) {
                continue;
            }
            let item = project.media(&id)?;
            let path = if dry_run {
                crate::voice::clean_path(project, item, &t)
            } else {
                crate::voice::ensure(tools, project, &t, progress)?
            };
            layers.voices.insert(id, path);
        }
    }
    let voices = layers.voices.clone();
    for l in &mut layers.sounds {
        if let Some(path) = voices.get(&l.media_id) {
            l.path = path.clone();
        }
    }
    // Room tone for the clips with a hole in their room (room_tone.rs): a
    // gap after one of their pieces, a freeze frame or a silenced stretch.
    // A dry run makes none. One that can't be made leaves its holes silent.
    let mut warnings = Vec::new();
    if !edit.audio.room_tone_off && !dry_run {
        let mut holes: Vec<String> = segs
            .iter()
            .enumerate()
            .filter(|(i, s)| {
                s.freeze
                    || layers.sound_off.get(*i).is_some_and(|o| !o.is_empty())
                    || (i + 1 < segs.len() && crate::edit::gap_before(segs, i + 1) > 1e-6)
                    || (*i == 0 && crate::edit::gap_before(segs, 0) > 1e-6)
            })
            .map(|(_, s)| s.media_id.clone())
            .collect();
        holes.sort();
        holes.dedup();
        for id in holes {
            let item = project.media(&id)?;
            if !item.info.has_audio {
                continue;
            }
            let source = layers
                .voices
                .get(&id)
                .cloned()
                .unwrap_or_else(|| project.media_path(item));
            let key = crate::voice::treatment(edit, &id)
                .map_or_else(|| "recorded".to_string(), |t| crate::voice::key(&t));
            match crate::room_tone::ensure(tools, project, &id, &source, &key, progress) {
                Ok(Some(room)) => {
                    layers.rooms.insert(id, room);
                }
                Ok(None) => {}
                Err(e) => warnings.push(format!(
                    "the room tone of {} couldn't be made, so its gaps are silent: {e}",
                    item.path
                )),
            }
        }
    }
    Ok(warnings)
}

/// The mix of the edit as an export would level it, measured without
/// rendering a file: for the live preview, which plays at the export's
/// loudness with the same room tone, and for agents. Each mix is measured
/// once: the result is kept in `cache/mix/` by what goes into it.
#[derive(Debug, Clone, Serialize)]
pub struct MixReport {
    /// How an export (with a picture) would level it; None when there's no
    /// sound to measure.
    pub loudness: Option<LoudnessReport>,
    /// The gain an export applies, dB (`target_lufs - measured_lufs`): what
    /// the preview adds to play at the export's level.
    pub gain_db: Option<f64>,
    /// Each clip's room tone file, for the clips with a hole to fill.
    pub room_tones: std::collections::BTreeMap<String, String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

/// Changes when what is measured or kept changes, so old results aren't reused.
const MIX_VERSION: u32 = 2;

pub fn measure_mix(tools: &Tools, project: &Project, progress: &dyn Fn(&str)) -> Result<MixReport> {
    let ffmpeg = tools.ffmpeg()?;
    let edit = project.edit()?;
    let fps = choose_fps(project, &edit);
    let segs = snap(&timeline(&edit), fps, |id| {
        project.media(id).ok().map(|m| m.info.duration)
    });
    let mut report = MixReport {
        loudness: None,
        gain_db: None,
        room_tones: Default::default(),
        warnings: Vec::new(),
    };
    if segs.is_empty() {
        return Ok(report);
    }
    let mut layers = layers(project, &edit, &segs, fps, &Default::default())?;
    report.warnings = prepare_sound(tools, project, &edit, &segs, &mut layers, false, progress)?;
    report.room_tones = layers
        .rooms
        .iter()
        .map(|(id, path)| (id.clone(), path.display().to_string()))
        .collect();
    let speech = crate::duck::speech(project, &edit, &segs)?;
    let renders = project.dir.join("renders");
    fs::create_dir_all(&renders)?;
    let loudness = measured_mix(
        ffmpeg,
        project,
        &segs,
        &layers,
        &renders,
        Sound::default(),
        TARGET_LUFS,
        &speech,
        "mix",
        progress,
    )?
    .report;
    report.gain_db = loudness
        .as_ref()
        .map(|l| round3(l.target_lufs - l.measured_lufs));
    report.loudness = loudness;
    Ok(report)
}

/// A name safe for a file: letters, digits, '-' and '_'.
pub(crate) fn sanitize(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let s = s.trim_matches('-').to_string();
    if s.is_empty() {
        "video".into()
    } else {
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seg(start: f64, end: f64) -> TimelineSegment {
        TimelineSegment {
            media_id: "m1".into(),
            src_start: start,
            src_end: end,
            out_start: 0.0,
            out_end: 0.0,
            speed: 1.0,
            freeze: false,
        }
    }

    #[test]
    fn speech_far_from_the_whole_mix_is_a_warning() {
        let report = |speech| LoudnessReport {
            target_lufs: TARGET_LUFS,
            measured_lufs: -12.0,
            measured_true_peak_dbtp: -3.0,
            measured_range_lu: 6.0,
            speech_lufs: speech,
            plain_gain: true,
            flags: Vec::new(),
        };
        assert!(speech_loudness_check(&report(None)).is_none());
        let close = speech_loudness_check(&report(Some(-13.5))).unwrap();
        assert!(close.passed && close.severity == "warning");
        // A loud intro: the speech is 4 LU under the mix, so it lands near -18.
        let loud = speech_loudness_check(&report(Some(-16.0))).unwrap();
        assert!(!loud.passed && loud.severity == "warning");
        assert!(loud.detail.contains("about -18.0 LUFS"), "{}", loud.detail);
        assert!(loud.detail.contains("something is loud"), "{}", loud.detail);
    }

    #[test]
    fn volume_changes_inside_a_piece_ease_instead_of_switching() {
        assert_eq!(envelope(None, &[]), "");
        // A split from -6 dB eases from half the volume, over 50 ms.
        let split = envelope(Some(-6.0206), &[]);
        assert!(
            split.contains("(0.500000+0.500000*min(t/0.05,1))"),
            "{split}"
        );
        // A silenced stretch fades out and back in inside its own times.
        let off = envelope(None, &[(0.2, 0.4)]);
        assert!(
            off.contains("clip(max((0.2150-t)/0.0150,(t-0.3850)/0.0150),0,1)"),
            "{off}"
        );
        // A very short one fades for half its length each way.
        assert!(envelope(None, &[(1.0, 1.01)]).contains("/0.0050"));
        assert!(off.starts_with(",aeval='val(ch)*") && off.ends_with("':c=same"));
    }

    #[test]
    fn snapping_aligns_to_frames_and_recomputes_output_times() {
        let snapped = snap(
            &[seg(0.0, 1.01), seg(2.0, 2.01), seg(3.02, 4.0)],
            30,
            |_| None,
        );
        assert_eq!(snapped.len(), 2);
        assert_eq!(snapped[0].src_end, 1.0);
        assert!((snapped[1].src_start - 3.033).abs() < 1e-9);
        assert_eq!(snapped[1].out_start, 1.0);
    }

    #[test]
    fn a_piece_never_ends_past_its_files_last_whole_frame() {
        // 5.02 s at 30 fps: rounding the end would give 5.033, past the file.
        let snapped = snap(&[seg(1.0, 5.02)], 30, |_| Some(5.02));
        assert_eq!(snapped[0].src_end, 5.0);
        assert_eq!(snapped[0].out_end, 4.0);
        let mut slow = seg(1.0, 5.02);
        slow.speed = 0.5;
        let snapped = snap(&[slow], 30, |_| Some(5.02));
        assert!(snapped[0].src_end <= 5.0, "{:?}", snapped[0]);
        assert_eq!(last_frame_end(5.0, 30), 5.0);
    }

    #[test]
    fn a_hidden_main_video_is_allowed_to_be_black_all_the_way() {
        let segs = snap(&[seg(0.0, 2.0), seg(3.0, 5.0)], 30, |_| None);
        let hidden = Layers {
            main_hidden: true,
            ..Layers::default()
        };
        assert_eq!(black_windows(&segs, &hidden), vec![(0.0, 4.0)]);
        assert!(black_windows(&segs, &Layers::default()).is_empty());
    }

    #[test]
    fn transitions_shrink_to_fit_and_dissolve_only_with_footage_to_spare() {
        use crate::model::{SourcePoint, Transition};
        let piece = |m: &str, a: f64, b: f64, out: f64| TimelineSegment {
            media_id: m.into(),
            src_start: a,
            src_end: b,
            out_start: out,
            out_end: out + b - a,
            speed: 1.0,
            freeze: false,
        };
        // m1 3.9–4.5 then m2 0.5–1.1: 0.6 s pieces with 0.5 s to spare.
        let segs = [piece("m1", 3.9, 4.5, 0.0), piece("m2", 0.5, 1.1, 0.6)];
        let mut edit = Edit::default();
        let mut add = |kind: &str, duration: f64| {
            edit.transitions = vec![Transition {
                at: SourcePoint {
                    media_id: "m2".into(),
                    time: 0.5,
                },
                kind: kind.into(),
                duration,
            }];
            joins(&edit, &segs, 30, |_| Some(5.0))
        };
        // Two seconds asked: shortened to 0.3 s each side, which fits.
        assert_eq!(add("dissolve", 2.0), vec![Join::Cut, Join::Dissolve(0.6)]);
        assert_eq!(add("dip", 0.4), vec![Join::Cut, Join::Dip(0.4)]);
        // No footage past the end of m1: the dissolve dips instead.
        let tight = joins(
            &edit,
            &[piece("m1", 4.4, 5.0, 0.0), segs[1].clone()],
            30,
            |_| Some(5.0),
        );
        assert!(matches!(tight[1], Join::Dip(_)), "{tight:?}");
        // The same footage carrying on (a split) is continuous.
        let split = [piece("m1", 0.0, 1.0, 0.0), piece("m1", 1.0, 2.0, 1.0)];
        assert_eq!(
            joins(&Edit::default(), &split, 30, |_| None),
            vec![Join::Cut, Join::Continuous]
        );
    }

    /// The filter graphs for a few edits, as text (with each input's options).
    fn plans() -> Vec<String> {
        use crate::model::{default_targets, MediaItem};
        use crate::project::ProjectFile;
        let item = |id: &str, kind: MediaKind, has_audio: bool| MediaItem {
            id: id.into(),
            path: format!("{id}.mp4"),
            fingerprint: String::new(),
            kind,
            starts_left_out: false,
            info: crate::probe::MediaInfo {
                duration: 20.0,
                has_video: kind != MediaKind::Audio,
                has_audio,
                fps: Some(30.0),
                ..Default::default()
            },
        };
        let project = Project {
            root: PathBuf::from("r"),
            dir: PathBuf::from("r/.denkocut"),
            file: ProjectFile {
                format_version: 2,
                name: "t".into(),
                engine_version: String::new(),
                created: String::new(),
                media: vec![
                    item("m1", MediaKind::Video, true),
                    item("m2", MediaKind::Video, false),
                ],
                targets: default_targets(),
                current_version: None,
                default_crossfade_frames: None,
                agents_see_stills: false,
            },
        };
        let piece = |m: &str, a: f64, b: f64, out: f64, speed: f64| TimelineSegment {
            media_id: m.into(),
            src_start: a,
            src_end: b,
            out_start: out,
            out_end: out + (b - a) / speed,
            speed,
            freeze: false,
        };
        let segs = vec![
            piece("m1", 0.0, 2.0, 0.0, 1.0),
            piece("m1", 3.0, 5.0, 2.0, 1.0),
            piece("m1", 5.0, 6.0, 4.0, 0.5),
            piece("m2", 1.0, 3.0, 6.0, 1.0),
        ];
        let layer = |kind: MediaKind, start: f64, speed: f64| Layer {
            path: PathBuf::from("x.mp4"),
            media_id: "m3".into(),
            kind,
            src_in: 0.5,
            out_start: start,
            out_end: start + 1.5,
            skip: 0.0,
            gain_db: -18.0,
            fade_in: 0.0,
            fade_out: 0.0,
            duck_db: 0.0,
            speed,
            effects: Default::default(),
            to709: String::new(),
            hdr: None,
        };
        let full = Layers {
            pictures: vec![
                layer(MediaKind::Image, 1.0, 1.0),
                layer(MediaKind::Video, 3.0, 2.0),
            ],
            sounds: vec![
                Layer {
                    fade_in: 0.5,
                    fade_out: 0.4,
                    ..layer(MediaKind::Audio, 0.5, 1.0)
                },
                layer(MediaKind::Audio, 4.0, 1.5),
            ],
            main_hidden: true,
            main_muted: true,
            joins: vec![
                Join::Cut,
                Join::Dip(0.4),
                Join::Continuous,
                Join::Dissolve(0.6),
            ],
            picture_off: vec![vec![(0.5, 1.0)], vec![], vec![], vec![]],
            sound_off: vec![vec![], vec![(0.2, 0.4)], vec![], vec![]],
            ..Layers::default()
        };
        let plain = Layers {
            joins: vec![Join::Cut, Join::Cut, Join::Continuous, Join::Dip(0.4)],
            ..Layers::default()
        };
        let spec = |audio_only: bool, ass: Option<&'static str>, fit: &'static str| GraphSpec {
            size: (960, 540),
            fit,
            fps: 30,
            ass_file: ass,
            fonts_dir: false,
            loudnorm: loudnorm_single(TARGET_LUFS),
            only: audio_only.then_some(Only::Sound),
            sound: Sound::default(),
            taps: None,
        };
        let mut out = Vec::new();
        for (layers, spec) in [
            (&full, spec(false, Some("captions-16x9-preview.ass"), "fit")),
            (&full, spec(true, None, "fit")),
            (&plain, spec(false, None, "fill")),
            (&plain, spec(true, None, "fill")),
            (
                &plain,
                GraphSpec {
                    sound: Sound {
                        sample_rate: 44100,
                        channels: 1,
                    },
                    ..spec(false, None, "fill")
                },
            ),
        ] {
            let plan = build_plan(&project, &segs, layers, &spec).unwrap();
            let inputs: Vec<String> = plan
                .inputs
                .iter()
                .map(|i| format!("{:?} {}", i.options, i.path.display()))
                .collect();
            out.push(format!("{}\n{}", inputs.join("\n"), plan.graph));
        }
        out
    }

    /// Where each part appears in a graph, failing if one is missing.
    fn positions(graph: &str, parts: &[&str]) -> Vec<usize> {
        parts
            .iter()
            .map(|p| {
                graph.find(p).unwrap_or_else(|| {
                    panic!(
                        "no {p} in
{graph}"
                    )
                })
            })
            .collect()
    }

    #[test]
    fn the_filter_graph_builds_every_part_in_order() {
        let plans = plans();
        // Dissolve, dip, speed, blanked picture, overlays, sound and captions.
        let at = positions(
            &plans[0],
            &[
                "split=3[v0_0][v0_1][v0_2]",
                "fade=t=out:st=1.800:d=0.200",
                "setpts=(PTS-STARTPTS)/0.500000,fps=30",
                "concat=n=4:v=0:a=1[acat]",
                "xfade=transition=fade:duration=0.6000",
                "[vcat]drawbox=x=0:y=0:w=iw:h=ih:color=black:t=fill[vhid]",
                "overlay=eof_action=pass",
                "subtitles=filename=captions-16x9-preview.ass,setparams=color_primaries=bt709:color_trc=bt709[vout]",
                "[acat]volume=0[amut]",
                "afade=t=in:st=0:d=0.500,afade=t=out:st=1.100:d=0.400,volume=-18.00dB",
                "amix=inputs=3",
                "aresample=48000[aout]",
            ],
        );
        assert!(at.windows(2).all(|w| w[0] < w[1]), "{at:?}");
        // The sound-only graph (for measuring loudness) has no pictures.
        assert!(!plans[1].contains(":v:0") && !plans[1].contains("[vout]"));
        assert!(plans[1].contains("[aout]"));
        // Plain cuts concatenate picture and sound together.
        positions(
            &plans[2],
            &[
                "concat=n=4:v=1:a=1[vcat][acat]",
                "[vcat]setparams=color_primaries=bt709:color_trc=bt709[vout]",
            ],
        );
        assert!(plans[2].contains("crop=960:540"), "fill crops");
        // Mono is folded down before the loudness filter, so it still reaches
        // the target, and the sound ends at the sample rate asked for.
        positions(
            &plans[4],
            &[
                "pan=mono|c0=0.5*c0+0.5*c1,loudnorm=",
                ":dual_mono=true,aresample=44100[aout]",
            ],
        );
        assert!(!plans[0].contains("pan=mono"), "stereo stays stereo");
    }

    #[test]
    fn sanitize_names() {
        assert_eq!(sanitize("My Clips (v2)"), "My-Clips--v2");
        assert_eq!(sanitize("..."), "video");
    }
}

#[cfg(test)]
mod loudness_tests {
    use super::parse_loudnorm_json;

    #[test]
    fn reads_loudnorm_measurement() {
        let log = "[Parsed_loudnorm_0 @ 0x1] \n{\n\t\"input_i\" : \"-27.61\",\n\t\"input_tp\" : \"-4.47\",\n\t\"input_lra\" : \"18.06\",\n\t\"input_thresh\" : \"-39.20\",\n\t\"output_i\" : \"-16.58\",\n\t\"target_offset\" : \"0.58\"\n}\n";
        let m = parse_loudnorm_json(log).unwrap();
        assert_eq!(m.0, "-27.61");
        assert_eq!(m.4, "0.58");
        assert!(parse_loudnorm_json("{\"input_i\" : \"-inf\"}").is_none());
    }
}

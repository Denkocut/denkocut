//! A preview is kept in stretches, so a change renders only those it touches.
//! Nothing in one is timed from the start of the video: a cut moves the
//! stretches after it without changing them.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::SystemTime;

use serde::Serialize;

use crate::captions::{self, Cue, Lettering};
use crate::error::Result;
use crate::model::{CaptionSettings, MediaKind, TimelineSegment, TransformValues};
use crate::project::Project;
use crate::render::{
    build_plan, fingerprint, join_at, stamp, GraphSpec, Join, Layer, Layers, Only, Plan,
    REC709_TAGS,
};
use crate::tools::Tools;
use crate::util::{command, run, temp_beside};

/// Seconds of the clip, so a cut earlier in a piece moves no division.
const EVERY: i64 = 6;
/// Seconds from a piece's ends.
const LEAST: i64 = 1;
/// About half an hour of previews.
const KEPT: usize = 400;
/// Each takes about three cores and, for 4K, a gigabyte of memory.
const AT_ONCE: usize = 4;
/// FFmpeg seeks exactly in these.
const SEEKABLE: [&str; 5] = ["mp4", "mov", "m4v", "mkv", "webm"];

/// No B-frames, so stretches join without encoding again.
const PICTURE: [&str; 10] = [
    "-c:v", "libx264", "-preset", "veryfast", "-crf", "28", "-pix_fmt", "yuv420p", "-bf", "0",
];
/// `fast` takes a third of the time, and the sound is encoded whole.
const SOUND: [&str; 6] = ["-c:a", "aac", "-aac_coder", "fast", "-b:a", "128k"];

#[derive(Debug, Clone, Copy, Serialize)]
pub struct Count {
    pub total: usize,
    pub rendered: usize,
}

pub(crate) struct Stretch {
    file: PathBuf,
    plan: Plan,
    captions: Option<String>,
    frames: i64,
}

/// In frames of the finished video, counted from the piece's own start.
#[derive(Clone, Copy)]
struct Part {
    piece: usize,
    from: i64,
    to: i64,
}

pub(crate) struct Burned<'a> {
    pub cues: &'a [Cue],
    pub settings: &'a CaptionSettings,
    pub lettering: &'a Lettering,
}

fn frame(t: f64, fps: u32) -> i64 {
    (t * fps as f64).round() as i64
}

pub(crate) fn plan(
    tools: &Tools,
    project: &Project,
    segs: &[TimelineSegment],
    layers: &Layers,
    spec: &GraphSpec,
    burned: Option<&Burned>,
) -> Result<Vec<Stretch>> {
    let starts = picture_starts(tools, project, segs)?;
    let font = burned
        .and_then(|b| b.lettering.file.as_ref())
        .map(|f| stamp(f));
    let mut out = Vec::new();
    let mut from = 0;
    for parts in divide(segs, layers, spec.fps) {
        let (segs, mut layers, frames) = slice(project, segs, layers, spec.fps, &parts, from);
        layers.starts = starts.clone();
        crate::lut::attach(project, &segs, &mut layers, spec.fit, spec.size, true)?;
        crate::graphics::attach(project, &mut layers, spec.size, true)?;
        let captions = burned.and_then(|b| {
            let cues = captions::on_frames(b.cues, from..from + frames, spec.fps);
            let (w, h) = spec.size;
            (!cues.is_empty()).then(|| captions::to_ass_with(&cues, w, h, b.settings, b.lettering))
        });
        let plan = build_plan(
            project,
            &segs,
            &layers,
            &GraphSpec {
                ass_file: captions.as_ref().map(|_| CAPTIONS),
                loudnorm: String::new(),
                only: Some(Only::Picture),
                taps: None,
                ..*spec
            },
        )?;
        let key = fingerprint(&format!(
            "{PICTURE:?} {frames} {font:?}\n{}\n{captions:?}",
            plan.recipe()
        ));
        out.push(Stretch {
            file: folder(project).join(format!("{key}.mp4")),
            plan,
            captions,
            frames,
        });
        from += frames;
    }
    Ok(out)
}

/// Stands in for a stretch's caption file until it's written.
const CAPTIONS: &str = "stretch-captions";

fn folder(project: &Project) -> PathBuf {
    project.dir.join("cache").join("stretches")
}

fn picture_starts(
    tools: &Tools,
    project: &Project,
    segs: &[TimelineSegment],
) -> Result<HashMap<String, f64>> {
    let mut out = HashMap::new();
    for s in segs {
        if out.contains_key(&s.media_id) {
            continue;
        }
        let path = project.media_path(project.media(&s.media_id)?);
        if seekable(&path) {
            if let Some(start) = crate::probe::picture_start(tools, &path)? {
                out.insert(s.media_id.clone(), start);
            }
        }
    }
    Ok(out)
}

fn seekable(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| SEEKABLE.iter().any(|x| e.eq_ignore_ascii_case(x)))
}

/// Seconds of a piece a transition at its edge takes.
fn half(join: Join) -> f64 {
    match join {
        Join::Dip(d) | Join::DipWhite(d) => d / 2.0,
        _ => crate::join::xfade(join).map_or(0.0, |(_, d)| d / 2.0),
    }
}

fn divide(segs: &[TimelineSegment], layers: &Layers, fps: u32) -> Vec<Vec<Part>> {
    let every = EVERY * i64::from(fps);
    let least = LEAST * i64::from(fps);
    let mut out: Vec<Vec<Part>> = Vec::new();
    let mut last: Option<(&str, i64)> = None;
    for (i, s) in segs.iter().enumerate() {
        let length = frame(s.out_end, fps) - frame(s.out_start, fps);
        let start = frame(s.src_start, fps);
        let mut cuts = vec![0];
        if plain(s, layers, i) {
            let edge = |j: usize| least.max(frame(half(join_at(layers, j)), fps));
            let mut at = (start / every + 1) * every - start;
            while at < length - edge(i + 1) {
                if at > edge(i) {
                    cuts.push(at);
                }
                at += every;
            }
        }
        cuts.push(length);
        for pair in cuts.windows(2) {
            let part = Part {
                piece: i,
                from: pair[0],
                to: pair[1],
            };
            let place = (s.media_id.as_str(), (start + part.from) / every);
            // A dissolve, wipe or push needs the pieces on both sides.
            let joined = part.from == 0 && crate::join::xfade(join_at(layers, i)).is_some();
            match out.last_mut() {
                Some(stretch) if joined || last == Some(place) => stretch.push(part),
                _ => out.push(vec![part]),
            }
            last = Some(place);
        }
    }
    out
}

/// Each of its frames is the next of the clip, so it can be divided anywhere.
fn plain(s: &TimelineSegment, layers: &Layers, i: usize) -> bool {
    let playback = layers.effects.get(i).map(|fx| &fx.playback);
    !s.freeze
        && (s.speed - 1.0).abs() < 1e-9
        && playback.is_none_or(|p| !p.reverse && p.ramp_to.is_none())
}

/// Timed from its own first frame. Also returns its length in frames.
fn slice(
    project: &Project,
    segs: &[TimelineSegment],
    layers: &Layers,
    fps: u32,
    parts: &[Part],
    from: i64,
) -> (Vec<TimelineSegment>, Layers, i64) {
    let seconds = |frames: i64| frames as f64 / fps as f64;
    let mut own = Vec::new();
    let mut out = Layers {
        main_hidden: layers.main_hidden,
        reframed: layers.reframed.clone(),
        ..Layers::default()
    };
    let mut end = from;
    for (k, p) in parts.iter().enumerate() {
        let (i, s) = (p.piece, &segs[p.piece]);
        let first = frame(s.out_start, fps);
        let whole = p.from == 0 && p.to == frame(s.out_end, fps) - first;
        let start = frame(s.src_start, fps);
        // By the clip's frames, so a cut at its start leaves the rest alone.
        let (src_start, src_end) = if whole {
            (s.src_start, s.src_end)
        } else {
            (seconds(start + p.from), seconds(start + p.to))
        };
        end = first + p.to;
        own.push(TimelineSegment {
            media_id: s.media_id.clone(),
            src_start,
            src_end,
            out_start: seconds(first + p.from - from),
            out_end: seconds(end - from),
            speed: s.speed,
            freeze: s.freeze,
        });
        let join = |at_edge: bool, j: usize| match join_at(layers, j) {
            dip @ (Join::Dip(_) | Join::DipWhite(_)) if at_edge => dip,
            across if at_edge && k > 0 && crate::join::xfade(across).is_some() => across,
            _ => Join::Cut,
        };
        out.joins.push(join(p.from == 0, i));
        let before = seconds(p.from);
        let mut fx = layers.effects.get(i).cloned().unwrap_or_default();
        for key in &mut fx.keys {
            key.0 -= before;
        }
        let mut aside = layers.blurred.get(i).copied().unwrap_or(false);
        if aside {
            fx.keys = around(fx.keys, seconds(p.to - p.from));
            aside = fx.keys.iter().any(|(_, v)| !in_place(v));
            if !aside {
                fx.keys.clear();
            }
        }
        out.effects.push(fx);
        out.picture_off.push(
            layers
                .picture_off
                .get(i)
                .map(Vec::as_slice)
                .unwrap_or(&[])
                .iter()
                .map(|(x, y)| (x.max(before) - before, y.min(seconds(p.to)) - before))
                .filter(|(x, y)| y > x)
                .collect(),
        );
        out.faces.push(layers.faces.get(i).copied().flatten());
        out.blurred.push(aside);
        if k + 1 == parts.len() {
            let at_edge = p.to == frame(s.out_end, fps) - first;
            let after = match join_at(layers, i + 1) {
                dip @ (Join::Dip(_) | Join::DipWhite(_)) if at_edge => dip,
                _ => Join::Cut,
            };
            out.joins.push(after);
        }
    }
    for (k, l) in layers.pictures.iter().enumerate() {
        let (a, b) = (frame(l.out_start, fps), frame(l.out_end, fps).min(end));
        if a >= end || b <= from {
            continue;
        }
        let over = seconds((from - a).max(0)).floor();
        out.pictures.push(Layer {
            out_start: seconds(a - from),
            out_end: seconds(b - from),
            skip: if skips(project, l) { over } else { 0.0 },
            ..l.clone()
        });
        if let Some(blend) = layers.blends.get(k) {
            out.blends
                .push(blend.clone().map(|b| crate::graphics::Blend {
                    out_start: seconds(a - from),
                    ..b
                }));
            out.under
                .push(layers.under.get(k).cloned().unwrap_or_default());
        }
    }
    (own, out, end - from)
}

/// The keyframes that decide what's on screen from 0 to `length` seconds.
fn around(keys: Vec<(f64, TransformValues)>, length: f64) -> Vec<(f64, TransformValues)> {
    let first = keys.iter().rposition(|k| k.0 <= 0.0).unwrap_or(0);
    let last = keys.iter().position(|k| k.0 >= length);
    let count = last.map_or(keys.len(), |l| l + 1) - first;
    keys.into_iter().skip(first).take(count).collect()
}

/// Footage making room for a graphic only moves and shrinks.
fn in_place(v: &TransformValues) -> bool {
    v.x == Some(0.0) && v.y == Some(0.0) && v.scale == Some(100.0)
}

/// Reading from the middle needs evenly spaced frames.
fn skips(project: &Project, l: &Layer) -> bool {
    let playback = &l.effects.playback;
    let steady = l.media_id.is_empty()
        || project
            .media(&l.media_id)
            .is_ok_and(|m| !m.info.variable_frame_rate);
    l.kind == MediaKind::Image
        || (steady && seekable(&l.path) && !playback.reverse && !playback.smooth)
}

/// `None` when a stretch came out the wrong length, as a file with a damaged
/// index can make it: the preview is then rendered whole.
pub(crate) fn make<T>(
    ffmpeg: &Path,
    renders: &Path,
    stretches: &[Stretch],
    fps: u32,
    saying: &str,
    progress: &dyn Fn(&str),
    sound: impl FnOnce() -> Result<T>,
) -> Result<Option<(Count, T)>> {
    let mut missing: Vec<&Stretch> = Vec::new();
    for s in stretches {
        if !s.file.is_file() && !missing.iter().any(|m| m.file == s.file) {
            missing.push(s);
        }
    }
    progress(&format!(
        "{saying} ({} of {} stretches changed)...",
        missing.len(),
        stretches.len()
    ));
    let total: i64 = missing.iter().map(|s| s.frames).sum();
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    let at_once = (cores / 3).clamp(1, AT_ONCE);
    let (next, stop) = (AtomicUsize::new(0), AtomicBool::new(false));
    let (tell, told) = mpsc::channel::<Result<(i64, i64)>>();
    let (sound, right) = std::thread::scope(|scope| -> Result<(T, bool)> {
        for _ in 0..at_once.min(missing.len()) {
            let tell = tell.clone();
            let (missing, next, stop) = (&missing, &next, &stop);
            scope.spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    let Some(s) = missing.get(next.fetch_add(1, Ordering::Relaxed)) else {
                        break;
                    };
                    let made = render_one(ffmpeg, renders, s, fps).map(|n| (n, s.frames));
                    if !matches!(made, Ok((n, want)) if n == want) {
                        stop.store(true, Ordering::Relaxed);
                    }
                    if tell.send(made).is_err() {
                        break;
                    }
                }
            });
        }
        drop(tell);
        let sound = sound().inspect_err(|_| stop.store(true, Ordering::Relaxed))?;
        let (mut done, mut right) = (0, true);
        for made in told {
            let (frames, want) = made?;
            right &= frames == want;
            done += want;
            progress(&format!("Rendering: {}%", done * 100 / total.max(1)));
        }
        Ok((sound, right))
    })?;
    let count = Count {
        total: stretches.len(),
        rendered: missing.len(),
    };
    Ok(right.then_some((count, sound)))
}

/// Returns the frames made. Only a stretch of the right length is kept.
fn render_one(ffmpeg: &Path, renders: &Path, s: &Stretch, fps: u32) -> Result<i64> {
    let graph_file = temp_beside(&renders.join("stretch"), "txt");
    let captions_file = temp_beside(&renders.join("stretch"), "ass");
    let part = temp_beside(&s.file, "mp4");
    let name = captions_file
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    fs::write(&graph_file, s.plan.graph.replace(CAPTIONS, &name))?;
    if let Some(captions) = &s.captions {
        fs::write(&captions_file, captions)?;
    }
    let mut cmd = command(ffmpeg);
    cmd.current_dir(renders).args([
        "-y",
        "-hide_banner",
        "-loglevel",
        "error",
        "-nostdin",
        "-nostats",
        "-progress",
        "pipe:1",
    ]);
    for input in &s.plan.inputs {
        cmd.args(&input.options).arg("-i").arg(&input.path);
    }
    cmd.arg("-/filter_complex")
        .arg(&graph_file)
        .args(["-map", "[vout]", "-r", &fps.to_string()])
        .args(["-frames:v", &s.frames.to_string()])
        .args(PICTURE)
        .args(REC709_TAGS)
        .arg(&part);
    let made = run(&mut cmd, "ffmpeg (preview)");
    let _ = fs::remove_file(&graph_file);
    let _ = fs::remove_file(&captions_file);
    let frames = made.map(|out| {
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .rev()
            .find_map(|l| l.strip_prefix("frame=")?.trim().parse().ok())
            .unwrap_or(0)
    });
    if matches!(frames, Ok(n) if n == s.frames) {
        keep(&part, &s.file)?;
    } else {
        let _ = fs::remove_file(&part);
    }
    frames
}

pub(crate) fn sound(
    ffmpeg: &Path,
    project: &Project,
    renders: &Path,
    plan: &Plan,
) -> Result<PathBuf> {
    let key = fingerprint(&format!("{SOUND:?}\n{}", plan.recipe()));
    let file = folder(project).join(format!("{key}.m4a"));
    if file.is_file() {
        return Ok(file);
    }
    let graph_file = temp_beside(&renders.join("stretch"), "txt");
    let part = temp_beside(&file, "m4a");
    fs::write(&graph_file, &plan.graph)?;
    let mut cmd = command(ffmpeg);
    cmd.current_dir(renders)
        .args(["-y", "-hide_banner", "-loglevel", "error", "-nostdin"]);
    for input in &plan.inputs {
        cmd.args(&input.options).arg("-i").arg(&input.path);
    }
    cmd.arg("-/filter_complex")
        .arg(&graph_file)
        .args(["-map", "[aout]"])
        .args(SOUND)
        .arg(&part);
    let made = run(&mut cmd, "ffmpeg (preview's sound)");
    let _ = fs::remove_file(&graph_file);
    if let Err(e) = made {
        let _ = fs::remove_file(&part);
        return Err(e);
    }
    keep(&part, &file)?;
    Ok(file)
}

/// Windows won't replace a file another preview is reading; it holds the same.
fn keep(part: &Path, file: &Path) -> Result<()> {
    if let Err(e) = fs::rename(part, file) {
        let _ = fs::remove_file(part);
        if !file.is_file() {
            return Err(e.into());
        }
    }
    Ok(())
}

pub(crate) fn join(
    ffmpeg: &Path,
    renders: &Path,
    stretches: &[Stretch],
    sound: &Path,
    fps: u32,
    output: &Path,
) -> Result<()> {
    let list_file = temp_beside(&renders.join("stretches"), "txt");
    let list: String = stretches
        .iter()
        .filter_map(|s| s.file.file_name())
        .map(|n| format!("file '../cache/stretches/{}'\n", n.to_string_lossy()))
        .collect();
    fs::write(&list_file, list)?;
    let frames: i64 = stretches.iter().map(|s| s.frames).sum();
    let mut cmd = command(ffmpeg);
    cmd.args(["-y", "-hide_banner", "-loglevel", "error", "-nostdin"])
        .args(["-f", "concat", "-safe", "0", "-i"])
        .arg(&list_file)
        .arg("-i")
        .arg(sound)
        .args(["-map", "0:v:0", "-map", "1:a:0", "-c", "copy"])
        .args(["-t", &format!("{:.6}", frames as f64 / fps as f64)])
        .args(["-movflags", "+faststart"])
        .arg(output);
    let made = run(&mut cmd, "ffmpeg (joining the preview)");
    let _ = fs::remove_file(&list_file);
    made.map(|_| ())
}

pub(crate) fn tidy(project: &Project, stretches: &[Stretch], sound: &Path) {
    let now = SystemTime::now();
    for path in stretches.iter().map(|s| s.file.as_path()).chain([sound]) {
        if let Ok(file) = fs::File::options().append(true).open(path) {
            let _ = file.set_modified(now);
        }
    }
    let Ok(entries) = fs::read_dir(folder(project)) else {
        return;
    };
    let mut files: Vec<(SystemTime, PathBuf)> = entries
        .flatten()
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    files.sort_by_key(|f| std::cmp::Reverse(f.0));
    for (_, path) in files.into_iter().skip(KEPT) {
        let _ = fs::remove_file(path);
    }
}

pub(crate) fn prepare(project: &Project) -> Result<()> {
    Ok(fs::create_dir_all(folder(project))?)
}

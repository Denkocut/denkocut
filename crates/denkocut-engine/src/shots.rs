// SPDX-License-Identifier: AGPL-3.0-only
//! Stills let an agent see a silent clip with no transcript, otherwise
//! invisible to it. They stay in `.denkocut/cache/shots/`; whether DenkoCut
//! sends them to an agent's AI service is the project's `agents_see_stills`.

use std::fs;
use std::path::PathBuf;

use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::error::{failed, invalid, Result};
use crate::model::{Edit, TimelineSegment};
use crate::piece::piece_effects;
use crate::project::Project;
use crate::render;
use crate::scopes::{shot_at, Shot};
use crate::tools::Tools;
use crate::util::{command, run, temp_beside, write_json};

/// How much the picture must change (0 to 1) to count as a new shot.
const SCENE: f64 = 0.3;
/// A scene change this close after another boundary is folded into it.
const MIN_SHOT: f64 = 0.4;
/// The long edge of a still, in pixels.
const STILL_EDGE: u32 = 512;
pub const MAX_STILLS: usize = 40;
pub const MAX_SHEET: usize = 24;
const CELL: (u32, u32) = (320, 180);
const SHEET_COLUMNS: usize = 6;
/// Changes when detection or stills change, so old caches aren't reused.
const RECIPE: &str = "shots-1";

/// `from`..`to` in seconds of the finished video; `media_from`..`media_to`
/// in its clip's footage (what `cut --media --from --to` takes).
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ShotRange {
    pub n: usize,
    pub from: f64,
    pub to: f64,
    pub media: String,
    pub media_from: f64,
    pub media_to: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Still {
    pub at: f64,
    pub shot: usize,
    pub media: String,
    pub media_time: f64,
    pub path: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Sheet {
    pub path: String,
    pub columns: usize,
    pub rows: usize,
    pub labelled: bool,
    pub cells: Vec<Cell>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Cell {
    /// 1 is the top left.
    pub cell: usize,
    pub at: f64,
    pub shot: usize,
    pub media: String,
    pub media_time: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct ShotsReport {
    pub shots: Vec<ShotRange>,
    pub stills: Vec<Still>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sheet: Option<Sheet>,
    /// Whether DenkoCut may send the stills to an agent's AI service.
    pub stills_allowed: bool,
}

pub fn shots(
    tools: &Tools,
    project: &Project,
    edit: &Edit,
    window: Option<(f64, f64)>,
    every: Option<f64>,
    sheet: bool,
    finished: Option<&str>,
) -> Result<ShotsReport> {
    // The finished frame comes from a preview render of that shape.
    let video = match finished {
        Some(target) => Some(finished_video(tools, project, target)?.0),
        None => None,
    };
    let (ranges, end) = shot_ranges(tools, project, edit)?;
    let times = still_times(&ranges, end, window, every, sheet)?;
    let mut stills = Vec::with_capacity(times.len());
    for (at, shot) in times {
        let frame = shot_at(project, edit, at, true);
        let path = match (&video, &frame) {
            (Some(video), _) => finished_still(tools, project, video, at)?,
            (None, Ok(frame)) => still(tools, project, frame)?,
            // A blanked picture has nothing to show.
            (None, Err(_)) => continue,
        };
        let (media, media_time) = frame.map_or((String::new(), 0.0), |f| (f.media_id, f.time));
        stills.push(Still {
            at: round3(at),
            shot,
            media,
            media_time: round3(media_time),
            path: path.display().to_string(),
        });
    }
    let sheet = if sheet && !stills.is_empty() {
        Some(make_sheet(tools, project, &stills)?)
    } else {
        None
    };
    Ok(ShotsReport {
        shots: ranges,
        stills: if sheet.is_some() { Vec::new() } else { stills },
        sheet,
        stills_allowed: project.file.agents_see_stills,
    })
}

fn shot_ranges(tools: &Tools, project: &Project, edit: &Edit) -> Result<(Vec<ShotRange>, f64)> {
    let segs = render::segments(project, edit);
    let reversed: Vec<bool> = segs
        .iter()
        .map(|s| piece_effects(edit, s).playback.reverse)
        .collect();
    let mut scenes = Vec::with_capacity(segs.len());
    for s in &segs {
        scenes.push(if s.freeze {
            Vec::new()
        } else {
            scene_changes(tools, project, &s.media_id)?
        });
    }
    let end = segs.last().map(|s| s.out_end).unwrap_or(0.0);
    Ok((split(&segs, &reversed, &scenes), end))
}

/// Rendered again when the history or the index (transcripts, faces) has
/// changed since. The levelling is None for silence or a render from before
/// it was kept.
pub(crate) fn finished_video(
    tools: &Tools,
    project: &Project,
    target: &str,
) -> Result<(PathBuf, Option<render::LoudnessReport>)> {
    project.target(target)?;
    let name = format!("shots-{target}-{}", project.current_version());
    let video = project.dir.join("renders").join(format!("{name}.mp4"));
    let sound = project.dir.join("renders").join(format!("{name}.json"));
    let modified = |p: &std::path::Path| fs::metadata(p).and_then(|m| m.modified()).ok();
    let mut changed = vec![modified(&project.dir.join("history.jsonl"))];
    if let Ok(entries) = fs::read_dir(project.dir.join("index")) {
        changed.extend(entries.flatten().map(|e| modified(&e.path())));
    }
    let edited = changed.into_iter().flatten().max();
    let fresh = matches!((modified(&video), edited), (Some(made), Some(edited)) if made >= edited);
    if !fresh {
        let opts = render::RenderOptions {
            target: target.to_string(),
            final_quality: false,
            high_quality: false,
            captions: render::CaptionsMode::Burn,
            output: Some(video.clone()),
            output_dir: None,
            dry_run: false,
        };
        let report = render::render(tools, project, &opts, &|_| {})?;
        write_json(&sound, &report.loudness)?;
    }
    let loudness = fs::read(&sound)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Option<render::LoudnessReport>>(&bytes).ok())
        .flatten();
    Ok((video, loudness))
}

/// Seconds between stills through a long shot, for the critic.
const REVIEW_EVERY: f64 = 8.0;

/// Just after every cut and change of picture, and every few seconds
/// through a long shot, at most `limit`, spread evenly.
pub(crate) fn review_stills(
    tools: &Tools,
    project: &Project,
    edit: &Edit,
    video: &PathBuf,
    limit: usize,
) -> Result<Vec<(f64, String, PathBuf)>> {
    let (ranges, _) = shot_ranges(tools, project, edit)?;
    let mut times: Vec<(f64, String)> = Vec::new();
    for r in &ranges {
        let label = if r.n == 1 {
            "the opening".to_string()
        } else {
            format!("start of shot {}", r.n)
        };
        times.push((r.from + (0.2f64).min((r.to - r.from) / 2.0), label));
        let mut t = r.from + REVIEW_EVERY;
        while t < r.to - 1.0 {
            times.push((t, format!("in shot {}", r.n)));
            t += REVIEW_EVERY;
        }
    }
    if times.len() > limit {
        let all = std::mem::take(&mut times);
        times = (0..limit)
            .map(|i| all[i * all.len() / limit].clone())
            .collect();
    }
    let mut stills = Vec::with_capacity(times.len());
    for (at, label) in times {
        let at = round3(at);
        stills.push((at, label, finished_still(tools, project, video, at)?));
    }
    Ok(stills)
}

fn finished_still(tools: &Tools, project: &Project, video: &PathBuf, at: f64) -> Result<PathBuf> {
    let made = fs::metadata(video)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos());
    let dir = project.dir.join("cache").join("shots");
    let path = dir.join(format!(
        "{}.jpg",
        key(&[
            &video.display().to_string(),
            &made.to_string(),
            &format!("{at:.3}"),
            &STILL_EDGE.to_string(),
        ])
    ));
    if path.is_file() {
        return Ok(path);
    }
    fs::create_dir_all(&dir)?;
    let part = temp_beside(&path, "part.jpg");
    // The last moment may fall past the last frame: step back and try again.
    for back in [0.0, 0.1, 0.5] {
        let mut cmd = command(tools.ffmpeg()?);
        cmd.args(["-y", "-hide_banner", "-loglevel", "error", "-nostdin"]);
        cmd.args(["-ss", &format!("{:.3}", (at - back).max(0.0))]);
        cmd.arg("-i").arg(video).args([
            "-frames:v",
            "1",
            "-vf",
            &format!("scale={STILL_EDGE}:{STILL_EDGE}:force_original_aspect_ratio=decrease"),
            "-q:v",
            "4",
            "-f",
            "image2",
        ]);
        cmd.arg(&part);
        run(&mut cmd, "ffmpeg (still)")?;
        if part.is_file() {
            fs::rename(&part, &path)?;
            return Ok(path);
        }
    }
    Err(failed(format!(
        "FFmpeg made no picture of {} at {at:.3} s",
        video.display()
    )))
}

/// Without labels when this FFmpeg can't draw text.
fn make_sheet(tools: &Tools, project: &Project, stills: &[Still]) -> Result<Sheet> {
    let columns = stills.len().min(SHEET_COLUMNS);
    let rows = stills.len().div_ceil(columns);
    let parts: Vec<String> = stills
        .iter()
        .map(|s| format!("{}@{:.3}", s.path, s.at))
        .collect();
    let refs: Vec<&str> = parts.iter().map(String::as_str).collect();
    let dir = project.dir.join("cache").join("shots");
    let path = dir.join(format!("sheet-{}.jpg", key(&refs)));
    let cells: Vec<Cell> = stills
        .iter()
        .enumerate()
        .map(|(i, s)| Cell {
            cell: i + 1,
            at: s.at,
            shot: s.shot,
            media: s.media.clone(),
            media_time: s.media_time,
        })
        .collect();
    let labelled_path = path.with_extension("labelled");
    if path.is_file() {
        return Ok(Sheet {
            path: path.display().to_string(),
            columns,
            rows,
            labelled: labelled_path.is_file(),
            cells,
        });
    }
    fs::create_dir_all(&dir)?;
    let part = temp_beside(&path, "part.jpg");
    let attempt = |labels: bool| -> Result<()> {
        let (w, h) = CELL;
        let mut graph = String::new();
        for (i, s) in stills.iter().enumerate() {
            let label = if labels {
                format!(
                    ",drawtext=text='{:.2} s':x=6:y=h-th-6:fontsize=18:fontcolor=white:box=1:boxcolor=black@0.6:boxborderw=4",
                    s.at
                )
            } else {
                String::new()
            };
            graph.push_str(&format!(
                "[{i}:v]scale={w}:{h}:force_original_aspect_ratio=decrease,pad={w}:{h}:(ow-iw)/2:(oh-ih)/2:black,setsar=1{label}[c{i}];"
            ));
        }
        if stills.len() == 1 {
            graph.push_str("[c0]null[out]");
        } else {
            let inputs: String = (0..stills.len()).map(|i| format!("[c{i}]")).collect();
            let layout: Vec<String> = (0..stills.len())
                .map(|i| format!("{}_{}", (i % columns) as u32 * w, (i / columns) as u32 * h))
                .collect();
            graph.push_str(&format!(
                "{inputs}xstack=inputs={}:layout={}:fill=black[out]",
                stills.len(),
                layout.join("|")
            ));
        }
        let mut cmd = command(tools.ffmpeg()?);
        cmd.args(["-y", "-hide_banner", "-loglevel", "error", "-nostdin"]);
        for s in stills {
            cmd.arg("-i").arg(&s.path);
        }
        cmd.args([
            "-filter_complex",
            &graph,
            "-map",
            "[out]",
            "-frames:v",
            "1",
            "-q:v",
            "3",
            "-f",
            "image2",
        ]);
        cmd.arg(&part);
        run(&mut cmd, "ffmpeg (sheet)").map(|_| ())
    };
    let labelled = attempt(true).is_ok();
    if !labelled {
        attempt(false)?;
    }
    fs::rename(&part, &path)?;
    if labelled {
        fs::write(&labelled_path, b"")?;
    }
    Ok(Sheet {
        path: path.display().to_string(),
        columns,
        rows,
        labelled,
        cells,
    })
}

/// `scenes[i]`: seconds of piece i's footage where the picture changes. A
/// scene change within `MIN_SHOT` of another boundary is dropped, so a shot
/// never spans two pieces.
pub fn split(segs: &[TimelineSegment], reversed: &[bool], scenes: &[Vec<f64>]) -> Vec<ShotRange> {
    // (time in the finished video, piece, a cut between pieces)
    let mut marks: Vec<(f64, usize, bool)> = Vec::new();
    for (i, s) in segs.iter().enumerate() {
        marks.push((s.out_start, i, true));
        for &t in scenes.get(i).map(Vec::as_slice).unwrap_or(&[]) {
            if t <= s.src_start || t >= s.src_end {
                continue;
            }
            let out = if reversed.get(i).copied().unwrap_or(false) {
                s.out_start + (s.src_end - t) / s.speed
            } else {
                s.out_at(t)
            };
            marks.push((out, i, false));
        }
    }
    marks.sort_by(|a, b| a.0.total_cmp(&b.0).then(b.2.cmp(&a.2)));
    let mut kept: Vec<(f64, usize)> = Vec::new();
    for (i, &(at, piece, cut)) in marks.iter().enumerate() {
        let after_last = kept.last().is_none_or(|&(t, _)| at - t >= MIN_SHOT);
        let before_cut = marks[i + 1..]
            .iter()
            .find(|m| m.2)
            .is_none_or(|m| m.0 - at >= MIN_SHOT);
        if cut || (after_last && before_cut) {
            kept.push((at, piece));
        }
    }
    let end = segs.last().map(|s| s.out_end).unwrap_or(0.0);
    kept.iter()
        .enumerate()
        .map(|(n, &(from, piece))| {
            let to = kept.get(n + 1).map(|k| k.0).unwrap_or(end);
            let s = &segs[piece];
            let rev = reversed.get(piece).copied().unwrap_or(false);
            let source = |out: f64| {
                if s.freeze {
                    s.src_start
                } else if rev {
                    s.src_end - (out - s.out_start) * s.speed
                } else {
                    s.src_at(out)
                }
            };
            let (a, b) = (source(from), source(to));
            ShotRange {
                n: n + 1,
                from: round3(from),
                to: round3(to),
                media: s.media_id.clone(),
                media_from: round3(a.min(b)),
                media_to: round3(a.max(b)),
            }
        })
        .collect()
}

/// (seconds of the finished video, shot number). Every shot in the window
/// gets at least one, in its middle when it's short.
fn still_times(
    shots: &[ShotRange],
    end: f64,
    window: Option<(f64, f64)>,
    every: Option<f64>,
    sheet: bool,
) -> Result<Vec<(f64, usize)>> {
    let (w0, w1) = window.unwrap_or((0.0, end));
    if w0.is_nan() || w1.is_nan() || w0 < 0.0 || w1 <= w0 {
        return Err(invalid("--to must be after --from, both 0 or more"));
    }
    // A sheet can look frame by frame (24 a second at most).
    let least = if sheet { 0.04 } else { 0.1 };
    if let Some(e) = every {
        if e.is_nan() || e < least {
            return Err(invalid(format!("--every must be at least {least} seconds")));
        }
    }
    let limit = if sheet { MAX_SHEET } else { MAX_STILLS };
    let spacing = every.unwrap_or(match (window.is_some(), sheet) {
        (true, true) => ((w1 - w0) / MAX_SHEET as f64).max(0.04),
        (true, false) => ((w1 - w0) / 12.0).max(0.25),
        (false, true) => ((w1 - w0) / MAX_SHEET as f64).max(0.5),
        (false, false) => ((w1 - w0) / 30.0).max(2.0),
    });
    let in_window: Vec<(f64, f64, usize)> = shots
        .iter()
        .filter_map(|s| {
            let (a, b) = (s.from.max(w0), s.to.min(w1));
            (b > a).then_some((a, b, s.n))
        })
        .collect();
    let mut times = Vec::new();
    for &(a, b, n) in &in_window {
        let mut t = a + spacing / 2.0;
        let before = times.len();
        while t < b {
            times.push((t, n));
            t += spacing;
        }
        if times.len() == before {
            times.push(((a + b) / 2.0, n));
        }
    }
    if times.len() > limit {
        if window.is_some() {
            return Err(invalid(format!(
                "that's {} frames: give a shorter range or a larger --every (at most {limit})",
                times.len()
            )));
        }
        let step = in_window.len().div_ceil(limit).max(1);
        times = in_window
            .iter()
            .step_by(step)
            .map(|&(a, b, n)| ((a + b) / 2.0, n))
            .collect();
    }
    Ok(times)
}

fn scenes_file(project: &Project, fingerprint: &str) -> PathBuf {
    project
        .dir
        .join("cache")
        .join("shots")
        .join(format!("scenes-{}.json", key(&[fingerprint])))
}

pub(crate) fn cached_scene_changes(project: &Project, media_id: &str) -> Option<Vec<f64>> {
    let item = project.media(media_id).ok()?;
    fs::read_to_string(scenes_file(project, &item.fingerprint))
        .ok()
        .and_then(|t| serde_json::from_str::<Vec<f64>>(&t).ok())
}

pub(crate) fn scene_changes(tools: &Tools, project: &Project, media_id: &str) -> Result<Vec<f64>> {
    let item = project.media(media_id)?;
    if !item.info.has_video || item.info.is_still_image {
        return Ok(Vec::new());
    }
    let dir = project.dir.join("cache").join("shots");
    let cached = scenes_file(project, &item.fingerprint);
    if let Some(times) = cached_scene_changes(project, media_id) {
        return Ok(times);
    }
    let file = project.media_path(item);
    let mut cmd = command(tools.ffmpeg()?);
    cmd.args(["-hide_banner", "-loglevel", "info", "-nostdin", "-i"])
        .arg(&file)
        .args([
            "-map",
            "0:v:0",
            "-an",
            "-vf",
            &format!("scale=320:-2,select='gt(scene,{SCENE})',showinfo"),
            "-f",
            "null",
            "-",
        ]);
    let out = run(&mut cmd, "ffmpeg (shots)")?;
    let times = scene_times(&String::from_utf8_lossy(&out.stderr));
    fs::create_dir_all(&dir)?;
    write_json(&cached, &times)?;
    Ok(times)
}

fn scene_times(log: &str) -> Vec<f64> {
    log.lines()
        .filter(|l| l.contains("Parsed_showinfo"))
        .filter_map(|l| l.split("pts_time:").nth(1))
        .filter_map(|rest| rest.split_whitespace().next()?.parse::<f64>().ok())
        .map(round3)
        .collect()
}

fn still(tools: &Tools, project: &Project, frame: &Shot) -> Result<PathBuf> {
    let dir = project.dir.join("cache").join("shots");
    let time = if frame.still { 0.0 } else { frame.time };
    let path = dir.join(format!(
        "{}.jpg",
        key(&[
            &frame.fingerprint,
            &format!("{time:.3}"),
            frame.grade.as_deref().unwrap_or(""),
            &frame.to709,
            &STILL_EDGE.to_string(),
        ])
    ));
    if path.is_file() {
        return Ok(path);
    }
    fs::create_dir_all(&dir)?;
    let part = temp_beside(&path, "part.jpg");
    let grade = frame
        .grade
        .as_deref()
        .map(|g| format!("{g},"))
        .unwrap_or_default();
    // A file's duration can run past its picture (a longer sound track):
    // FFmpeg then finishes without a frame. Step back and try again.
    for back in [0.0, 0.5, 2.0] {
        let mut cmd = command(tools.ffmpeg()?);
        cmd.args(["-y", "-hide_banner", "-loglevel", "error", "-nostdin"]);
        if !frame.still {
            cmd.args(["-ss", &format!("{:.3}", (time - back).max(0.0))]);
        }
        cmd.arg("-i").arg(&frame.file).args([
            "-frames:v",
            "1",
            "-vf",
            &format!(
                "{},{grade}scale={STILL_EDGE}:{STILL_EDGE}:force_original_aspect_ratio=decrease",
                frame.to709
            ),
            "-q:v",
            "4",
            "-f",
            "image2",
        ]);
        cmd.arg(&part);
        run(&mut cmd, "ffmpeg (still)")?;
        if part.is_file() {
            fs::rename(&part, &path)?;
            return Ok(path);
        }
        if frame.still {
            break;
        }
    }
    Err(failed(format!(
        "FFmpeg made no picture of {} at {time:.3} s",
        frame.file.display()
    )))
}

fn key(parts: &[&str]) -> String {
    let mut h = Sha256::new();
    h.update(RECIPE);
    for p in parts {
        h.update("\n");
        h.update(p);
    }
    h.finalize()
        .iter()
        .take(8)
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn round3(x: f64) -> f64 {
    (x * 1000.0).round() / 1000.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seg(media: &str, src: (f64, f64), out: (f64, f64)) -> TimelineSegment {
        TimelineSegment {
            media_id: media.into(),
            src_start: src.0,
            src_end: src.1,
            out_start: out.0,
            out_end: out.1,
            speed: (src.1 - src.0) / (out.1 - out.0),
            freeze: false,
        }
    }

    #[test]
    fn a_shot_starts_at_every_cut_and_every_scene_change() {
        // m1 0–10 s plays first, with a change at 4 s; then m2 2–6 s.
        let segs = [
            seg("m1", (0.0, 10.0), (0.0, 10.0)),
            seg("m2", (2.0, 6.0), (10.0, 14.0)),
        ];
        let shots = split(&segs, &[false, false], &[vec![4.0, 12.0], vec![1.0]]);
        let got: Vec<_> = shots
            .iter()
            .map(|s| (s.from, s.to, s.media.as_str(), s.media_from, s.media_to))
            .collect();
        assert_eq!(
            got,
            vec![
                (0.0, 4.0, "m1", 0.0, 4.0),
                (4.0, 10.0, "m1", 4.0, 10.0),
                (10.0, 14.0, "m2", 2.0, 6.0)
            ]
        );
    }

    #[test]
    fn a_change_right_by_a_cut_never_makes_a_sliver() {
        let segs = [
            seg("m1", (0.0, 5.0), (0.0, 5.0)),
            seg("m2", (0.0, 5.0), (5.0, 10.0)),
        ];
        let shots = split(&segs, &[false, false], &[vec![0.2, 4.8], vec![]]);
        assert_eq!(
            shots.iter().map(|s| (s.from, s.to)).collect::<Vec<_>>(),
            vec![(0.0, 5.0), (5.0, 10.0)]
        );
    }

    #[test]
    fn stills_cover_every_shot_and_stay_within_the_limit() {
        let shots: Vec<ShotRange> = (0..3)
            .map(|i| ShotRange {
                n: i + 1,
                from: i as f64 * 10.0,
                to: i as f64 * 10.0 + if i == 1 { 0.5 } else { 10.0 },
                media: "m1".into(),
                media_from: 0.0,
                media_to: 1.0,
            })
            .collect();
        let all = still_times(&shots, 30.0, None, None, false).unwrap();
        assert!(all.iter().any(|&(t, n)| n == 2 && (t - 10.25).abs() < 1e-9));
        assert!(all.len() <= MAX_STILLS);
        let near = still_times(&shots, 30.0, Some((0.0, 2.0)), Some(0.5), false).unwrap();
        assert_eq!(
            near.iter().map(|&(t, _)| t).collect::<Vec<_>>(),
            vec![0.25, 0.75, 1.25, 1.75]
        );
        let err = still_times(&shots, 30.0, Some((0.0, 30.0)), Some(0.1), false).unwrap_err();
        assert!(err.to_string().contains("--every"));
    }

    #[test]
    fn showinfo_times_are_read_from_ffmpeg_s_log() {
        let log = "[Parsed_showinfo_2 @ 0x1] n:   0 pts:  12288 pts_time:4.0     duration: 512\n\
                   [Parsed_showinfo_2 @ 0x1] n:   1 pts:  30720 pts_time:10.04 duration: 512\n\
                   frame=  2 fps=0.0 q=-0.0 Lsize=N/A";
        assert_eq!(scene_times(log), vec![4.0, 10.04]);
    }
}

// SPDX-License-Identifier: AGPL-3.0-only
//! Reference videos: the person's own videos, studied so their agent
//! can write their editing preferences (preferences.rs). They're kept in one
//! DenkoCut project of their own on this computer, outside any video's
//! project, so every engine command works on them (`shots`, `transcript`,
//! `faces`, `music`): each video is a clip in its main video, in the order
//! it was added.
//!
//! A link is downloaded as a small copy (720p at most) by yt-dlp, run as a
//! separate program like FFmpeg; a file on this computer is used where it
//! is, never copied.

use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::Stdio;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::error::{conflict, failed, invalid, not_found, Result};
use crate::model::{MediaKind, Word};
use crate::project::Project;
use crate::sound_report::Loudness;
use crate::tools::Tools;
use crate::util::{command, last_lines, round3, write_json};

/// Where the references project lives: `DENKOCUT_REFERENCES_DIR`; else
/// `references/` beside a `models/` folder that's already there (the dev
/// layout, so it stays on the project's drive); else `references/` in
/// DenkoCut's local data folder (beside the speech models).
pub fn folder() -> Result<PathBuf> {
    if let Some(dir) = std::env::var_os("DENKOCUT_REFERENCES_DIR").filter(|v| !v.is_empty()) {
        return Ok(PathBuf::from(dir));
    }
    if let Some(root) = crate::tools::search_roots()
        .into_iter()
        .find(|r| r.join("models").is_dir())
    {
        return Ok(root.join("references"));
    }
    Ok(crate::speech_models::local_data_dir()?.join("references"))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Source {
    /// The link, or the file's path.
    source: String,
    title: String,
}

fn sources_path(project: &Project) -> PathBuf {
    project.dir.join("references.json")
}

fn load_sources(project: &Project) -> BTreeMap<String, Source> {
    fs::read(sources_path(project))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

pub fn open_or_create(tools: &Tools, root: &Path) -> Result<Project> {
    if Project::exists(root) {
        return Project::open(root);
    }
    Ok(Project::init(tools, root, false, false, &|_| {})?.0)
}

/// The sites a link may be on: YouTube, for now. A video anywhere else is
/// added as a file.
const LINK_HOSTS: [&str; 4] = [
    "youtube.com",
    "www.youtube.com",
    "m.youtube.com",
    "youtu.be",
];

/// A link yt-dlp may be given: a YouTube video's https link, nothing that
/// reads as an option.
pub fn check_link(link: &str) -> Result<String> {
    let link = link.trim();
    let rest = link
        .strip_prefix("https://")
        .or_else(|| link.strip_prefix("http://"));
    let host = rest
        .map(|r| r.split(['/', '?', '#']).next().unwrap_or("").to_lowercase())
        .unwrap_or_default();
    if rest.is_none() || link.len() > 2048 || link.chars().any(char::is_whitespace) {
        return Err(invalid(format!(
            "'{link}' isn't a web link: give a YouTube link starting with https://"
        )));
    }
    if !LINK_HOSTS.contains(&host.as_str()) {
        return Err(invalid(format!(
            "'{link}' isn't a YouTube link: only YouTube links are downloaded for now; add a video from anywhere else as a file with --file"
        )));
    }
    Ok(link.to_string())
}

/// yt-dlp's reason, in words a person can act on, for the failures people
/// hit most (a private or removed video, a live stream); anything else as it is.
pub fn plain_reason(reason: &str) -> String {
    let lower = reason.to_lowercase();
    let file_instead = "download it yourself and choose the file instead";
    if [
        "private video",
        "logged-in",
        "log in",
        "login",
        "sign in",
        "cookies",
        "members-only",
        "requires authentication",
    ]
    .iter()
    .any(|k| lower.contains(k))
    {
        return format!(
            "it's private or needs a sign-in, so DenkoCut can't download it: {file_instead}"
        );
    }
    if lower.contains("http error 404")
        || lower.contains("video unavailable")
        || lower.contains("has been removed")
    {
        return "the video isn't there any more: check the link".to_string();
    }
    if lower.contains("is_live") || lower.contains("live event") || lower.contains("premieres in") {
        return "it's a live stream or hasn't started: use a finished video".to_string();
    }
    reason.to_string()
}

#[derive(Debug, Clone, Serialize)]
pub struct Added {
    pub media: String,
    pub source: String,
    pub title: String,
    /// Already a reference: nothing was downloaded or added.
    pub known: bool,
}

pub fn add_link(tools: &Tools, root: &Path, link: &str, say: &dyn Fn(&str)) -> Result<Added> {
    let link = check_link(link)?;
    let mut project = open_or_create(tools, root)?;
    if let Some(found) = known(&project, &link) {
        return Ok(found);
    }
    let (file, title) = download(tools, &root.join("downloads"), &link, say)?;
    add_file_as(tools, &mut project, &file, &link, &title, say)
}

pub fn add_path(tools: &Tools, root: &Path, file: &Path, say: &dyn Fn(&str)) -> Result<Added> {
    if !file.is_file() {
        return Err(not_found(format!("{} isn't a file", file.display())));
    }
    let file = &std::path::absolute(file)?;
    let mut project = open_or_create(tools, root)?;
    let source = file.display().to_string();
    if let Some(found) = known(&project, &source) {
        return Ok(found);
    }
    let title = file
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| source.clone());
    add_file_as(tools, &mut project, file, &source, &title, say)
}

fn known(project: &Project, source: &str) -> Option<Added> {
    load_sources(project)
        .into_iter()
        .find(|(_, s)| s.source == source)
        .map(|(media, s)| Added {
            media,
            source: s.source,
            title: s.title,
            known: true,
        })
}

fn add_file_as(
    tools: &Tools,
    project: &mut Project,
    file: &Path,
    source: &str,
    title: &str,
    say: &dyn Fn(&str),
) -> Result<Added> {
    let outcome = project.add_media(tools, &[file.to_path_buf()], false, say)?;
    let Some(media) = outcome.added.first().cloned() else {
        let why = outcome.skipped.join("; ");
        return Err(invalid(format!(
            "{} wasn't added{}",
            file.display(),
            if why.is_empty() {
                String::new()
            } else {
                format!(": {why}")
            }
        )));
    };
    if project.media(&media)?.kind != MediaKind::Video {
        return Err(invalid(format!(
            "{} has no picture: a reference needs to be a video",
            file.display()
        )));
    }
    let mut sources = load_sources(project);
    sources.insert(
        media.clone(),
        Source {
            source: source.to_string(),
            title: title.to_string(),
        },
    );
    write_json(&sources_path(project), &sources)?;
    Ok(Added {
        media,
        source: source.to_string(),
        title: title.to_string(),
        known: false,
    })
}

const PROGRESS_MARK: &str = "dk-progress ";

/// Download a link with yt-dlp into `dir`: at most 720p, one video (never a
/// playlist), no live streams. Returns the file and its title.
fn download(
    tools: &Tools,
    dir: &Path,
    link: &str,
    say: &dyn Fn(&str),
) -> Result<(PathBuf, String)> {
    let ytdlp = tools.ytdlp()?;
    let ffmpeg = tools.ffmpeg()?;
    fs::create_dir_all(dir)?;
    let mut cmd = command(ytdlp);
    cmd.args(["--ignore-config", "--no-playlist", "--restrict-filenames"])
        .args(["--match-filters", "!is_live"])
        .args(["-f", "bv*[height<=720]+ba/b[height<=720]/b"])
        .args(["--merge-output-format", "mp4"])
        // YouTube's player script is run only by Deno, which gives it no file
        // or network access; never Node, which would give it the person's.
        .args(["--no-js-runtimes", "--js-runtimes"])
        .arg(match &tools.deno {
            Some(deno) => format!("deno:{}", deno.display()),
            None => "deno".to_string(),
        })
        .arg("--ffmpeg-location")
        .arg(ffmpeg)
        .arg("-o")
        .arg(dir.join("%(id)s.%(ext)s"))
        .args(["--newline", "--progress"])
        .args([
            "--progress-template",
            &format!("download:{PROGRESS_MARK}%(progress._percent_str)s"),
        ])
        .args([
            "--print",
            "after_move:filepath",
            "--print",
            "after_move:title",
        ])
        .arg("--")
        .arg(link)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd
        .spawn()
        .map_err(|e| crate::error::tool_missing(format!("could not start yt-dlp: {e}")))?;
    let mut stderr = child
        .stderr
        .take()
        .ok_or_else(|| failed("yt-dlp gave no output"))?;
    let log = std::thread::spawn(move || {
        let mut text = String::new();
        let _ = stderr.read_to_string(&mut text);
        text
    });
    // Progress and what it prints (the file, then the title) come on stdout.
    let mut printed = Vec::new();
    let mut last_said = -1i64;
    if let Some(stdout) = child.stdout.take() {
        for line in BufReader::new(stdout)
            .lines()
            .map_while(std::result::Result::ok)
        {
            let line = line.trim();
            if let Some(rest) = line.strip_prefix(PROGRESS_MARK.trim_end()) {
                let percent = rest
                    .trim()
                    .trim_end_matches('%')
                    .trim()
                    .parse::<f64>()
                    .unwrap_or(0.0);
                // Each step of 5% once, so the progress isn't a flood.
                let step = (percent / 5.0).floor() as i64;
                if step != last_said {
                    last_said = step;
                    say(&format!("Downloading {link} {}%", step * 5));
                }
            } else if !line.is_empty() {
                printed.push(line.to_string());
            }
        }
    }
    let status = child.wait()?;
    let log = log.join().unwrap_or_default();
    if !status.success() {
        let reason = log
            .lines()
            .rev()
            .find_map(|l| l.strip_prefix("ERROR: "))
            .map(str::to_string)
            .unwrap_or_else(|| last_lines(&log, 4));
        return Err(failed(format!(
            "couldn't download {link}: {}",
            plain_reason(&reason)
        )));
    }
    let mut lines = printed.iter();
    let file = lines.next().map(PathBuf::from).filter(|f| f.is_file()).ok_or_else(|| {
        conflict(format!(
            "nothing was downloaded from {link}: it may be a live stream, a playlist or a page without a video"
        ))
    })?;
    let title = lines.next().cloned().unwrap_or_default();
    Ok((file, title))
}

pub fn list(project: &Project) -> Result<Value> {
    let sources = load_sources(project);
    let mut videos = Vec::new();
    for item in &project.file.media {
        let source = sources.get(&item.id);
        videos.push(json!({
            "media": item.id,
            "title": source.map(|s| s.title.as_str()).unwrap_or(&item.path),
            "source": source.map(|s| s.source.as_str()).unwrap_or(&item.path),
            "duration": round3(item.info.duration),
            "transcribed": project.transcript(&item.id)?.is_some(),
        }));
    }
    Ok(json!({ "project": project.root.display().to_string(), "videos": videos }))
}

/// Files added from elsewhere on this computer are left where they are.
pub fn clear(root: &Path) -> Result<bool> {
    if !root.exists() {
        return Ok(false);
    }
    if !Project::exists(root) {
        return Err(conflict(format!(
            "{} isn't DenkoCut's references folder, so it was left alone",
            root.display()
        )));
    }
    fs::remove_dir_all(root)?;
    Ok(true)
}

/// A spread of values: the middle one and the 10th and 90th percentiles.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Spread {
    pub median: f64,
    pub p10: f64,
    pub p90: f64,
}

fn spread(values: &[f64]) -> Option<Spread> {
    if values.is_empty() {
        return None;
    }
    let mut v = values.to_vec();
    v.sort_by(f64::total_cmp);
    let at = |p: f64| v[((v.len() - 1) as f64 * p).round() as usize];
    Some(Spread {
        median: round3(at(0.5)),
        p10: round3(at(0.1)),
        p90: round3(at(0.9)),
    })
}

fn per_minute(count: usize, seconds: f64) -> f64 {
    if seconds <= 0.0 {
        return 0.0;
    }
    (count as f64 * 600.0 / seconds).round() / 10.0
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Picture {
    pub shots: usize,
    pub cuts_per_minute: f64,
    /// How long each shot lasts, in seconds.
    pub shot_seconds: Option<Spread>,
    /// Cuts a minute in the first 30 seconds (the opening).
    pub opening_cuts_per_minute: f64,
    /// Cuts a minute in each 30 seconds, start to end: the pace through the video.
    pub pace: Vec<f64>,
}

/// Cuts are the picture changes in a clip `duration` seconds long.
pub fn picture(cuts: &[f64], duration: f64) -> Picture {
    let mut cuts: Vec<f64> = cuts
        .iter()
        .copied()
        .filter(|&c| c > 0.0 && c < duration)
        .collect();
    cuts.sort_by(f64::total_cmp);
    let mut bounds = vec![0.0];
    bounds.extend(&cuts);
    bounds.push(duration);
    let shots: Vec<f64> = bounds
        .windows(2)
        .map(|w| w[1] - w[0])
        .filter(|&s| s > 0.0)
        .collect();
    let windows = (duration / 30.0).ceil().max(1.0) as usize;
    let pace = (0..windows)
        .map(|i| {
            let from = i as f64 * 30.0;
            let to = (from + 30.0).min(duration);
            per_minute(
                cuts.iter().filter(|&&c| c >= from && c < to).count(),
                to - from,
            )
        })
        .collect::<Vec<_>>();
    Picture {
        shots: shots.len(),
        cuts_per_minute: per_minute(cuts.len(), duration),
        shot_seconds: spread(&shots),
        opening_cuts_per_minute: pace.first().copied().unwrap_or(0.0),
        pace,
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Speech {
    pub words: usize,
    pub words_per_minute: f64,
    /// Gaps between words of 0.3 to 3 seconds: how many a minute, and how long.
    pub pauses_per_minute: f64,
    pub pause_seconds: Option<Spread>,
    /// Gaps of more than 3 seconds (an intro, B-roll without speech, music).
    pub stretches_without_speech: usize,
    pub filler_words_per_minute: f64,
    /// Of the cuts while someone is speaking, the share that falls between
    /// words rather than inside one (0 to 1): low when the picture cuts while
    /// the voice carries on (B-roll, a screen recording, an L-cut).
    pub cuts_between_words: Option<f64>,
}

const PAUSE: f64 = 0.3;
const LONG_GAP: f64 = 3.0;

pub fn speech(words: &[Word], cuts: &[f64], duration: f64) -> Speech {
    let gaps: Vec<f64> = words.windows(2).map(|w| w[1].start - w[0].end).collect();
    let pauses: Vec<f64> = gaps
        .iter()
        .copied()
        .filter(|&g| (PAUSE..=LONG_GAP).contains(&g))
        .collect();
    let fillers = words
        .iter()
        .filter(|w| crate::analyze::FILLERS.contains(&crate::analyze::normalize(&w.text).as_str()))
        .count();
    let (first, last) = match (words.first(), words.last()) {
        (Some(a), Some(b)) => (a.start, b.end),
        _ => (0.0, 0.0),
    };
    let during: Vec<f64> = cuts
        .iter()
        .copied()
        .filter(|&c| c > first && c < last)
        .collect();
    let inside = during
        .iter()
        .filter(|&&c| words.iter().any(|w| c > w.start + 0.02 && c < w.end - 0.02))
        .count();
    Speech {
        words: words.len(),
        words_per_minute: per_minute(words.len(), duration),
        pauses_per_minute: per_minute(pauses.len(), duration),
        pause_seconds: spread(&pauses),
        stretches_without_speech: gaps.iter().filter(|&&g| g > LONG_GAP).count(),
        filler_words_per_minute: per_minute(fillers, duration),
        cuts_between_words: (!during.is_empty())
            .then(|| round3((during.len() - inside) as f64 / during.len() as f64)),
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Framing {
    /// The share of the video with a face on screen (0 to 1).
    pub face_on_screen: f64,
    /// The largest face's height as a share of the picture's.
    pub face_height: Option<Spread>,
    /// Cuts where the same face grows by 12% or more: punch-ins.
    pub punch_ins_per_minute: f64,
    /// Cuts where it shrinks by 12% or more: pulling back out.
    pub pull_outs_per_minute: f64,
    /// Of the cuts with a face on both sides, the share that changes its size (0 to 1).
    pub framing_changes_at_cuts: Option<f64>,
}

const SIZE_CHANGE: f64 = 0.12;

pub fn framing(faces: &crate::faces::Faces, cuts: &[f64], duration: f64) -> Framing {
    let samples = &faces.samples;
    let largest = |s: &crate::faces::Sample| s.faces.first().copied();
    let heights: Vec<f64> = samples.iter().filter_map(largest).map(|f| f.h).collect();
    let within = |from: f64, to: f64| {
        samples
            .iter()
            .filter(move |s| s.t >= from && s.t <= to)
            .filter_map(largest)
    };
    let (mut both, mut ins, mut outs) = (0usize, 0usize, 0usize);
    for &c in cuts {
        let (Some(a), Some(b)) = (
            within(c - 1.5, c - 0.05).next_back(),
            within(c + 0.05, c + 1.5).next(),
        ) else {
            continue;
        };
        // The same person: their face stays roughly where it was.
        let (ax, ay) = a.centre();
        let (bx, by) = b.centre();
        if (ax - bx).abs() > 0.2 || (ay - by).abs() > 0.2 {
            continue;
        }
        both += 1;
        let ratio = b.h / a.h.max(1e-6);
        if ratio >= 1.0 + SIZE_CHANGE {
            ins += 1;
        } else if ratio <= 1.0 - SIZE_CHANGE {
            outs += 1;
        }
    }
    Framing {
        face_on_screen: if samples.is_empty() {
            0.0
        } else {
            round3(heights.len() as f64 / samples.len() as f64)
        },
        face_height: spread(&heights),
        punch_ins_per_minute: per_minute(ins, duration),
        pull_outs_per_minute: per_minute(outs, duration),
        framing_changes_at_cuts: (both > 0).then(|| round3((ins + outs) as f64 / both as f64)),
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Sound {
    /// Integrated loudness of the whole video (LUFS).
    pub loudness_lufs: Option<f64>,
    /// Typical loudness while someone speaks, and in pauses of 0.6 s or more (momentary LUFS).
    pub speech_lufs: Option<f64>,
    pub pauses_lufs: Option<f64>,
    /// The pauses aren't silent: there's sound under them (music, room or effects).
    pub sound_under_pauses: Option<bool>,
}

/// Pauses quieter than this are silent (a noise gate or a quiet room).
const AUDIBLE: f64 = -50.0;

fn sound(loud: &Loudness, words: Option<&[Word]>) -> Sound {
    let (speech_lufs, pauses_lufs) =
        crate::sound_report::speech_and_pauses(loud, words.unwrap_or(&[]));
    Sound {
        loudness_lufs: loud.integrated.map(round3),
        speech_lufs,
        pauses_lufs,
        sound_under_pauses: pauses_lufs.map(|p| p > AUDIBLE),
    }
}

fn loudness(tools: &Tools, project: &Project, media: &str) -> Result<Loudness> {
    let item = project.media(media)?;
    let cached = project
        .dir
        .join("cache")
        .join("references")
        .join(format!("loudness-{}.json", item.fingerprint));
    crate::sound_report::measure(tools, &project.media_path(item), &cached, false)
}

#[derive(Debug, Clone, Serialize)]
pub struct Study {
    pub media: String,
    pub title: String,
    pub source: String,
    pub duration: f64,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub fps: Option<f64>,
    /// Where it is in the references project's main video, for `shots --from --to`.
    pub in_main_video: Option<Value>,
    pub picture: Picture,
    pub speech: Option<Speech>,
    pub framing: Option<Framing>,
    pub sound: Option<Sound>,
    pub missing: Vec<String>,
}

/// Measure one reference: transcribe it first (with the person's speech
/// engine) unless it's transcribed, and find its faces when the face model
/// is here. What can't be measured is said in `missing`, never a failure.
pub fn study(tools: &Tools, project: &Project, media: &str, say: &dyn Fn(&str)) -> Result<Study> {
    let item = project.media(media)?.clone();
    let duration = item.info.duration;
    let sources = load_sources(project);
    let source = sources.get(media);
    let mut missing = Vec::new();

    say(&format!("Finding the cuts in {} ...", item.path));
    let cuts = crate::shots::scene_changes(tools, project, media)?;

    let mut words: Option<Vec<Word>> = project.transcript(media)?.map(|t| t.words);
    if words.is_none() {
        words = transcribe(tools, project, media, say).unwrap_or_else(|why| {
            missing.push(format!("speech: {why}"));
            None
        });
    }
    let speech = words.as_deref().map(|w| speech(w, &cuts, duration));

    let framing = match crate::faces::ensure(tools, project, media, say) {
        Ok(faces) => Some(framing(&faces, &cuts, duration)),
        Err(e) => {
            missing.push(format!("framing: {e}"));
            None
        }
    };

    say(&format!("Measuring the sound of {} ...", item.path));
    let sound = match loudness(tools, project, media) {
        Ok(loud) => Some(sound(&loud, words.as_deref())),
        Err(e) => {
            missing.push(format!("sound: {e}"));
            None
        }
    };

    Ok(Study {
        media: media.to_string(),
        title: source
            .map(|s| s.title.clone())
            .unwrap_or_else(|| item.path.clone()),
        source: source
            .map(|s| s.source.clone())
            .unwrap_or_else(|| item.path.clone()),
        duration: round3(duration),
        width: item.info.width,
        height: item.info.height,
        fps: item.info.fps.map(round3),
        in_main_video: in_main_video(project, media),
        picture: picture(&cuts, duration),
        speech,
        framing,
        sound,
        missing,
    })
}

/// Transcribe with the person's chosen engine; Ok(None) with no speech.
fn transcribe(
    tools: &Tools,
    project: &Project,
    media: &str,
    say: &dyn Fn(&str),
) -> std::result::Result<Option<Vec<Word>>, String> {
    let item = project.media(media).map_err(|e| e.to_string())?;
    if !item.info.has_audio {
        return Ok(None);
    }
    let settings = crate::brand::config_dir()
        .and_then(|d| crate::speech_settings::load_from(&d))
        .unwrap_or_default();
    let engine = settings.engine(tools);
    engine.ready(tools)?;
    say(&format!("Transcribing {} ...", item.path));
    crate::transcribe::transcribe(tools, project, media, None, engine, &settings.terms, false)
        .map(|t| Some(t.words))
        .map_err(|e| e.to_string())
}

fn in_main_video(project: &Project, media: &str) -> Option<Value> {
    let edit = project.edit().ok()?;
    let segs: Vec<_> = crate::render::segments(project, &edit)
        .into_iter()
        .filter(|s| s.media_id == media)
        .collect();
    let from = segs.iter().map(|s| s.out_start).reduce(f64::min)?;
    let to = segs.iter().map(|s| s.out_end).reduce(f64::max)?;
    Some(json!({ "from": round3(from), "to": round3(to) }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_youtube_links_are_taken() {
        for ok in [
            "https://www.youtube.com/watch?v=a1B2c3D4e5F",
            "https://youtu.be/a1B2c3D4e5F",
            "https://m.youtube.com/watch?v=x",
            "https://youtube.com/shorts/x",
        ] {
            assert_eq!(check_link(ok).unwrap(), ok);
        }
        assert!(check_link("https://vimeo.com/1").is_err());
        assert!(check_link("https://notyoutube.com/watch?v=1").is_err());
        assert!(check_link("https://youtube.com.evil.example/x").is_err());
        assert!(check_link("youtube.com/watch?v=1").is_err());
        assert!(check_link("--exec=calc").is_err());
    }

    #[test]
    fn common_download_failures_say_what_to_do() {
        assert!(
            plain_reason("[youtube] x: Private video. Sign in if you've been granted access")
                .contains("choose the file")
        );
        assert!(plain_reason("[youtube] x: Video unavailable").contains("isn't there"));
        assert_eq!(plain_reason("something new"), "something new");
    }

    fn word(start: f64, end: f64, text: &str) -> Word {
        Word {
            id: format!("m1.w{}", (start * 10.0) as usize),
            start,
            end,
            text: text.into(),
        }
    }

    #[test]
    fn links_must_be_web_addresses() {
        assert_eq!(
            check_link(" https://www.youtube.com/watch?v=abc ").unwrap(),
            "https://www.youtube.com/watch?v=abc"
        );
        for bad in [
            "--exec rm",
            "file:///etc/passwd",
            "ftp://x",
            "https://a b",
            "",
        ] {
            assert!(check_link(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn picture_counts_cuts_shot_lengths_and_the_pace_through_the_video() {
        // 60 s: four cuts in the first 30 s, one in the second.
        let p = picture(&[2.0, 4.0, 6.0, 8.0, 45.0, 0.0, 60.0], 60.0);
        assert_eq!(p.shots, 6);
        assert_eq!(p.cuts_per_minute, 5.0);
        assert_eq!(p.pace, vec![8.0, 2.0]);
        assert_eq!(p.opening_cuts_per_minute, 8.0);
        let s = p.shot_seconds.unwrap();
        assert_eq!(s.median, 2.0);
        assert_eq!(s.p90, 37.0);
    }

    #[test]
    fn a_video_with_no_cuts_is_one_shot() {
        let p = picture(&[], 20.0);
        assert_eq!(p.shots, 1);
        assert_eq!(p.cuts_per_minute, 0.0);
        assert_eq!(p.pace, vec![0.0]);
    }

    #[test]
    fn speech_measures_pace_pauses_fillers_and_where_cuts_fall() {
        let words = vec![
            word(0.0, 0.5, "So"),
            word(0.5, 1.0, "um,"),
            word(1.5, 2.0, "this"), // 0.5 s pause before
            word(2.0, 2.5, "works."),
            word(7.0, 7.5, "Next"), // 4.5 s without speech
            word(7.5, 8.0, "part."),
        ];
        // One cut in the pause, one inside "this", one after the speech.
        let s = speech(&words, &[1.2, 1.75, 9.0], 30.0);
        assert_eq!(s.words, 6);
        assert_eq!(s.words_per_minute, 12.0);
        assert_eq!(s.pauses_per_minute, 2.0);
        assert_eq!(s.pause_seconds.unwrap().median, 0.5);
        assert_eq!(s.stretches_without_speech, 1);
        assert_eq!(s.filler_words_per_minute, 2.0);
        assert_eq!(s.cuts_between_words, Some(0.5));
    }

    #[test]
    fn framing_finds_punch_ins_and_pull_outs_at_cuts() {
        use crate::faces::{Face, Faces, Sample};
        let face = |h: f64| Face {
            x: 0.4,
            y: 0.2,
            w: h * 0.6,
            h,
            score: 0.9,
        };
        let samples = (0..10)
            .map(|t| Sample {
                t: t as f64,
                faces: match t {
                    0..=2 => vec![face(0.30)],
                    3..=5 => vec![face(0.40)], // punch-in at 2.5
                    6..=7 => vec![face(0.30)], // pull-out at 5.5
                    _ => vec![],               // B-roll from 8
                },
            })
            .collect();
        let faces = Faces {
            recipe: String::new(),
            every: 1.0,
            samples,
        };
        let f = framing(&faces, &[2.5, 5.5, 7.5], 60.0);
        assert_eq!(f.face_on_screen, 0.8);
        assert_eq!(f.punch_ins_per_minute, 1.0);
        assert_eq!(f.pull_outs_per_minute, 1.0);
        assert_eq!(f.framing_changes_at_cuts, Some(1.0));
    }

    #[test]
    fn loudness_is_read_every_tenth_of_a_second_and_pauses_compared_with_speech() {
        use crate::sound_report::parse_loudness;
        let log = "[Parsed_ebur128_0 @ 0x1] t: 0.1 TARGET:-23 LUFS M: -20.0 S:-120.7 I: -20.0 LUFS LRA: 0.0 LU\n\
[Parsed_ebur128_0 @ 0x1] t: 0.2 TARGET:-23 LUFS M: -21.0 S:-120.7 I: -20.0 LUFS LRA: 0.0 LU\n\
[Parsed_ebur128_0 @ 0x1] t: 0.4 TARGET:-23 LUFS M: -38.0 S:-120.7 I: -20.0 LUFS LRA: 0.0 LU\n\
[Parsed_ebur128_0 @ 0x1] Summary:\n\n  Integrated loudness:\n    I:         -16.5 LUFS\n";
        let loud = parse_loudness(log);
        assert_eq!(loud.integrated, Some(-16.5));
        assert_eq!(loud.momentary, vec![-20.0, -20.0, -21.0, -21.0, -38.0]);
        let words = [word(0.0, 0.2, "Hi"), word(1.0, 1.2, "there")];
        let longer = Loudness {
            integrated: Some(-16.5),
            momentary: [vec![-20.0; 3], vec![-38.0; 7], vec![-20.0; 3]].concat(),
            ..Loudness::default()
        };
        let s = sound(&longer, Some(&words));
        assert_eq!(s.speech_lufs, Some(-20.0));
        assert_eq!(s.pauses_lufs, Some(-38.0));
        assert_eq!(s.sound_under_pauses, Some(true));
    }
}

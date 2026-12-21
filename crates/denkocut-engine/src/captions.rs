//! Captions are placed on the *output* timeline, so they always match the cut.

use denkocut_motion::apps;
use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::graphics::{drawings_above, DrawingAbove, BESIDE_TALL};
use crate::model::{CaptionBreak, CaptionSettings, CaptionText, Edit, TimelineSegment};
use crate::project::Project;

/// The person's answer to whether horizontal (16:9) video shows captions,
/// kept on this computer for new projects (`captions --remember`).
pub const SAVED_FILE: &str = "captions.json";

#[derive(Debug, Default, Serialize, Deserialize)]
struct Saved {
    #[serde(default)]
    horizontal: Option<bool>,
}

pub fn saved_horizontal_in(dir: &std::path::Path) -> Option<bool> {
    let text = std::fs::read(dir.join(SAVED_FILE)).ok()?;
    serde_json::from_slice::<Saved>(&text).ok()?.horizontal
}

pub fn save_horizontal_in(dir: &std::path::Path, on: bool) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    crate::util::write_json(
        &dir.join(SAVED_FILE),
        &Saved {
            horizontal: Some(on),
        },
    )
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Cue {
    /// Stable across rebuilds: "c-" and the id of its first word ("c-m1.w12").
    pub id: String,
    pub start: f64,
    pub end: f64,
    /// As shown: case applied, a line break as "\n".
    pub text: String,
    pub words: Vec<String>,
    pub edited: bool,
    /// Where it shows instead of the settings' position, so it doesn't
    /// cover a face: "bottom" or "top".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub position: Option<String>,
    /// Where its middle sits, as a fraction of the frame's height from the
    /// top, when it shows under the face.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub y: Option<f64>,
    /// Empty when written text doesn't match the words one for one.
    #[serde(skip)]
    pub spoken: Vec<(f64, f64)>,
    /// Counted from 0 among its shown words. Empty when written text doesn't
    /// match the words one for one.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub emphasis: Vec<usize>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TimedWord {
    pub id: String,
    pub start: f64,
    pub end: f64,
    pub text: String,
}

/// `segs` are the frame-snapped pieces the render uses, so captions stay on
/// their words after cuts.
pub(crate) fn output_words(
    project: &Project,
    edit: &Edit,
    segs: &[TimelineSegment],
) -> Result<Vec<TimedWord>> {
    let mut words = Vec::new();
    for seg in segs {
        let Some(transcript) = project.transcript_with(edit, &seg.media_id)? else {
            continue;
        };
        let silent = crate::edit::sides_off(edit, crate::model::Side::Sound, &seg.media_id);
        for w in &transcript.words {
            let mid = (w.start + w.end) / 2.0;
            if mid < seg.src_start || mid > seg.src_end {
                continue;
            }
            if silent.iter().any(|(a, b)| mid >= *a && mid <= *b) {
                continue;
            }
            let start = seg.out_at(w.start.max(seg.src_start));
            let end = seg.out_at(w.end.min(seg.src_end));
            words.push(TimedWord {
                id: w.id.clone(),
                start,
                end: end.max(start + 0.05),
                text: w.text.clone(),
            });
        }
    }
    Ok(words)
}

fn cue_of(words: &[TimedWord], id: String, text: String, edited: bool) -> Option<Cue> {
    let (first, last) = (words.first()?, words.last()?);
    Some(Cue {
        id,
        start: first.start,
        end: last.end,
        text,
        words: words.iter().map(|w| w.id.clone()).collect(),
        edited,
        spoken: words.iter().map(|w| (w.start, w.end)).collect(),
        position: None,
        y: None,
        emphasis: Vec::new(),
    })
}

/// Written captions keep their words together, wherever the rest falls,
/// and `breaks` set by hand end a caption after a word or keep the words
/// either side of it in one (up to twice the usual length). While `follow`
/// is on, one whose words have changed since its text was written goes back
/// to the transcript's words.
pub(crate) fn chunk(
    words: &[TimedWord],
    max_words: usize,
    max_chars: Option<usize>,
    written: &[CaptionText],
    breaks: &[CaptionBreak],
    follow: bool,
) -> Vec<Cue> {
    let set_after = |id: &str| breaks.iter().find(|b| b.word == id).map(|b| b.join);
    let max_words = max_words.max(1);
    let mut runs: Vec<(usize, usize, &CaptionText)> = Vec::new();
    for t in written {
        let mut at = words
            .iter()
            .enumerate()
            .filter(|(_, w)| t.words.contains(&w.id))
            .map(|(i, _)| i);
        let Some(a) = at.next() else {
            continue;
        };
        let b = at.next_back().unwrap_or(a);
        let unchanged = words[a..=b].iter().map(|w| &w.id).eq(t.words.iter());
        if (follow && !unchanged) || runs.iter().any(|(x, y, _)| a <= *y && b >= *x) {
            continue;
        }
        runs.push((a, b, t));
    }

    let mut cues: Vec<Cue> = Vec::new();
    let mut current: Vec<TimedWord> = Vec::new();
    let flush = |current: &mut Vec<TimedWord>, cues: &mut Vec<Cue>| {
        let text = current
            .iter()
            .map(|w| w.text.trim())
            .collect::<Vec<_>>()
            .join(" ");
        if let Some(first) = current.first() {
            let id = format!("c-{}", first.id);
            cues.extend(cue_of(current, id, text, false));
        }
        current.clear();
    };
    let mut i = 0;
    while i < words.len() {
        if let Some((a, b, t)) = runs.iter().find(|(a, _, _)| *a == i) {
            flush(&mut current, &mut cues);
            let id = format!("c-{}", t.words.first().map_or("", String::as_str));
            let mut cue = cue_of(&words[*a..=*b], id, t.text.clone(), true);
            if let Some(c) = cue.as_mut() {
                // The highlight follows the words only while the text has
                // as many words as were spoken.
                if t.text.split_whitespace().count() != c.spoken.len() {
                    c.spoken.clear();
                }
            }
            cues.extend(cue);
            i = b + 1;
            continue;
        }
        let w = &words[i];
        if let Some(last) = current.last() {
            let gap = w.start - last.end;
            let text = last.text.trim_end();
            let ends_sentence = text.ends_with(['.', '?', '!']);
            let ends_clause = text.ends_with([',', ';', ':']) && current.len() >= 2;
            let set = set_after(&last.id);
            // Joined by hand: twice the room, and no phrase split inside.
            let scale = if current.iter().any(|x| set_after(&x.id) == Some(true)) {
                2
            } else {
                1
            };
            if set == Some(false) || (set.is_none() && (gap > 0.5 || ends_sentence || ends_clause))
            {
                flush(&mut current, &mut cues);
            } else if set == Some(true) {
                // Joined: the caption carries on.
            } else if scale > 1 {
                if over_limit(&current, w, max_words * 2, max_chars.map(|m| m * 2), 6.0) {
                    flush(&mut current, &mut cues);
                }
            } else if over_limit(&current, w, max_words, max_chars, 3.0) {
                // Full: end at a phrase boundary and carry the rest over.
                let rest = current.split_off(phrase_end(&current, w));
                flush(&mut current, &mut cues);
                current = rest;
                if over_limit(&current, w, max_words, max_chars, 3.0) {
                    flush(&mut current, &mut cues);
                }
            }
        }
        current.push(w.clone());
        i += 1;
    }
    flush(&mut current, &mut cues);

    // Smooth timing: bridge small gaps, give every caption a readable minimum.
    for i in 0..cues.len() {
        let next_start = cues.get(i + 1).map(|c| c.start);
        let cue = &mut cues[i];
        if let Some(ns) = next_start {
            if ns - cue.end < 0.3 {
                cue.end = ns;
            }
        }
        if cue.end - cue.start < 0.6 {
            let wanted = cue.start + 0.6;
            cue.end = match next_start {
                Some(ns) => wanted.min(ns),
                None => wanted,
            };
        }
    }
    cues
}

fn over_limit(
    current: &[TimedWord],
    next: &TimedWord,
    max_words: usize,
    max_chars: Option<usize>,
    seconds: f64,
) -> bool {
    let Some(first) = current.first() else {
        return false;
    };
    let chars: usize = current
        .iter()
        .map(|x| x.text.trim().chars().count() + 1)
        .sum();
    current.len() >= max_words
        || next.end - first.start > seconds
        || max_chars.is_some_and(|m| chars + next.text.trim().chars().count() > m)
}

/// Words that lean on the next one: a caption ending on one reads cut off.
const WEAK: &[&str] = &[
    "a", "an", "the", "of", "to", "in", "on", "at", "for", "with", "from", "by", "into", "onto",
    "and", "or", "but", "nor", "as", "than", "my", "our", "your", "their", "its", "his", "her",
    "this", "these", "those", "is", "are", "was", "were", "be", "will", "would", "can", "could",
];

/// How many of `words` a full caption keeps, `next` being the word after
/// them. It gives up at most half the caption to find a better end.
fn phrase_end(words: &[TimedWord], next: &TimedWord) -> usize {
    let keeps_going = |a: &str, b: &str| {
        // Punctuation already ends a phrase ("time," "40%" "done.").
        if a.ends_with(|c: char| c.is_ascii_punctuation()) {
            return false;
        }
        let capital = |s: &str| s.chars().next().is_some_and(char::is_uppercase);
        WEAK.contains(&a.to_lowercase().as_str())
            || a.chars().any(|c| c.is_ascii_digit())
            || (capital(a) && capital(b))
    };
    let shortest = words.len().div_ceil(2).max(1);
    (shortest..=words.len())
        .rev()
        .find(|&k| {
            let after = words.get(k).unwrap_or(next);
            !keeps_going(words[k - 1].text.trim(), after.text.trim())
        })
        .unwrap_or(words.len())
}

fn font_px(width: u32, height: u32, c: &CaptionSettings) -> f64 {
    let h = height as f64;
    let base = if height > width { h * 0.042 } else { h * 0.058 };
    base * c.size as f64 / 100.0
}

fn chars_per_line(width: u32, height: u32, c: &CaptionSettings) -> usize {
    let em = if c.case == "upper" { 0.68 } else { 0.55 };
    let usable = width as f64 * 0.84;
    ((usable / (font_px(width, height, c) * em)).floor() as usize).max(8)
}

fn two_lines(text: &str) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    if words.len() < 2 {
        return text.to_string();
    }
    let total: usize = words.iter().map(|w| w.chars().count()).sum::<usize>() + words.len() - 1;
    let mut best = (usize::MAX, 1);
    let mut left = 0;
    for k in 1..words.len() {
        left += words[k - 1].chars().count() + usize::from(k > 1);
        let longest = left.max(total - left - 1);
        if longest < best.0 {
            best = (longest, k);
        }
    }
    format!(
        "{}\n{}",
        words[..best.1].join(" "),
        words[best.1..].join(" ")
    )
}

fn shape(text: &str, c: &CaptionSettings) -> String {
    let text = if c.case == "upper" {
        text.to_uppercase()
    } else {
        text.to_string()
    };
    match c.lines {
        1 => text.split_whitespace().collect::<Vec<_>>().join(" "),
        2 if !text.contains('\n') => two_lines(&text),
        _ => text,
    }
}

pub fn build_cues(
    project: &Project,
    edit: &Edit,
    segs: &[TimelineSegment],
    width: u32,
    height: u32,
) -> Result<Vec<Cue>> {
    let words = output_words(project, edit, segs)?;
    let c = &edit.captions;
    let max = c.max_words as usize;
    let max = if height > width {
        max
    } else {
        (max * 2).max(6)
    };
    let line = chars_per_line(width, height, c);
    let (max, chars) = match c.lines {
        1 => (max, Some(line)),
        2 => (max * 2, Some(line * 2)),
        _ => (max, None),
    };
    let end = crate::util::round3(segs.iter().map(|s| s.out_len()).sum());
    let mut cues = chunk(
        &words,
        max,
        chars,
        &edit.caption_texts,
        &edit.caption_breaks,
        c.follow_transcript,
    );
    let picks = c.style == "keywords";
    let mut last_mark = f64::NEG_INFINITY;
    for cue in &mut cues {
        cue.end = cue.end.min(end);
        cue.text = shape(&cue.text, c);
        // Marks show only where the words shown are the words spoken.
        if cue.text.split_whitespace().count() != cue.words.len() {
            continue;
        }
        cue.emphasis = (0..cue.words.len())
            .filter(|&k| edit.emphasis.contains(&cue.words[k]))
            .collect();
        if cue.emphasis.is_empty() && picks && cue.start - last_mark >= KEY_WORD_GAP {
            cue.emphasis = key_words(cue, &words, &edit.emphasis_off);
        }
        if !cue.emphasis.is_empty() {
            last_mark = cue.start;
        }
    }
    cues.retain(|c| c.end > c.start);
    Ok(cues)
}

/// The "keywords" style marks a phrase at most this often, in seconds: about
/// three a minute, and marks set by hand count.
const KEY_WORD_GAP: f64 = 20.0;

/// Words that belong with the number before them ("70 percent", "3 hours").
const UNITS: &[&str] = &[
    "percent",
    "x",
    "times",
    "ms",
    "seconds",
    "second",
    "minutes",
    "minute",
    "hours",
    "hour",
    "days",
    "day",
    "weeks",
    "week",
    "months",
    "month",
    "years",
    "year",
    "k",
    "thousand",
    "million",
    "billion",
    "dollars",
    "users",
    "customers",
    "people",
    "teams",
    "gb",
    "mb",
    "tb",
];

/// What the "keywords" style marks in a caption by itself, as indices of its words.
fn key_words(cue: &Cue, words: &[TimedWord], off: &[String]) -> Vec<usize> {
    let bare = |t: &str| {
        t.trim_matches(|ch: char| !ch.is_alphanumeric())
            .to_lowercase()
    };
    let at: Vec<Option<usize>> = cue
        .words
        .iter()
        .map(|id| words.iter().position(|w| &w.id == id))
        .collect();
    let text = |k: usize| at[k].map(|i| words[i].text.as_str()).unwrap_or("");
    let usable = |k: usize| at[k].is_some() && !off.contains(&cue.words[k]);
    let n = cue.words.len();
    if let Some(k) = (0..n).find(|&k| usable(k) && text(k).chars().any(|ch| ch.is_ascii_digit())) {
        let unit = k + 1 < n && usable(k + 1) && UNITS.contains(&bare(text(k + 1)).as_str());
        return if unit { vec![k, k + 1] } else { vec![k] };
    }
    let sentence_start = |k: usize| match at[k] {
        Some(0) | None => true,
        Some(i) => words[i - 1].text.trim_end().ends_with(['.', '?', '!']),
    };
    let capital = |k: usize| {
        let t = text(k).trim_start_matches(|ch: char| !ch.is_alphanumeric());
        t.chars().next().is_some_and(char::is_uppercase) && !(t == "I" || t.starts_with("I'"))
    };
    let Some(k) = (0..n).find(|&k| usable(k) && capital(k) && !sentence_start(k)) else {
        return Vec::new();
    };
    let mut out = vec![k];
    while out.len() < 3 {
        let last = out[out.len() - 1];
        let next = last + 1;
        if next >= n
            || !usable(next)
            || !capital(next)
            || text(last).ends_with([',', '.', ':', ';', '?', '!'])
        {
            break;
        }
        out.push(next);
    }
    out
}

/// The stretch of the frame's height a caption takes at `position`, as
/// fractions from the top.
fn band(position: &str, (width, height): (u32, u32), c: &CaptionSettings) -> (f64, f64) {
    let h = height as f64;
    let lines = if c.lines == 1 { 1.0 } else { 2.0 };
    let tall = font_px(width, height, c) * 1.25 * lines / h;
    match position {
        "top" => {
            let m = margin_v("top", height > width, h) / h;
            (m, m + tall)
        }
        "middle" => (0.5 - tall / 2.0, 0.5 + tall / 2.0),
        _ => {
            let m = margin_v("bottom", height > width, h) / h;
            (1.0 - m - tall, 1.0 - m)
        }
    }
}

/// Where captions were placed by hand: their middle, as a fraction of the
/// height from the top. None follows `position`.
fn placed((width, height): (u32, u32), c: &CaptionSettings) -> Option<f64> {
    let y = if height > width {
        c.place_vertical
    } else {
        c.place_horizontal
    };
    (y > 0.0).then_some(y / 100.0)
}

pub fn off_faces(
    project: &Project,
    segs: &[TimelineSegment],
    cues: &mut [Cue],
    frame: (u32, u32),
    fit: &str,
    edit: &Edit,
) {
    let c = &edit.captions;
    if placed(frame, c).is_some() {
        return;
    }
    let drawings = drawings_above(project, edit, segs, frame, fit);
    let mut found = Faces::new();
    for cue in cues.iter_mut() {
        let views = views(project, segs, cue, &drawings, frame, fit, &mut found);
        let spots: Vec<Spot> = views.iter().map(|v| v.spot(frame, c)).collect();
        let clear = |s: &&Spot| {
            let place = s.band(frame, c);
            views.iter().all(|v| !v.covered(place))
        };
        match spots.iter().find(clear).or(spots.first()) {
            None | Some(Spot::Asked) => {}
            Some(Spot::Other(other)) => cue.position = Some(other.to_string()),
            Some(Spot::At(y)) => cue.y = Some(*y),
        }
    }
}

struct View {
    face: Option<crate::faces::Face>,
    drawing_above: bool,
}

impl View {
    fn spot(&self, frame: (u32, u32), c: &CaptionSettings) -> Spot {
        match &self.face {
            face if self.drawing_above => spot_under_drawing(face.as_ref(), frame, c),
            Some(face) => spot(face, frame, c),
            None => Spot::Asked,
        }
    }

    fn covered(&self, place: (f64, f64)) -> bool {
        self.face.as_ref().is_some_and(|f| covers(place, f))
    }
}

const GLIMPSE: f64 = 0.3;

/// The longest first.
fn views(
    project: &Project,
    segs: &[TimelineSegment],
    cue: &Cue,
    drawings: &[DrawingAbove],
    frame: (u32, u32),
    fit: &str,
    found: &mut Faces,
) -> Vec<View> {
    let face = face_at(project, segs, cue.start, frame, fit, found);
    let still = View {
        face,
        drawing_above: false,
    };
    let under = |d: &DrawingAbove| cue.end.min(d.to) - cue.start.max(d.from);
    let Some(d) = drawings
        .iter()
        .max_by(|a, b| under(a).total_cmp(&under(b)))
        .filter(|d| under(d) > 0.0)
    else {
        return vec![still];
    };
    let moved = View {
        face: face.map(|f| crate::faces::Face {
            y: f.y + d.down,
            ..f
        }),
        drawing_above: true,
    };
    let (moved_for, still_for) = (under(d), cue.end - cue.start - under(d));
    let mut views = if moved_for >= still_for {
        vec![moved, still]
    } else {
        vec![still, moved]
    };
    if moved_for.min(still_for) < GLIMPSE {
        views.truncate(1);
    }
    views
}

enum Spot {
    /// Where the settings put it.
    Asked,
    Other(&'static str),
    /// Its middle at this fraction of the height ("under-face").
    At(f64),
}

impl Spot {
    fn band(&self, frame: (u32, u32), c: &CaptionSettings) -> (f64, f64) {
        match self {
            Spot::Asked => band(&c.position, frame, c),
            Spot::Other(other) => band(other, frame, c),
            Spot::At(y) => around(*y, frame, c),
        }
    }
}

fn around(y: f64, frame: (u32, u32), c: &CaptionSettings) -> (f64, f64) {
    let (top, bottom) = band("middle", frame, c);
    let half = (bottom - top) / 2.0;
    (y - half, y + half)
}

fn spot_under_drawing(
    face: Option<&crate::faces::Face>,
    frame: (u32, u32),
    c: &CaptionSettings,
) -> Spot {
    let clear =
        |place: (f64, f64)| place.0 >= BESIDE_TALL && face.is_none_or(|f| !covers(place, f));
    let (top, bottom) = band("middle", frame, c);
    let tall = bottom - top;
    let at = |y: f64| Spot::At((y * 1000.0).round() / 1000.0);
    let under = face.map(|f| f.y + f.h + 0.02 + tall / 2.0).filter(|y| {
        let place = around(*y, frame, c);
        place.1 <= lowest(frame) && clear(place)
    });
    match under {
        Some(y) if c.position == "under-face" => at(y),
        _ if clear(band(&c.position, frame, c)) => Spot::Asked,
        Some(y) => at(y),
        None => {
            // Up to 3% onto the drawing's margin, rather than onto the eyes.
            let top = face.map_or(BESIDE_TALL, |f| {
                (f.y + 0.08 * f.h - tall).clamp(BESIDE_TALL - 0.03, BESIDE_TALL)
            });
            at(top + tall / 2.0)
        }
    }
}

fn lowest((width, height): (u32, u32)) -> f64 {
    if apps::cover(f64::from(width), f64::from(height)) {
        apps::BOTTOM
    } else {
        0.93
    }
}

fn spot(face: &crate::faces::Face, frame: (u32, u32), c: &CaptionSettings) -> Spot {
    if c.position == "under-face" && frame.1 > frame.0 {
        let (top, bottom) = band("middle", frame, c);
        let half = (bottom - top) / 2.0;
        let y = (face.y + face.h + half + 0.02).clamp(0.5, 0.65);
        if !covers((y - half, y + half), face) {
            return Spot::At((y * 1000.0).round() / 1000.0);
        }
    }
    if !covers(band(&c.position, frame, c), face) {
        return Spot::Asked;
    }
    let other = if c.position == "top" { "bottom" } else { "top" };
    if covers(band(other, frame, c), face) {
        Spot::Asked
    } else {
        Spot::Other(other)
    }
}

/// The stretch of the frame's height captions take (fractions from the
/// top), as `off_faces` moves them. Graphics keep clear of it.
pub(crate) fn band_with(
    face: Option<&crate::faces::Face>,
    frame: (u32, u32),
    c: &CaptionSettings,
) -> Option<(f64, f64)> {
    if !c.enabled {
        return None;
    }
    if let Some(y) = placed(frame, c) {
        return Some(around(y, frame, c));
    }
    Some(
        face.map_or(Spot::Asked, |f| spot(f, frame, c))
            .band(frame, c),
    )
}

type Faces = std::collections::HashMap<String, Option<crate::faces::Faces>>;

/// The main face of the piece playing at `at` seconds of the output, as a
/// box on the frame (fractions from the top left).
fn face_at(
    project: &Project,
    segs: &[TimelineSegment],
    at: f64,
    frame: (u32, u32),
    fit: &str,
    found: &mut Faces,
) -> Option<crate::faces::Face> {
    let s = segs
        .iter()
        .find(|s| at >= s.out_start - 1e-6 && at < s.out_end)?;
    let item = project.media(&s.media_id).ok()?;
    let face = found
        .entry(s.media_id.clone())
        .or_insert_with(|| crate::faces::cached(project, &s.media_id))
        .as_ref()?
        .main_face(s.src_start, s.src_end)?;
    // Probe's size is already the picture as shown.
    let size = (item.info.width?, item.info.height?);
    Some(crate::faces::in_frame(&face, size, frame, fit))
}

fn covers((top, bottom): (f64, f64), face: &crate::faces::Face) -> bool {
    (bottom.min(face.y + face.h) - top.max(face.y)) > face.h * 0.1
}

fn cue_band(cue: &Cue, frame: (u32, u32), c: &CaptionSettings) -> (f64, f64) {
    if let Some(y) = placed(frame, c).or(cue.y) {
        return around(y, frame, c);
    }
    band(cue.position.as_deref().unwrap_or(&c.position), frame, c)
}

/// The `caption_notes` check (a warning) on the captions as they render.
pub(crate) fn notes(
    project: &Project,
    segs: &[TimelineSegment],
    cues: &[Cue],
    words: &[TimedWord],
    frame: (u32, u32),
    fit: &str,
    edit: &Edit,
) -> crate::check::CheckItem {
    let c = &edit.captions;
    let drawings = drawings_above(project, edit, segs, frame, fit);
    let said: std::collections::HashMap<&str, &str> = words
        .iter()
        .map(|w| (w.id.as_str(), w.text.as_str()))
        .collect();
    let plain = |text: &str| -> Vec<String> {
        text.split_whitespace()
            .map(|w| {
                w.trim_matches(|ch: char| !ch.is_alphanumeric())
                    .to_lowercase()
            })
            .filter(|w| !w.is_empty())
            .collect()
    };
    let mut found = Faces::new();
    let mut notes = Vec::new();
    let (width, height) = (f64::from(frame.0), f64::from(frame.1));
    let phone = apps::cover(width, height);
    let (mut high, mut low) = (false, false);
    for (i, cue) in cues.iter().enumerate() {
        let at = crate::util::clock(cue.start);
        let place = cue_band(cue, frame, c);
        high |= phone && place.0 < margin_v("top", true, 1.0) - 1e-3;
        low |= place.1 > lowest(frame);
        if views(project, segs, cue, &drawings, frame, fit, &mut found)
            .iter()
            .any(|v| v.covered(place))
        {
            notes.push(format!("The caption at {at} covers the face."));
        }
        if cue.edited {
            let spoken: Vec<&str> = cue
                .words
                .iter()
                .filter_map(|id| said.get(id.as_str()).copied())
                .collect();
            if plain(&cue.text) != plain(&spoken.join(" ")) {
                notes.push(format!(
                    "The caption at {at} says something other than the words spoken under it."
                ));
            }
        }
        let last = cue.text.split_whitespace().last().unwrap_or("");
        let runs_on = cues.get(i + 1).is_some_and(|n| n.start - cue.end < 0.3);
        if runs_on && WEAK.contains(&last.to_lowercase().as_str()) {
            notes.push(format!("The caption at {at} ends on \"{last}\"."));
        }
        let lines: Vec<usize> = cue
            .text
            .lines()
            .map(|l| l.split_whitespace().count())
            .collect();
        if lines.len() > 1 && lines.contains(&1) && lines.iter().sum::<usize>() >= 3 {
            notes.push(format!("The caption at {at} leaves one word on a line."));
        }
    }
    let phrases = |q: &Cue| {
        q.emphasis
            .iter()
            .enumerate()
            .filter(|(i, &k)| *i == 0 || q.emphasis[i - 1] + 1 != k)
            .count()
    };
    for q in cues.iter().filter(|q| phrases(q) > 1) {
        notes.push(format!(
            "The caption at {} emphasizes more than one phrase.",
            crate::util::clock(q.start)
        ));
    }
    let marked: usize = cues.iter().map(phrases).sum();
    let minutes = (cues.last().map_or(0.0, |q| q.end) / 60.0).max(1.0);
    if marked as f64 / minutes > 3.5 {
        notes.push(format!(
            "{marked} emphasized phrases in {:.0} min: about three a minute keeps each one standing out.",
            minutes
        ));
    }
    if phone && (high || low) {
        notes.push(format!(
            "Captions sit in the {} of the frame, where TikTok, Reels and Shorts put their own text and buttons.",
            if low { "lowest 19%" } else { "top 12%" }
        ));
    } else if low {
        notes.push(
            "Captions sit in the lowest 7% of the frame, where players and platforms cover them."
                .into(),
        );
    }
    let short = cues.iter().filter(|q| q.end - q.start < 0.8).count();
    if cues.len() >= 6 && short * 3 > cues.len() {
        notes.push(format!(
            "{short} of {} captions are on screen under 0.8 s: more words per caption read easier.",
            cues.len()
        ));
    }
    let detail = if notes.is_empty() {
        "Captions are clear of faces, say what's said, end on whole phrases and stay long enough to read.".to_string()
    } else {
        let mut shown: Vec<String> = notes.iter().take(5).cloned().collect();
        if notes.len() > 5 {
            shown.push(format!("And {} more.", notes.len() - 5));
        }
        shown.join(" ")
    };
    crate::check::CheckItem {
        name: "caption_notes".into(),
        passed: notes.is_empty(),
        severity: "warning".into(),
        detail,
    }
}

fn srt_time(t: f64) -> String {
    let ms = (t.max(0.0) * 1000.0).round() as u64;
    format!(
        "{:02}:{:02}:{:02},{:03}",
        ms / 3_600_000,
        (ms / 60_000) % 60,
        (ms / 1000) % 60,
        ms % 1000
    )
}

fn ass_time(t: f64) -> String {
    let cs = (t.max(0.0) * 100.0).round() as u64;
    format!(
        "{}:{:02}:{:02}.{:02}",
        cs / 360_000,
        (cs / 6000) % 60,
        (cs / 100) % 60,
        cs % 100
    )
}

pub fn to_srt(cues: &[Cue]) -> String {
    let mut out = String::new();
    for (i, c) in cues.iter().enumerate() {
        out.push_str(&format!(
            "{}\n{} --> {}\n{}\n\n",
            i + 1,
            srt_time(c.start),
            srt_time(c.end),
            c.text
        ));
    }
    out
}

/// Text that can't start an ASS override block.
fn ass_escape(text: &str) -> String {
    text.replace('\\', "/").replace('{', "(").replace('}', ")")
}

/// An ASS colour override value (`&HBBGGRR&`) for a highlight colour name.
fn highlight_bgr(name: &str) -> &'static str {
    match name {
        "white" => "&HFFFFFF&",
        "green" => "&H84DC3D&",
        "cyan" => "&HEED322&",
        _ => "&H00D4FF&",
    }
}

/// A "#rrggbb" or "#rrggbbaa" colour as ASS takes it: blue, green, red, and
/// how clear it is (0 solid, 255 clear). `None` for anything else.
fn ass_colour(hex: &str) -> Option<([u8; 3], u8)> {
    let d = hex.strip_prefix('#')?;
    if !matches!(d.len(), 6 | 8) || !d.is_ascii() {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(&d[i..i + 2], 16).ok();
    let alpha = if d.len() == 8 { byte(6)? } else { 255 };
    Some(([byte(4)?, byte(2)?, byte(0)?], 255 - alpha))
}

/// A colour for the style line, `&HAABBGGRR`; `fallback` when `hex` isn't one.
fn style_colour(hex: &str, fallback: &str) -> String {
    ass_colour(hex)
        .or_else(|| ass_colour(fallback))
        .map(|([b, g, r], a)| format!("&H{a:02X}{b:02X}{g:02X}{r:02X}"))
        .unwrap_or_default()
}

/// The text's colour for an override tag, `&HBBGGRR&`: white, but the
/// chosen colour in the boxed style.
fn text_bgr(c: &CaptionSettings) -> String {
    match ass_colour(&c.box_text_color) {
        Some(([b, g, r], _)) if c.style == "boxed" => format!("&H{b:02X}{g:02X}{r:02X}&"),
        _ => "&HFFFFFF&".into(),
    }
}

pub fn lights_words(c: &CaptionSettings) -> bool {
    c.highlight_word || c.style == "highlight"
}

fn ass_text(
    text: &str,
    k: Option<usize>,
    marked: &[usize],
    emphasis: &str,
    c: &CaptionSettings,
) -> String {
    if k.is_none() && marked.is_empty() {
        return ass_escape(text).replace('\n', "\\N");
    }
    let lit = highlight_bgr(&c.highlight_color);
    let text_colour = text_bgr(c);
    // White on white wouldn't show: the other words go grey instead.
    let base = if k.is_some() && c.highlight_color == "white" && text_colour == "&HFFFFFF&" {
        "&HB4B4B4&".to_string()
    } else {
        text_colour.clone()
    };
    let mut n = 0;
    let lines: Vec<String> = text
        .split('\n')
        .map(|line| {
            line.split_whitespace()
                .map(|word| {
                    let word = ass_escape(word);
                    let colour = if Some(n) == k {
                        Some(lit)
                    } else if marked.contains(&n) {
                        Some(emphasis)
                    } else {
                        None
                    };
                    let out = match colour {
                        Some(colour) => format!("{{\\1c{colour}}}{word}{{\\1c{base}}}"),
                        None => word,
                    };
                    n += 1;
                    out
                })
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect();
    let joined = lines.join("\\N");
    if base == text_colour {
        joined
    } else {
        format!("{{\\1c{base}}}{joined}")
    }
}

fn margin_v(position: &str, vertical: bool, h: f64) -> f64 {
    match (position, vertical) {
        ("top", true) => h * 0.12,
        (_, true) => h * 0.24,
        (_, false) => h * 0.10,
    }
}

/// The ASS alignment (numpad) of a position.
fn alignment(position: &str) -> u32 {
    match position {
        "top" => 8,
        "middle" => 5,
        _ => 2,
    }
}

/// "highlight" and "keywords" look like "outline". The older names still
/// read: "clean" and "minimal" as "shadow", "bold" as "outline".
pub fn to_ass(cues: &[Cue], width: u32, height: u32, c: &CaptionSettings) -> String {
    to_ass_with(cues, width, height, c, &Lettering::default())
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Lettering {
    pub family: Option<String>,
    /// To hand to libass.
    pub file: Option<std::path::PathBuf>,
    /// "#rrggbb".
    pub accent: Option<String>,
}

/// A font file whose family can't be read (only .ttf and .otf are) leaves Arial.
pub fn lettering(c: &CaptionSettings) -> Lettering {
    let Some(kit) = crate::brand::load().ok().flatten() else {
        return Lettering::default();
    };
    let mut out = Lettering {
        accent: kit.colors.first().cloned(),
        ..Lettering::default()
    };
    if c.font != "brand" {
        return out;
    }
    match (kit.font_file(), &kit.font) {
        (Some(file), _) => {
            let file = std::path::PathBuf::from(file);
            if let Ok(family) = denkocut_motion::font_family(&file) {
                out.family = Some(family);
                out.file = Some(file);
            }
        }
        (None, Some(name)) => out.family = Some(name.clone()),
        (None, None) => {}
    }
    out
}

/// Half a frame early: FFmpeg's clock can read just under a frame's time, which
/// would show a caption a frame late.
pub(crate) fn on_frames(cues: &[Cue], frames: std::ops::Range<i64>, fps: u32) -> Vec<Cue> {
    let fps = fps as f64;
    // Cue times are rounded to the millisecond, some just past their frame.
    let frame = |t: f64| ((t - 0.0006) * fps).ceil() as i64;
    let local = |t: f64| ((frame(t) - frames.start) as f64 - 0.5) / fps;
    cues.iter()
        .filter(|c| frame(c.end) > frames.start && frame(c.start) < frames.end)
        .map(|c| Cue {
            start: local(c.start),
            end: local(c.end),
            spoken: c
                .spoken
                .iter()
                .map(|(a, b)| (local(*a), local(*b)))
                .collect(),
            ..c.clone()
        })
        .collect()
}

pub fn to_ass_with(
    cues: &[Cue],
    width: u32,
    height: u32,
    c: &CaptionSettings,
    lettering: &Lettering,
) -> String {
    let family = lettering.family.as_deref().unwrap_or("Arial");
    let emphasis = [
        Some(c.emphasis_color.as_str()),
        lettering.accent.as_deref(),
        Some("#ffd400"),
    ]
    .into_iter()
    .flatten()
    .find_map(ass_colour)
    .map(|([b, g, r], _)| format!("&H{b:02X}{g:02X}{r:02X}&"))
    .unwrap_or_default();
    let vertical = height > width;
    let h = height as f64;
    let font_size = font_px(width, height, c).round() as u32;
    let style_margin = margin_v(&c.position, vertical, h).round() as u32;
    let alignment_n = alignment(&c.position);
    // Lines still wrap within the side margins.
    let at = placed((width, height), c)
        .map(|y| format!("{{\\an5\\pos({},{})}}", width / 2, (y * h).round() as u32));
    let margin_h = (width as f64 * 0.08).round() as u32;
    let f = font_size as f64;
    let mut primary = "&H00FFFFFF".to_string();
    // Tags every caption starts with: a boxed caption's horizontal shadow
    // offset, which widens its box, or the blur that softens a shadow.
    let widen: String;
    // Weight, outline colour, back colour, border style, outline, shadow.
    let (bold, outline_colour, back_colour, border, outline, shadow) = match c.style.as_str() {
        // A wide, mostly see-through outline blurred all the way makes a
        // soft shadow. Only the outline blurs, so the letters stay sharp.
        "shadow" | "clean" | "minimal" => {
            let spread = (f * 0.12).round().max(2.0) as u32;
            widen = format!("{{\\blur{}}}", (f * 0.1).round().max(1.0));
            (-1, "&H60000000", "&HFF000000".to_string(), 1, spread, 0)
        }
        // Border style 4 (libass, since 0.12) draws one box behind all of a
        // caption's lines: their em boxes, grown by the outline width all
        // round and by the shadow offset again at each side, which leaves
        // about the same space round the letters both ways. (Style 3 boxes
        // each line on its own, and a line's padding runs over the next
        // one's.)
        "boxed" => {
            let pad = (f * 0.12).round().max(1.0) as u32;
            primary = style_colour(&c.box_text_color, "#ffffff");
            widen = format!("{{\\xshad{pad}\\yshad0}}");
            (
                0,
                "&HFF000000",
                style_colour(&c.box_color, "#000000a6"),
                4,
                pad,
                0,
            )
        }
        _ => {
            let outline = (f * 0.055).round().max(2.0) as u32;
            let drop = (f * 0.04).round().max(1.0) as u32;
            widen = format!("{{\\blur{}}}", (f * 0.02).round().max(1.0));
            (-1, "&H00000000", "&H80000000".to_string(), 1, outline, drop)
        }
    };
    let mut out = format!(
        "[Script Info]\nScriptType: v4.00+\nPlayResX: {width}\nPlayResY: {height}\nWrapStyle: 0\nScaledBorderAndShadow: yes\n\n\
         [V4+ Styles]\n\
         Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\n\
         Style: Default,{family},{font_size},{primary},&H000000FF,{outline_colour},{back_colour},{bold},0,0,0,100,100,0,0,{border},{outline},{shadow},{alignment_n},{margin_h},{margin_h},{style_margin},1\n\n\
         [Events]\n\
         Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n"
    );
    for cue in cues {
        let (lead, mv) = match (&at, &cue.position) {
            (Some(at), _) => (at.clone(), 0),
            (None, _) if cue.y.is_some() => (
                format!(
                    "{{\\an5\\pos({},{})}}",
                    width / 2,
                    (cue.y.unwrap_or(0.5) * h).round() as u32
                ),
                0,
            ),
            (None, Some(p)) => (
                format!("{{\\an{}}}", alignment(p)),
                margin_v(p, vertical, h).round() as u32,
            ),
            (None, None) => (String::new(), 0),
        };
        let lead = format!("{lead}{widen}");
        let line = |start: f64, end: f64, text: &str| {
            format!(
                "Dialogue: 0,{},{},Default,,0,0,{mv},,{lead}{text}\n",
                ass_time(start),
                ass_time(end)
            )
        };
        if !lights_words(c) || cue.spoken.is_empty() {
            out.push_str(&line(
                cue.start,
                cue.end,
                &ass_text(&cue.text, None, &cue.emphasis, &emphasis, c),
            ));
            continue;
        }
        // One event per word: the same text with that word coloured, from
        // when it's spoken until the next one is.
        let n = cue.spoken.len();
        for k in 0..n {
            let start = if k == 0 { cue.start } else { cue.spoken[k].0 };
            let end = cue.spoken.get(k + 1).map_or(cue.end, |s| s.0);
            let (start, end) = (start.max(cue.start), end.min(cue.end));
            if end > start {
                out.push_str(&line(
                    start,
                    end,
                    &ass_text(&cue.text, Some(k), &cue.emphasis, &emphasis, c),
                ));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Author, Event, Operation, SourcePoint};

    fn tw(text: &str, start: f64, end: f64) -> TimedWord {
        TimedWord {
            id: format!("m1.{text}"),
            start,
            end,
            text: text.into(),
        }
    }

    fn texts(cues: &[Cue]) -> Vec<&str> {
        cues.iter().map(|c| c.text.as_str()).collect()
    }

    #[test]
    fn chunks_by_word_count_gap_and_sentence() {
        let words = vec![
            tw("Hello", 0.0, 0.3),
            tw("everyone.", 0.35, 0.8),
            tw("Today", 0.9, 1.1),
            tw("we", 1.15, 1.3),
            tw("edit", 1.35, 1.6),
            tw("video", 1.65, 2.0),
            tw("fast", 3.0, 3.3),
        ];
        let cues = chunk(&words, 3, None, &[], &[], true);
        assert_eq!(
            texts(&cues),
            vec!["Hello everyone.", "Today we edit", "video", "fast"]
        );
        assert_eq!(cues[0].end, cues[1].start);
        assert_eq!(cues[1].id, "c-m1.Today");
        assert_eq!(cues[1].words, vec!["m1.Today", "m1.we", "m1.edit"]);
        assert!(!cues[1].edited);
    }

    /// Words 0.3 s apart with no pauses, so only the phrase rules break them.
    fn spoken(text: &str) -> Vec<TimedWord> {
        text.split(' ')
            .enumerate()
            .map(|(i, w)| tw(w, i as f64 * 0.3, i as f64 * 0.3 + 0.25))
            .collect()
    }

    #[test]
    fn a_caption_ends_at_a_comma_once_it_has_two_words() {
        let cues = chunk(
            &spoken("So, if you want to, you can ship today"),
            6,
            None,
            &[],
            &[],
            true,
        );
        assert_eq!(
            texts(&cues),
            vec!["So, if you want to,", "you can ship today"]
        );
    }

    #[test]
    fn a_full_caption_doesnt_end_on_a_weak_word() {
        let cues = chunk(
            &spoken("we shipped it to the team today"),
            4,
            None,
            &[],
            &[],
            true,
        );
        assert_eq!(texts(&cues), vec!["we shipped it", "to the team today"]);
    }

    #[test]
    fn a_number_stays_with_the_word_after_it() {
        let cues = chunk(
            &spoken("it cuts load time by 40 percent"),
            6,
            None,
            &[],
            &[],
            true,
        );
        assert_eq!(texts(&cues), vec!["it cuts load time", "by 40 percent"]);
    }

    #[test]
    fn a_name_in_capitals_stays_in_one_caption() {
        let cues = chunk(
            &spoken("we moved to Claude Code last week"),
            4,
            None,
            &[],
            &[],
            true,
        );
        assert!(
            texts(&cues).iter().any(|t| t.contains("Claude Code")),
            "{:?}",
            texts(&cues)
        );
    }

    #[test]
    fn a_full_caption_gives_up_at_most_half_its_words() {
        let cues = chunk(&spoken("of the and to of the"), 4, None, &[], &[], true);
        assert_eq!(texts(&cues), vec!["of the and to", "of the"]);
    }

    #[test]
    fn a_character_limit_breaks_captions_that_would_be_too_wide() {
        let words = vec![
            tw("internationalisation", 0.0, 0.3),
            tw("is", 0.35, 0.5),
            tw("long", 0.55, 0.8),
        ];
        let cues = chunk(&words, 4, Some(22), &[], &[], true);
        assert_eq!(texts(&cues), vec!["internationalisation", "is long"]);
    }

    fn written(words: &[&str], text: &str) -> CaptionText {
        CaptionText {
            at: SourcePoint {
                media_id: "m1".into(),
                time: 0.0,
            },
            words: words.iter().map(|w| w.to_string()).collect(),
            text: text.into(),
        }
    }

    #[test]
    fn written_text_keeps_its_words_together_and_its_time() {
        let words = vec![
            tw("a", 0.0, 0.3),
            tw("b", 0.35, 0.6),
            tw("c", 0.65, 0.9),
            tw("d", 0.95, 1.2),
            tw("e", 1.25, 1.5),
        ];
        let t = written(&["m1.b", "m1.c", "m1.d"], "Bee see dee");
        let cues = chunk(&words, 2, None, std::slice::from_ref(&t), &[], true);
        assert_eq!(texts(&cues), vec!["a", "Bee see dee", "e"]);
        let edited = &cues[1];
        assert!(edited.edited);
        assert_eq!(edited.id, "c-m1.b");
        assert_eq!(edited.start, 0.35);
        assert_eq!(edited.spoken.len(), 3, "three words, three highlights");

        let cut: Vec<TimedWord> = words.iter().filter(|w| w.text != "c").cloned().collect();
        let follow = chunk(&cut, 2, None, std::slice::from_ref(&t), &[], true);
        assert!(follow.iter().all(|c| !c.edited), "{follow:?}");
        let keep = chunk(&cut, 2, None, std::slice::from_ref(&t), &[], false);
        let kept = keep.iter().find(|c| c.edited).expect("written caption");
        assert_eq!(kept.text, "Bee see dee");
        assert_eq!(kept.id, "c-m1.b");
        assert_eq!(kept.words, vec!["m1.b", "m1.d"]);
        assert!(
            kept.spoken.is_empty(),
            "three words of text over two spoken"
        );
    }

    /// A project on disk with one 60 s clip at 30 fps and a word every
    /// 0.5 s, at times that don't sit on the frame grid.
    fn project_with_words(name: &str) -> Project {
        use crate::model::{default_targets, MediaItem, MediaKind, Transcript, Word};
        use crate::project::ProjectFile;
        let root = std::env::temp_dir().join(format!("denkocut-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let project = Project {
            dir: root.join(crate::project::PROJECT_DIR),
            root,
            file: ProjectFile {
                format_version: 1,
                name: name.into(),
                engine_version: String::new(),
                created: String::new(),
                media: vec![MediaItem {
                    id: "m1".into(),
                    path: "a.mp4".into(),
                    fingerprint: String::new(),
                    kind: MediaKind::Video,
                    starts_left_out: false,
                    info: crate::probe::MediaInfo {
                        duration: 60.0,
                        has_video: true,
                        has_audio: true,
                        fps: Some(30.0),
                        ..Default::default()
                    },
                }],
                targets: default_targets(),
                current_version: None,
                default_crossfade_frames: None,
                agents_see_stills: false,
            },
        };
        let words = (0..120)
            .map(|i| Word {
                id: format!("m1.w{i}"),
                start: i as f64 * 0.5 + 0.013,
                end: i as f64 * 0.5 + 0.31,
                text: format!("w{i}"),
            })
            .collect();
        project
            .save_transcript(&Transcript {
                media_id: "m1".into(),
                language: None,
                model: String::new(),
                words,
            })
            .unwrap();
        project
    }

    #[test]
    fn captions_stay_on_their_words_after_many_cuts() {
        use crate::model::Removal;
        let project = project_with_words("caption-drift");
        let mut edit = crate::edit::base_edit(&project.file.media);
        // Ten cuts of a little over a second, none on the frame grid.
        for k in 0..10 {
            let start = 3.0 + k as f64 * 5.0 + 0.343;
            edit.removed.push(Removal {
                op_id: format!("p{k}"),
                media_id: "m1".into(),
                start,
                end: start + 1.017,
                label: "manual".into(),
                gap: false,
            });
        }
        let segs = crate::render::segments(&project, &edit);
        let transcript = project.transcript("m1").unwrap().unwrap();
        let rendered: Vec<f64> = transcript
            .words
            .iter()
            .filter_map(|w| {
                let mid = (w.start + w.end) / 2.0;
                segs.iter()
                    .find(|s| mid >= s.src_start && mid <= s.src_end)
                    .map(|s| s.out_at(w.start.max(s.src_start)))
            })
            .collect();
        let cues = build_cues(&project, &edit, &segs, 1080, 1920).unwrap();
        assert!(cues.len() > 20);
        for c in &cues {
            let off = rendered
                .iter()
                .map(|t| (t - c.start).abs())
                .fold(f64::INFINITY, f64::min);
            assert!(
                off <= 1.0 / 30.0,
                "cue {:?} is {off:.3} s from its word",
                c.text
            );
        }
        let _ = std::fs::remove_dir_all(&project.root);
    }

    #[test]
    fn upper_case_and_two_lines_shape_the_text_and_the_srt_is_plain() {
        let project = project_with_words("caption-shape");
        let mut edit = crate::edit::base_edit(&project.file.media);
        edit.captions.case = "upper".into();
        edit.captions.lines = 2;
        let segs = crate::render::segments(&project, &edit);
        let cues = build_cues(&project, &edit, &segs, 1080, 1920).unwrap();
        assert_eq!(cues[0].text, "W0 W1 W2\nW3 W4 W5");
        let srt = to_srt(&cues);
        assert!(srt.contains("W0 W1 W2\nW3 W4 W5\n\n"), "{srt:.120}");
        assert!(!srt.contains('{') && !srt.contains("\\N"));
        let ass = to_ass(&cues, 1080, 1920, &edit.captions);
        assert!(ass.contains(",,{\\blur2}W0 W1 W2\\NW3 W4 W5\n"), "{ass}");
        let _ = std::fs::remove_dir_all(&project.root);
    }

    #[test]
    fn time_formats() {
        assert_eq!(srt_time(3725.5), "01:02:05,500");
        assert_eq!(ass_time(65.43), "0:01:05.43");
    }

    fn cue(text: &str, start: f64, end: f64) -> Cue {
        Cue {
            start,
            end,
            text: text.into(),
            ..Cue::default()
        }
    }

    #[test]
    fn notes_flag_rewritten_text_weak_endings_lone_words_low_text_and_short_captions() {
        let project = project_with_words("caption-notes");
        let words = vec![
            tw("we", 0.0, 0.2),
            tw("ship", 0.3, 0.5),
            tw("today.", 0.6, 0.9),
        ];
        let mut rewritten = cue("we sell today", 0.0, 0.9);
        rewritten.edited = true;
        rewritten.words = vec!["m1.we".into(), "m1.ship".into(), "m1.today.".into()];
        let mut cues = vec![
            rewritten,
            cue("it runs on the", 1.0, 1.5),
            cue(
                "phones and
laptops",
                1.5,
                2.0,
            ),
            cue("fast", 2.1, 2.5),
            cue("every", 2.6, 3.0),
            cue("day", 3.1, 3.5),
        ];
        let edit = crate::edit::base_edit(&project.file.media);
        let check = notes(&project, &[], &cues, &words, (1920, 1080), "fill", &edit);
        assert!(!check.passed);
        assert_eq!(check.severity, "warning");
        for expected in [
            "at 0:00.00 says something other",
            "at 0:01.00 ends on \"the\"",
            "at 0:01.50 leaves one word on a line",
            "under 0.8 s",
        ] {
            assert!(
                check.detail.contains(expected),
                "{expected}: {}",
                check.detail
            );
        }
        assert!(!check.detail.contains("lowest 7%"), "{}", check.detail);
        let mut low = edit.clone();
        low.captions.place_horizontal = 95.0;
        assert!(
            notes(&project, &[], &cues, &words, (1920, 1080), "fill", &low)
                .detail
                .contains("lowest 7%")
        );
        cues.clear();
        cues.push(cue("we ship today.", 0.0, 1.2));
        let clean = notes(&project, &[], &cues, &words, (1920, 1080), "fill", &edit);
        assert!(clean.passed, "{}", clean.detail);
    }

    #[test]
    fn notes_flag_captions_placed_under_a_phone_apps_text_and_buttons() {
        let project = project_with_words("caption-notes-apps");
        let cues = vec![cue("we ship today.", 0.0, 1.2)];
        let at = |place_vertical: f64, position: &str, frame: (u32, u32)| {
            let mut edit = crate::edit::base_edit(&project.file.media);
            edit.captions.place_vertical = place_vertical;
            edit.captions.position = position.into();
            notes(&project, &[], &cues, &[], frame, "fill", &edit)
        };
        let phone = (1080, 1920);
        assert!(at(85.0, "bottom", phone).detail.contains("lowest 19%"));
        assert!(at(5.0, "bottom", phone).detail.contains("top 12%"));
        for own_place in ["top", "middle", "bottom", "under-face"] {
            let check = at(0.0, own_place, phone);
            assert!(check.passed, "{own_place}: {}", check.detail);
        }
        assert!(at(85.0, "bottom", (1080, 1350)).passed);
    }

    #[test]
    fn vertical_captions_sit_a_little_under_the_face() {
        let mut project = project_with_words("caption-under-face");
        project.file.media[0].info.width = Some(1080);
        project.file.media[0].info.height = Some(1920);
        let edit = crate::edit::base_edit(&project.file.media);
        let segs = crate::render::segments(&project, &edit);
        let c = CaptionSettings::default();
        assert_eq!(c.position, "under-face");
        let place = |face_y: f64, frame: (u32, u32)| {
            let faces = crate::faces::Faces {
                recipe: "faces-2".into(),
                every: 1.0,
                samples: vec![crate::faces::Sample {
                    t: 1.0,
                    faces: vec![crate::faces::Face {
                        x: 0.4,
                        y: face_y,
                        w: 0.2,
                        h: 0.2,
                        score: 0.9,
                    }],
                }],
            };
            std::fs::create_dir_all(project.dir.join("index")).unwrap();
            std::fs::write(
                project.dir.join("index").join("faces-m1-.json"),
                serde_json::to_string(&faces).unwrap(),
            )
            .unwrap();
            let mut cues = vec![cue("Hi", 0.0, 1.0)];
            off_faces(&project, &segs, &mut cues, frame, "fill", &edit);
            (cues[0].y, cues[0].position.clone())
        };
        assert_eq!(place(0.2, (1080, 1920)), (Some(0.5), None));
        let (y, _) = place(0.35, (1080, 1920));
        assert!(y.is_some_and(|y| y > 0.6 && y < 0.65), "{y:?}");
        // So low that even 65% would cover it: the bottom covers it too, so the top.
        assert_eq!(place(0.5, (1080, 1920)), (None, Some("top".into())));
        assert_eq!(place(0.2, (1920, 1080)).0, None);
        let mut under = cue("Hi", 0.0, 1.0);
        under.y = Some(0.5);
        assert!(to_ass(&[under], 1080, 1920, &c).contains(",,{\\an5\\pos(540,960)}"));
        let _ = std::fs::remove_dir_all(&project.root);
    }

    #[test]
    fn a_caption_ends_or_carries_on_where_it_was_set_by_hand() {
        let texts = |cues: Vec<Cue>| cues.into_iter().map(|c| c.text).collect::<Vec<_>>();
        let words = spoken("we shipped it to the team today");
        let end = CaptionBreak {
            word: words[2].id.clone(),
            join: false,
        };
        assert_eq!(
            texts(chunk(&words, 6, None, &[], &[end], true)),
            ["we shipped it", "to the team today"]
        );
        let words = spoken("So, if you want to, you can ship today");
        let join = CaptionBreak {
            word: words[4].id.clone(),
            join: true,
        };
        assert_eq!(
            texts(chunk(&words, 6, None, &[], &[join], true)),
            ["So, if you want to, you can ship today"]
        );
    }

    #[test]
    fn the_keywords_style_picks_a_number_or_a_name_now_and_then() {
        let timed = |texts: &[&str]| -> Vec<TimedWord> {
            texts
                .iter()
                .enumerate()
                .map(|(i, t)| TimedWord {
                    id: format!("m1.w{i}"),
                    start: i as f64 * 0.4,
                    end: i as f64 * 0.4 + 0.3,
                    text: t.to_string(),
                })
                .collect()
        };
        let pick = |words: &[TimedWord], from: usize, to: usize, off: &[&str]| {
            let cue = cue_of(&words[from..to], "c".into(), String::new(), false).unwrap();
            let off: Vec<String> = off.iter().map(|s| s.to_string()).collect();
            key_words(&cue, words, &off)
        };
        let words = timed(&[
            "we",
            "cut",
            "it",
            "by",
            "70",
            "percent",
            "with",
            "DenkoCut.",
        ]);
        assert_eq!(pick(&words, 2, 8, &[]), [2, 3]);
        let words = timed(&["So", "I", "asked", "Claude", "Code", "for", "it."]);
        assert_eq!(pick(&words, 0, 7, &[]), [3, 4]);
        assert_eq!(pick(&words, 0, 3, &[]), Vec::<usize>::new());
        assert_eq!(pick(&words, 0, 7, &["m1.w3"]), [4]);

        let project = project_with_words("caption-keywords");
        let mut transcript = project.transcript("m1").unwrap().unwrap();
        for w in transcript.words.iter_mut() {
            let i: usize = w.id[4..].parse().unwrap();
            if i % 6 == 3 {
                w.text = format!("{i}");
            }
        }
        project.save_transcript(&transcript).unwrap();
        let mut edit = crate::edit::base_edit(&project.file.media);
        edit.captions.style = "keywords".into();
        let segs = crate::render::segments(&project, &edit);
        let cues = build_cues(&project, &edit, &segs, 1080, 1920).unwrap();
        let marked: Vec<&Cue> = cues.iter().filter(|c| !c.emphasis.is_empty()).collect();
        assert_eq!(marked.len(), 3, "60 s of words, one pick each 20 s");
        assert!(marked
            .windows(2)
            .all(|p| p[1].start - p[0].start >= KEY_WORD_GAP));
        edit.emphasis = vec![marked[0].words[0].clone()];
        let cues = build_cues(&project, &edit, &segs, 1080, 1920).unwrap();
        let first = cues.iter().find(|c| !c.emphasis.is_empty()).unwrap();
        assert_eq!(first.emphasis, [0], "the hand mark, not a pick beside it");
        let lit = CaptionSettings {
            style: "highlight".into(),
            ..CaptionSettings::default()
        };
        let outline = CaptionSettings::default();
        let ass = to_ass(&cues[..1], 1080, 1920, &lit);
        assert_eq!(
            style_line(&ass),
            style_line(&to_ass(&cues[..1], 1080, 1920, &outline))
        );
        assert!(ass.matches("Dialogue:").count() > 1, "{ass}");
    }

    #[test]
    fn marked_words_show_in_the_emphasis_colour() {
        let project = project_with_words("caption-emphasis");
        let mut edit = crate::edit::base_edit(&project.file.media);
        edit.emphasis = vec!["m1.w1".into()];
        let segs = crate::render::segments(&project, &edit);
        let cues = build_cues(&project, &edit, &segs, 1080, 1920).unwrap();
        assert_eq!(cues[0].emphasis, [1]);
        let ass = to_ass(&cues[..1], 1080, 1920, &edit.captions);
        assert!(
            ass.contains("w0 {\\1c&H00D4FF&}w1{\\1c&HFFFFFF&} w2"),
            "{ass}"
        );
        let red = CaptionSettings {
            emphasis_color: "#ff0000".into(),
            ..edit.captions.clone()
        };
        let brand = Lettering {
            family: Some("Inter".into()),
            file: None,
            accent: Some("#00ff00".into()),
        };
        let ass = to_ass_with(&cues[..1], 1080, 1920, &red, &brand);
        assert!(ass.contains("{\\1c&H0000FF&}w1"), "{ass}");
        assert!(
            style_line(&ass).starts_with("Style: Default,Inter,"),
            "{ass}"
        );
        let ass = to_ass_with(&cues[..1], 1080, 1920, &edit.captions, &brand);
        assert!(ass.contains("{\\1c&H00FF00&}w1"), "{ass}");
        let mut busy = cues.clone();
        busy[0].emphasis = vec![0, 2];
        let check = notes(&project, &segs, &busy, &[], (1080, 1920), "fill", &edit);
        assert!(
            check.detail.contains("more than one phrase"),
            "{}",
            check.detail
        );
        for q in busy.iter_mut() {
            q.emphasis = vec![0];
        }
        let check = notes(&project, &segs, &busy, &[], (1080, 1920), "fill", &edit);
        assert!(
            check.detail.contains("about three a minute"),
            "{}",
            check.detail
        );
        let _ = std::fs::remove_dir_all(&project.root);
    }

    fn style_line(ass: &str) -> &str {
        ass.lines()
            .find(|l| l.starts_with("Style: "))
            .expect("a style")
    }

    #[test]
    fn ass_has_style_and_escapes_braces() {
        let ass = to_ass(
            &[cue("a {b}", 0.0, 1.0)],
            1080,
            1920,
            &CaptionSettings::default(),
        );
        assert!(ass.contains("PlayResY: 1920"));
        assert!(ass.contains("Dialogue: 0,0:00:00.00,0:00:01.00,Default,,0,0,0,,{\\blur2}a (b)"));
    }

    #[test]
    fn older_styles_render_as_the_styles_they_became() {
        let header = |w: u32, h: u32, style: &str, lead: &str| {
            format!(
                "[Script Info]\nScriptType: v4.00+\nPlayResX: {w}\nPlayResY: {h}\nWrapStyle: 0\nScaledBorderAndShadow: yes\n\n\
                 [V4+ Styles]\n\
                 Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\n\
                 {style}\n\n\
                 [Events]\n\
                 Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n\
                 Dialogue: 0,0:00:00.50,0:00:01.25,Default,,0,0,0,,{lead}Hello there\\Nfriend\n"
            )
        };
        let cues = [cue("Hello there\nfriend", 0.5, 1.25)];
        // The settings an old edit.json holds (no new fields, an older
        // style name) look like the default.
        let old: CaptionSettings =
            serde_json::from_str(r#"{"enabled":true,"style":"bold","max_words":4}"#).unwrap();
        assert_eq!(
            to_ass(&cues, 1080, 1920, &old),
            to_ass(&cues, 1080, 1920, &CaptionSettings::default())
        );
        assert_eq!(
            to_ass(&cues, 1080, 1920, &old),
            header(1080, 1920, "Style: Default,Arial,81,&H00FFFFFF,&H000000FF,&H00000000,&H80000000,-1,0,0,0,100,100,0,0,1,4,3,2,86,86,461,1", "{\\blur2}")
        );
        let clean = CaptionSettings {
            style: "clean".into(),
            ..old
        };
        assert_eq!(
            to_ass(&cues, 1920, 1080, &clean),
            header(1920, 1080, "Style: Default,Arial,63,&H00FFFFFF,&H000000FF,&H60000000,&HFF000000,-1,0,0,0,100,100,0,0,1,8,0,2,154,154,108,1", "{\\blur6}")
        );
    }

    #[test]
    fn an_old_caption_change_replays_and_is_written_back_unchanged() {
        let line = r#"{"type":"set_captions","enabled":null,"style":"clean","max_words":3}"#;
        let op: Operation = serde_json::from_str(line).unwrap();
        assert_eq!(serde_json::to_string(&op).unwrap(), line);
        assert!(!op.needs_format_2());
        let mut edit = Edit::default();
        crate::edit::apply_operation(&mut edit, "p1", &op);
        assert_eq!(
            edit.captions,
            CaptionSettings {
                style: "shadow".into(),
                max_words: 3,
                ..CaptionSettings::default()
            }
        );
    }

    fn set(json: serde_json::Value) -> Event {
        Event::Propose {
            id: format!("p{}", json["n"]),
            time: String::new(),
            author: Author::human(),
            reason: String::new(),
            operation: serde_json::from_value(json["op"].clone()).unwrap(),
        }
    }

    fn apply(id: &str) -> Event {
        Event::Apply {
            id: id.into(),
            time: String::new(),
            author: Author::human(),
        }
    }

    #[test]
    fn new_settings_persist_and_replay() {
        let events = vec![
            set(
                serde_json::json!({"n": 1, "op": {"type": "set_captions", "enabled": null, "style": "highlight", "max_words": null,
                "position": "top", "lines": 1, "case": "upper", "size": 150, "highlight_color": "green", "follow_transcript": false}}),
            ),
            apply("p1"),
            set(
                serde_json::json!({"n": 2, "op": {"type": "set_captions", "enabled": null, "style": null, "max_words": null, "size": 80}}),
            ),
            apply("p2"),
        ];
        let (edit, proposals) = crate::edit::materialize(&[], &events);
        let c = &edit.captions;
        assert_eq!(
            (
                c.style.as_str(),
                c.position.as_str(),
                c.lines,
                c.case.as_str()
            ),
            ("highlight", "top", 1, "upper")
        );
        assert_eq!((c.size, c.highlight_color.as_str()), (80, "green"));
        assert!(
            lights_words(c),
            "the highlight style lights the spoken word"
        );
        assert!(!c.highlight_word);
        assert!(!c.follow_transcript);
        assert!(proposals[0].operation.needs_format_2());
        assert!(
            proposals[0].summary.contains("at the top"),
            "{}",
            proposals[0].summary
        );

        let mut edit = edit.clone();
        let op = |json: serde_json::Value| -> Operation { serde_json::from_value(json).unwrap() };
        crate::edit::apply_operation(
            &mut edit,
            "p3",
            &op(
                serde_json::json!({"type": "set_captions", "enabled": null, "style": "boxed", "max_words": null, "highlight_word": true}),
            ),
        );
        crate::edit::apply_operation(
            &mut edit,
            "p3",
            &op(
                serde_json::json!({"type": "set_captions", "enabled": null, "style": "shadow", "max_words": null}),
            ),
        );
        assert!(edit.captions.highlight_word);
        crate::edit::apply_operation(
            &mut edit,
            "p4",
            &op(
                serde_json::json!({"type": "set_captions", "enabled": null, "style": "bold", "max_words": null}),
            ),
        );
        assert!(!edit.captions.highlight_word);
        crate::edit::apply_operation(
            &mut edit,
            "p4",
            &op(
                serde_json::json!({"type": "set_captions", "enabled": null, "style": "minimal", "max_words": null, "highlight_word": true}),
            ),
        );
        assert!(edit.captions.highlight_word);
    }

    #[test]
    fn a_boxed_caption_is_in_its_chosen_colours_and_padded_more_at_the_sides() {
        let cues = [cue("Hi there", 0.0, 1.0)];
        let c = CaptionSettings {
            style: "boxed".into(),
            box_color: "#ffd400".into(),
            box_text_color: "#101010".into(),
            ..CaptionSettings::default()
        };
        let ass = to_ass(&cues, 1080, 1920, &c);
        // ASS colours are blue, green, red.
        assert!(
            style_line(&ass).starts_with("Style: Default,Arial,81,&H00101010,&H000000FF,&HFF000000,&H0000D4FF,0,0,0,0,100,100,0,0,4,10,0,"),
            "{ass}"
        );
        assert!(ass.contains(",,{\\xshad10\\yshad0}Hi there\n"), "{ass}");
        // A colour with an alpha keeps it: 0xa6 opaque is 0x59 clear.
        let see_through = CaptionSettings {
            box_color: "#000000a6".into(),
            ..c.clone()
        };
        assert!(style_line(&to_ass(&cues, 1080, 1920, &see_through))
            .contains(",&HFF000000,&H59000000,"));
        let lit = CaptionSettings {
            highlight_word: true,
            ..c
        };
        let mut spoken = cue("Hi there", 0.0, 1.0);
        spoken.spoken = vec![(0.0, 0.5), (0.5, 1.0)];
        let ass = to_ass(&[spoken], 1080, 1920, &lit);
        assert!(
            ass.contains("{\\1c&H00D4FF&}Hi{\\1c&H101010&} there"),
            "{ass}"
        );
    }

    #[test]
    fn each_style_has_its_own_look() {
        let cues = [cue("Hi", 0.0, 1.0)];
        let line = |style: &str| {
            let c = CaptionSettings {
                style: style.into(),
                ..CaptionSettings::default()
            };
            style_line(&to_ass(&cues, 1080, 1920, &c)).to_string()
        };
        let all: Vec<String> = ["outline", "shadow", "boxed"]
            .iter()
            .map(|s| line(s))
            .collect();
        for (i, a) in all.iter().enumerate() {
            for b in &all[i + 1..] {
                assert_ne!(a, b);
            }
        }
        assert!(line("boxed").contains(",&HFF000000,&H59000000,0,0,0,0,100,100,0,0,4,10,0,"));
        assert!(line("outline").contains(",&H00000000,&H80000000,-1,0,0,0,100,100,0,0,1,4,3,2,"));
        assert!(line("shadow").contains(",&H60000000,&HFF000000,-1,0,0,0,100,100,0,0,1,10,0,2,"));
        assert_eq!(line("bold"), line("outline"));
        assert_eq!(line("clean"), line("shadow"));
        assert_eq!(line("highlight"), line("outline"));
        assert_eq!(line("keywords"), line("outline"));
        assert_eq!(line("minimal"), line("shadow"));
    }

    #[test]
    fn position_and_size_move_and_scale_the_text() {
        let cues = [cue("Hi", 0.0, 1.0)];
        let line = |position: &str, size: u32| {
            let c = CaptionSettings {
                position: position.into(),
                size,
                ..CaptionSettings::default()
            };
            style_line(&to_ass(&cues, 1080, 1920, &c)).to_string()
        };
        assert!(
            line("top", 100).ends_with(",8,86,86,230,1"),
            "{}",
            line("top", 100)
        );
        assert!(line("middle", 100).contains(",5,86,86,"));
        assert!(line("bottom", 200).starts_with("Style: Default,Arial,161,"));
        assert!(line("bottom", 50).starts_with("Style: Default,Arial,40,"));
    }

    #[test]
    fn a_place_set_by_hand_centres_each_caption_there_for_its_shape() {
        let cues = [cue("Hi", 0.0, 1.0)];
        let c = CaptionSettings {
            place_vertical: 70.0,
            ..CaptionSettings::default()
        };
        let event = |w: u32, h: u32| {
            to_ass(&cues, w, h, &c)
                .lines()
                .find(|l| l.starts_with("Dialogue"))
                .unwrap_or_default()
                .to_string()
        };
        // 70% of 1920 from the top, in the middle across.
        assert!(event(1080, 1920).ends_with(",{\\an5\\pos(540,1344)}{\\blur2}Hi"));
        // 4:5 is vertical too; 16:9 has no place of its own, so it keeps the position.
        assert!(event(1080, 1350).ends_with(",{\\an5\\pos(540,945)}{\\blur1}Hi"));
        assert!(event(1920, 1080).ends_with(",,{\\blur1}Hi"));
    }

    #[test]
    fn the_spoken_word_is_coloured_one_word_at_a_time() {
        let mut c = cue("one two\nthree", 1.0, 3.0);
        c.spoken = vec![(1.0, 1.4), (1.5, 2.0), (2.2, 2.8)];
        let settings = CaptionSettings {
            highlight_word: true,
            ..CaptionSettings::default()
        };
        let ass = to_ass(&[c.clone()], 1080, 1920, &settings);
        let events: Vec<&str> = ass.lines().filter(|l| l.starts_with("Dialogue")).collect();
        assert_eq!(
            events,
            vec![
                "Dialogue: 0,0:00:01.00,0:00:01.50,Default,,0,0,0,,{\\blur2}{\\1c&H00D4FF&}one{\\1c&HFFFFFF&} two\\Nthree",
                "Dialogue: 0,0:00:01.50,0:00:02.20,Default,,0,0,0,,{\\blur2}one {\\1c&H00D4FF&}two{\\1c&HFFFFFF&}\\Nthree",
                "Dialogue: 0,0:00:02.20,0:00:03.00,Default,,0,0,0,,{\\blur2}one two\\N{\\1c&H00D4FF&}three{\\1c&HFFFFFF&}",
            ]
        );
        let white = CaptionSettings {
            highlight_color: "white".into(),
            ..settings.clone()
        };
        let ass = to_ass(&[c.clone()], 1080, 1920, &white);
        assert!(ass.contains(",,{\\blur2}{\\1c&HB4B4B4&}{\\1c&HFFFFFF&}one{\\1c&HB4B4B4&} two"));
        c.spoken.clear();
        let ass = to_ass(&[c], 1080, 1920, &settings);
        assert_eq!(ass.lines().filter(|l| l.starts_with("Dialogue")).count(), 1);
    }
}

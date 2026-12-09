// SPDX-License-Identifier: AGPL-3.0-only
//! Notes on how a video uses its graphics, from the rules for B-roll and
//! graphics in the editing taste and the B-roll taste (`broll-taste`'s
//! "What makes graphics look generic"):
//!
//! - **says the voice**: a stat or title that shows four or more words in a
//!   row that the voice says around it, where it should show what the words
//!   leave out (a key phrase of one to four words goes in `phrase`, words
//!   that must be read in `quote`);
//! - **same layout**: three or more graphics of one layout in a row with no
//!   picture between them (marks aside: several can walk through one
//!   picture);
//! - **too many**: more than four graphics starting within a minute (lower
//!   thirds aside, which name people, and marks, which are on the person's
//!   own pictures);
//! - **no look**: graphics drawn in the default look because no look was
//!   chosen for the video.
//!
//! These are notes, never refusals: a change still lands.

use serde::Serialize;

use crate::captions::{self, TimedWord};
use crate::check::CheckItem;
use crate::layout::{self, Resolved};
use crate::model::{Edit, MediaKind, TimelineSegment};
use crate::project::Project;
use crate::util::clock;

/// Which captions a `phrase` or `quote` graphic already shows: one on
/// screen while the graphic is, sharing two words in a row with it (or its
/// one word), steps aside so the words aren't on screen twice. Burned-in
/// captions leave these out; the SRT file keeps them.
pub fn shown_by_graphics(
    edit: &Edit,
    segs: &[TimelineSegment],
    cues: &[captions::Cue],
) -> Vec<bool> {
    let (resolved, _) = layout::resolve(edit, segs);
    let shown: Vec<(&Resolved, Vec<String>)> = resolved
        .iter()
        .filter_map(|r| {
            let g = r.placed.graphic.as_ref()?;
            matches!(g.layout.as_str(), "phrase" | "quote").then(|| {
                let words = format!("{} {}", g.main, g.small)
                    .split_whitespace()
                    .map(plain)
                    .collect();
                (r, words)
            })
        })
        .collect();
    cues.iter()
        .map(|c| {
            let said: Vec<String> = c.text.split_whitespace().map(plain).collect();
            shown.iter().any(|(r, words)| {
                c.start < r.out_end
                    && c.end > r.out_start
                    && shared_run(words, &said).len() >= said.len().clamp(1, 2)
            })
        })
        .collect()
}

/// Words a graphic may share with the voice in a row: a key phrase.
const SHARED_WORDS: usize = 4;
/// How far from a graphic the voice counts as saying it, in seconds.
const NEAR: f64 = 1.0;
/// Graphics of one layout in a row that make a note.
const IN_A_ROW: usize = 3;
/// Graphics a minute at most.
const A_MINUTE: usize = 4;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Note {
    /// "says_voice", "same_layout", "too_many" or "no_look".
    pub kind: &'static str,
    /// Where it starts, in seconds of the finished video.
    pub at: f64,
    pub items: Vec<String>,
    pub text: String,
}

pub fn notes(project: &Project, edit: &Edit, segs: &[TimelineSegment]) -> Vec<Note> {
    let (resolved, _) = layout::resolve(edit, segs);
    let mut shown: Vec<&Resolved> = resolved
        .iter()
        .filter(|r| r.placed.graphic.is_some() || is_picture(project, r))
        .collect();
    shown.sort_by(|a, b| a.out_start.total_cmp(&b.out_start));
    let graphics: Vec<&Resolved> = shown
        .iter()
        .copied()
        .filter(|r| r.placed.graphic.is_some())
        .collect();
    if graphics.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let words = captions::output_words(project, edit, segs).unwrap_or_default();
    for r in &graphics {
        if let Some(note) = says_voice(r, &words) {
            out.push(note);
        }
    }
    out.extend(same_layout(&shown));
    out.extend(too_many(&graphics));
    if edit.graphics_style.is_none() {
        out.push(Note {
            kind: "no_look",
            at: graphics[0].out_start,
            items: Vec::new(),
            text: "No look was chosen for this video's graphics, so they're drawn in Quiet editorial, the default. Choose one: `graphics-style --style video` makes one from the video's colours.".into(),
        });
    }
    out.sort_by(|a, b| a.at.total_cmp(&b.at));
    out
}

/// The notes about one graphic, and the ones about the whole video.
pub fn about(notes: Vec<Note>, item: &str) -> Vec<Note> {
    notes
        .into_iter()
        .filter(|n| n.items.is_empty() || n.items.iter().any(|i| i == item))
        .collect()
}

pub fn check(project: &Project, edit: &Edit, segs: &[TimelineSegment]) -> CheckItem {
    let found = notes(project, edit, segs);
    let detail = if found.is_empty() {
        "no graphics that repeat the voice, crowd together or lack a look".to_string()
    } else {
        let mut lines: Vec<String> = found.iter().take(5).map(|n| n.text.clone()).collect();
        if found.len() > 5 {
            lines.push(format!("and {} more", found.len() - 5));
        }
        lines.join(" ")
    };
    CheckItem {
        name: "graphic_notes".into(),
        passed: found.is_empty(),
        severity: "warning".into(),
        detail,
    }
}

fn is_picture(project: &Project, r: &Resolved) -> bool {
    project
        .media(&r.placed.media_id)
        .is_ok_and(|m| m.kind != MediaKind::Audio)
}

fn layout_of(r: &Resolved) -> &str {
    r.placed.graphic.as_ref().map_or("", |g| g.layout.as_str())
}

/// A word as it's compared: lower case, without the punctuation around it.
fn plain(word: &str) -> String {
    word.trim_matches(|c: char| !c.is_alphanumeric() && c != '%' && c != '$')
        .to_lowercase()
}

/// The longest run of words `shown` shares, in order, with `said`.
fn shared_run(shown: &[String], said: &[String]) -> Vec<String> {
    let mut best: &[String] = &[];
    for i in 0..shown.len() {
        for j in 0..said.len() {
            let n = shown[i..]
                .iter()
                .zip(&said[j..])
                .take_while(|(a, b)| !a.is_empty() && a == b)
                .count();
            if n > best.len() {
                best = &shown[i..i + n];
            }
        }
    }
    best.to_vec()
}

fn says_voice(r: &Resolved, words: &[TimedWord]) -> Option<Note> {
    let g = r.placed.graphic.as_ref()?;
    if !matches!(g.layout.as_str(), "stat" | "title") {
        return None;
    }
    let shown: Vec<String> = format!("{} {}", g.main, g.small)
        .split_whitespace()
        .map(plain)
        .collect();
    let said: Vec<String> = words
        .iter()
        .filter(|w| w.end >= r.out_start - NEAR && w.start <= r.out_end + NEAR)
        .map(|w| plain(&w.text))
        .collect();
    let run = shared_run(&shown, &said);
    (run.len() >= SHARED_WORDS).then(|| Note {
        kind: "says_voice",
        at: r.out_start,
        items: vec![r.placed.id.clone()],
        text: format!(
            "The {} at {} ({}) shows \"{}\" as the voice says it. Show what the words leave out (the exact figure, other units, a definition), or put a key phrase of up to 4 words in `--layout phrase`.",
            g.layout,
            clock(r.out_start),
            r.placed.id,
            run.join(" ")
        ),
    })
}

fn same_layout(shown: &[&Resolved]) -> Vec<Note> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < shown.len() {
        let layout = layout_of(shown[i]);
        let run = shown[i..]
            .iter()
            .take_while(|r| r.placed.graphic.is_some() && layout_of(r) == layout)
            .count();
        if !layout.is_empty() && layout != "mark" && run >= IN_A_ROW {
            let these = &shown[i..i + run];
            out.push(Note {
                kind: "same_layout",
                at: these[0].out_start,
                items: these.iter().map(|r| r.placed.id.clone()).collect(),
                text: format!(
                    "{run} {layout} graphics in a row from {} to {}, with no picture between them. Vary them, put the person's own pictures between, or make a list one `--layout list` graphic.",
                    clock(these[0].out_start),
                    clock(these[run - 1].out_end)
                ),
            });
        }
        i += run.max(1);
    }
    out
}

/// Minutes with more than `A_MINUTE` graphics starting in them (lower
/// thirds and marks aside), each counted once.
fn too_many(graphics: &[&Resolved]) -> Vec<Note> {
    let counted: Vec<&&Resolved> = graphics
        .iter()
        .filter(|r| !matches!(layout_of(r), "lower" | "mark"))
        .collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < counted.len() {
        let start = counted[i].out_start;
        let inside: Vec<&&Resolved> = counted[i..]
            .iter()
            .copied()
            .take_while(|r| r.out_start < start + 60.0)
            .collect();
        if inside.len() > A_MINUTE {
            out.push(Note {
                kind: "too_many",
                at: start,
                items: inside.iter().map(|r| r.placed.id.clone()).collect(),
                text: format!(
                    "{} graphics in the minute from {}. Keep the few that show what the words can't: about 2 to 5 pictures a minute, the person's own pictures first.",
                    inside.len(),
                    clock(start)
                ),
            });
            i += inside.len();
        } else {
            i += 1;
        }
    }
    out
}

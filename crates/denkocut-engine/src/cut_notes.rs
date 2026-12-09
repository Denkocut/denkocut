// SPDX-License-Identifier: AGPL-3.0-only
//! Notes on the main video's cuts that read as mistakes on screen, for
//! footage without speech (where a cut follows the picture, not words):
//!
//! - a **flash**: less than `FLASH` seconds of a shot left beside a cut, such
//!   as two frames of a wide shot before the close-up it cuts to;
//! - a **jump cut**: two moments of one unbroken shot side by side, so the
//!   picture jumps inside the same framing.
//!
//! Shots come from the scene changes `shots` finds in each file (cached).
//! These are notes, never refusals: a change still lands, and its result
//! says what to look at and how to fix it.

use std::collections::HashMap;

use serde::Serialize;

use crate::check::CheckItem;
use crate::model::{MediaKind, TimelineSegment};
use crate::project::Project;
use crate::tools::Tools;
use crate::util::{clock, round3};

/// A stretch of a shot shorter than this beside a cut reads as a flash.
pub const FLASH: f64 = 0.5;
/// A cut's edge this close to a shot change snaps onto it (`cut --snap-to-shots`).
pub const SNAP: f64 = 0.5;
/// Files longer than this are only checked once `shots` has found their
/// scene changes, so a change never waits on reading a long file.
const LONG_FILE: f64 = 600.0;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Note {
    /// "flash" or "jump_cut".
    pub kind: &'static str,
    /// Where it is, in seconds of the finished video.
    pub at: f64,
    pub media: String,
    /// For a flash, the stretch of the file that flashes (what `cut --media
    /// --from --to` takes to remove it); for a jump cut, where the file
    /// jumps from and to.
    pub from: f64,
    pub to: f64,
    pub text: String,
}

#[derive(Default)]
pub struct Shots {
    scenes: HashMap<String, Option<Vec<f64>>>,
    words: HashMap<String, Vec<(f64, f64)>>,
}

impl Shots {
    fn scenes(&mut self, tools: &Tools, project: &Project, media: &str) -> Option<Vec<f64>> {
        if let Some(found) = self.scenes.get(media) {
            return found.clone();
        }
        let found = project.media(media).ok().and_then(|item| {
            let picture = item.kind == MediaKind::Video && !item.info.is_still_image;
            let cached = crate::shots::cached_scene_changes(project, media);
            if !picture {
                None
            } else if cached.is_some() {
                cached
            } else if item.info.duration <= LONG_FILE {
                crate::shots::scene_changes(tools, project, media).ok()
            } else {
                None
            }
        });
        self.scenes.insert(media.to_string(), found.clone());
        found
    }

    /// Whether someone speaks in this stretch of the file (then cuts follow
    /// the words, and jump cuts are a style).
    fn speech(&mut self, project: &Project, media: &str, from: f64, to: f64) -> bool {
        let words = self.words.entry(media.to_string()).or_insert_with(|| {
            project
                .transcript(media)
                .ok()
                .flatten()
                .map(|t| t.words.iter().map(|w| (w.start, w.end)).collect())
                .unwrap_or_default()
        });
        words.iter().any(|(a, b)| *b > from && *a < to)
    }
}

/// Pieces that play one stretch of a file without a break (a split or a
/// speed change doesn't break it).
struct Run<'a> {
    segs: Vec<&'a TimelineSegment>,
}

impl Run<'_> {
    fn media(&self) -> &str {
        &self.segs[0].media_id
    }
    fn src_start(&self) -> f64 {
        self.segs[0].src_start
    }
    fn src_end(&self) -> f64 {
        self.segs[self.segs.len() - 1].src_end
    }
    fn out_start(&self) -> f64 {
        self.segs[0].out_start
    }
    fn out_end(&self) -> f64 {
        self.segs[self.segs.len() - 1].out_end
    }
    fn out_at(&self, src: f64) -> f64 {
        self.segs
            .iter()
            .find(|s| src <= s.src_end + 1e-6)
            .unwrap_or(&self.segs[self.segs.len() - 1])
            .out_at(src)
    }
}

fn runs(segs: &[TimelineSegment]) -> Vec<Run<'_>> {
    let mut out: Vec<Run> = Vec::new();
    for s in segs {
        if s.media_id.is_empty() || s.freeze {
            continue;
        }
        if let Some(last) = out.last_mut() {
            let prev = last.segs[last.segs.len() - 1];
            if prev.media_id == s.media_id
                && (prev.src_end - s.src_start).abs() < 0.01
                && (prev.out_end - s.out_start).abs() < 0.01
            {
                last.segs.push(s);
                continue;
            }
        }
        out.push(Run { segs: vec![s] });
    }
    out
}

trait Footage {
    /// A file's scene changes (seconds), or None when it isn't checked.
    fn scenes(&mut self, media: &str) -> Option<Vec<f64>>;
    fn speech(&mut self, media: &str, from: f64, to: f64) -> bool;
    fn name(&self, media: &str) -> String;
}

struct OnDisk<'a> {
    tools: &'a Tools,
    project: &'a Project,
    shots: &'a mut Shots,
}

impl Footage for OnDisk<'_> {
    fn scenes(&mut self, media: &str) -> Option<Vec<f64>> {
        self.shots.scenes(self.tools, self.project, media)
    }
    fn speech(&mut self, media: &str, from: f64, to: f64) -> bool {
        self.shots.speech(self.project, media, from, to)
    }
    fn name(&self, media: &str) -> String {
        self.project
            .media(media)
            .map(|i| i.path.clone())
            .unwrap_or_else(|_| media.to_string())
    }
}

pub fn notes(
    tools: &Tools,
    project: &Project,
    segs: &[TimelineSegment],
    shots: &mut Shots,
) -> Vec<Note> {
    find(
        segs,
        &mut OnDisk {
            tools,
            project,
            shots,
        },
    )
}

fn find(segs: &[TimelineSegment], files: &mut dyn Footage) -> Vec<Note> {
    let runs = runs(segs);
    let total = segs.last().map(|s| s.out_end).unwrap_or(0.0);
    let mut out = Vec::new();
    for (i, r) in runs.iter().enumerate() {
        if files.speech(r.media(), r.src_start(), r.src_end()) {
            continue;
        }
        let Some(scenes) = files.scenes(r.media()) else {
            continue;
        };
        let name = files.name(r.media());
        let inner: Vec<f64> = scenes
            .iter()
            .copied()
            .filter(|t| *t > r.src_start() + 1e-3 && *t < r.src_end() - 1e-3)
            .collect();
        let flash = |a: f64, b: f64, out: &mut Vec<Note>| {
            let seconds = r.out_at(b) - r.out_at(a);
            if seconds < FLASH - 1e-6 {
                let at = round3(r.out_at(a));
                out.push(Note {
                    kind: "flash",
                    at,
                    media: r.media().to_string(),
                    from: round3(a),
                    to: round3(b),
                    text: format!(
                        "{seconds:.2} s of a shot of {name} flashes by at {} ({a:.2} to {b:.2} s of the file). Remove it with `cut --media {} --from {a:.3} --to {b:.3}`, or keep more of that shot.",
                        clock(at),
                        r.media(),
                    ),
                });
            }
        };
        if inner.is_empty() {
            // A whole piece inside one shot, cut short on both sides.
            if r.out_start() > 1e-3 && r.out_end() < total - 1e-3 {
                flash(r.src_start(), r.src_end(), &mut out);
            }
        } else {
            flash(r.src_start(), inner[0], &mut out);
            flash(inner[inner.len() - 1], r.src_end(), &mut out);
        }
        let Some(next) = runs.get(i + 1) else {
            continue;
        };
        if next.media() != r.media() || (next.out_start() - r.out_end()).abs() > 0.01 {
            continue;
        }
        if files.speech(next.media(), next.src_start(), next.src_end()) {
            continue;
        }
        let shot = |t: f64| scenes.iter().filter(|s| **s <= t).count();
        // Landing on a flash: removing the flash fixes the jump too.
        let lands_on_flash = scenes
            .iter()
            .find(|t| **t > next.src_start() + 1e-3 && **t < next.src_end() - 1e-3)
            .is_some_and(|t| next.out_at(*t) - next.out_start() < FLASH - 1e-6);
        if !lands_on_flash && shot(r.src_end() - 1e-3) == shot(next.src_start() + 1e-3) {
            let at = round3(next.out_start());
            out.push(Note {
                kind: "jump_cut",
                at,
                media: r.media().to_string(),
                from: round3(r.src_end()),
                to: round3(next.src_start()),
                text: format!(
                    "Jump cut at {}: {name} jumps from {:.2} to {:.2} s inside one unbroken shot. Cut on a shot change instead, cover it with another shot, or keep it if the jump is wanted.",
                    clock(at),
                    r.src_end(),
                    next.src_start()
                ),
            });
        }
    }
    out
}

pub fn new_notes(
    tools: &Tools,
    project: &Project,
    before: &[TimelineSegment],
    after: &[TimelineSegment],
) -> Vec<Note> {
    let mut shots = Shots::default();
    let key = |n: &Note| {
        (
            n.kind,
            n.media.clone(),
            (n.from * 100.0).round() as i64,
            (n.to * 100.0).round() as i64,
        )
    };
    let old: Vec<_> = notes(tools, project, before, &mut shots)
        .iter()
        .map(key)
        .collect();
    notes(tools, project, after, &mut shots)
        .into_iter()
        .filter(|n| !old.contains(&key(n)))
        .collect()
}

pub fn check(tools: &Tools, project: &Project, segs: &[TimelineSegment]) -> CheckItem {
    let found = notes(tools, project, segs, &mut Shots::default());
    let detail = if found.is_empty() {
        "no flashes or jump cuts in footage without speech".to_string()
    } else {
        let mut lines: Vec<String> = found.iter().take(5).map(|n| n.text.clone()).collect();
        if found.len() > 5 {
            lines.push(format!("and {} more", found.len() - 5));
        }
        lines.join(" ")
    };
    CheckItem {
        name: "cuts".into(),
        passed: found.is_empty(),
        severity: "warning".into(),
        detail,
    }
}

/// `from` and `to` moved onto a shot change of the file when one is within
/// `SNAP` seconds, so a cut leaves no flash.
pub fn snap(tools: &Tools, project: &Project, media: &str, from: f64, to: f64) -> (f64, f64) {
    let scenes = Shots::default()
        .scenes(tools, project, media)
        .unwrap_or_default();
    let near = |t: f64| {
        scenes
            .iter()
            .copied()
            .filter(|s| (s - t).abs() <= SNAP)
            .min_by(|a, b| (a - t).abs().total_cmp(&(b - t).abs()))
            .unwrap_or(t)
    };
    let (a, b) = (near(from), near(to));
    if b > a {
        (a, b)
    } else {
        (from, to)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seg(media: &str, src: (f64, f64), out: f64) -> TimelineSegment {
        TimelineSegment {
            media_id: media.into(),
            src_start: src.0,
            src_end: src.1,
            out_start: out,
            out_end: out + (src.1 - src.0),
            speed: 1.0,
            freeze: false,
        }
    }

    struct Fixed(Vec<f64>);

    impl Footage for Fixed {
        fn scenes(&mut self, _: &str) -> Option<Vec<f64>> {
            Some(self.0.clone())
        }
        fn speech(&mut self, _: &str, _: f64, _: f64) -> bool {
            false
        }
        fn name(&self, media: &str) -> String {
            media.into()
        }
    }

    fn notes_with(segs: &[TimelineSegment], scenes: &[f64]) -> Vec<Note> {
        find(segs, &mut Fixed(scenes.to_vec()))
    }

    #[test]
    fn two_frames_left_before_a_shot_change_are_a_flash_and_a_jump_inside_a_shot_is_a_jump_cut() {
        // The edit from the founder's test: shots change at 3.79 and 7.67;
        // 1.96..3.71 and 4.08..6.71 were cut.
        let segs = vec![
            seg("m2", (0.0, 1.958), 0.0),
            seg("m2", (3.708, 4.083), 1.958),
            seg("m2", (6.708, 29.0), 2.333),
        ];
        let found = notes_with(&segs, &[3.792, 7.667]);
        let kinds: Vec<(&str, f64, f64)> = found.iter().map(|n| (n.kind, n.from, n.to)).collect();
        assert!(kinds.contains(&("flash", 3.708, 3.792)), "{kinds:?}");
        assert!(kinds.contains(&("flash", 3.792, 4.083)), "{kinds:?}");
        assert!(kinds.contains(&("jump_cut", 4.083, 6.708)), "{kinds:?}");
        // The jump into the wide shot's last 2 frames is that flash: one note, one fix.
        assert!(!kinds.contains(&("jump_cut", 1.958, 3.708)), "{kinds:?}");
        assert_eq!(kinds.len(), 3, "{kinds:?}");
    }

    #[test]
    fn a_cut_on_the_shot_change_leaves_nothing_to_note() {
        let segs = vec![
            seg("m2", (0.0, 1.958), 0.0),
            seg("m2", (7.667, 29.0), 1.958),
        ];
        assert!(notes_with(&segs, &[3.792, 7.667]).is_empty());
    }

    #[test]
    fn a_split_keeps_one_run() {
        let segs = vec![
            seg("m2", (0.0, 3.0), 0.0),
            seg("m2", (3.0, 3.2), 3.0),
            seg("m2", (3.2, 9.0), 3.2),
        ];
        assert!(notes_with(&segs, &[]).is_empty());
    }
}

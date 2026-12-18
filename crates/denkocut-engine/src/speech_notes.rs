//! Long silences and words said twice in the finished cut, found before a render.

use crate::analyze::{find_retakes, normalize};
use crate::captions::{output_words, TimedWord};
use crate::check::CheckItem;
use crate::edit::{gap_before, merge, sides_off, subtract};
use crate::error::Result;
use crate::model::{
    AuthorKind, Edit, Operation, ProposalStatus, ProposalView, Side, TimelineSegment, Word,
};
use crate::project::Project;
use crate::render::Layers;
use crate::util::clock;

/// Seconds. Pauses up to this long are often kept for the line before them.
const LONG: f64 = 2.0;
/// Seconds left at each side of a silence when it's taken out.
const AIR: f64 = 0.15;
/// Seconds a hold's marker may sit from its silence.
const NEAR: f64 = 0.3;
/// Seconds between two sayings of the same words for it to be a stumble.
const AT_ONCE: f64 = 1.5;
/// Words no one doubles for effect, as they do "very" or "no".
const STUMBLES: [&str; 33] = [
    "a", "an", "and", "are", "as", "at", "because", "but", "can", "for", "from", "he", "i", "if",
    "in", "it", "its", "my", "of", "or", "our", "she", "so", "the", "their", "they", "this", "to",
    "we", "when", "with", "you", "your",
];
const SHOWN: usize = 5;

/// None when no one speaks. `pictures` is false for sound on its own.
pub(crate) fn check(
    project: &Project,
    edit: &Edit,
    segs: &[TimelineSegment],
    layers: &Layers,
    pictures: bool,
) -> Result<Option<CheckItem>> {
    let mut words = output_words(project, edit, segs)?;
    if words.is_empty() || layers.main_muted {
        return Ok(None);
    }
    words.sort_by(|a, b| a.start.total_cmp(&b.start));
    let proposals = project.proposals()?;
    // An agent that turned the clean-up down may only mean to cut its own way.
    let kept = refused(segs, &proposals, |p, _| {
        p.decided_by
            .as_ref()
            .is_some_and(|a| a.kind == AuthorKind::Human)
    });
    let mut found: Vec<(f64, String)> = silences(project, edit, segs, layers, pictures, &words)?
        .into_iter()
        .filter(|s| !overlaps(&kept, *s))
        .map(|(a, b)| {
            (
                a,
                format!(
                    "{:.1} s of silence at {} (cut {:.2} to {:.2}).",
                    b - a,
                    clock(a),
                    a + AIR,
                    b - AIR
                ),
            )
        })
        .collect();
    let meant = refused(segs, &proposals, |_, label| label == "retake");
    found.extend(
        repeats(&words)
            .into_iter()
            .filter(|(a, b, _)| !overlaps(&meant, (*a, *b)))
            .map(|(a, b, phrase)| {
                (
                    a,
                    format!(
                        "\"{phrase}\" is said twice at {} (cut {a:.2} to {b:.2}).",
                        clock(a)
                    ),
                )
            }),
    );
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    let detail = if found.is_empty() {
        format!("No silence of {LONG:.0} s or more without a reason, and nothing said twice.")
    } else {
        let mut lines: Vec<String> = found.iter().take(SHOWN).map(|n| n.1.clone()).collect();
        if found.len() > SHOWN {
            lines.push(format!("And {} more.", found.len() - SHOWN));
        }
        lines.join(" ")
    };
    Ok(Some(CheckItem {
        name: "speech_notes".into(),
        passed: found.is_empty(),
        severity: "warning".into(),
        detail,
    }))
}

/// Where footage plays that someone was asked to cut and chose to keep.
fn refused(
    segs: &[TimelineSegment],
    proposals: &[ProposalView],
    counts: impl Fn(&ProposalView, &str) -> bool,
) -> Vec<(f64, f64)> {
    let mut out = Vec::new();
    for p in proposals {
        let Operation::RemoveRanges { ranges, label } = &p.operation else {
            continue;
        };
        if !matches!(p.status, ProposalStatus::Rejected | ProposalStatus::Undone)
            || !counts(p, label)
        {
            continue;
        }
        for r in ranges {
            out.extend(
                segs.iter()
                    .filter(|s| !s.freeze && s.media_id == r.media_id)
                    .map(|s| {
                        (
                            s.out_at(r.start.max(s.src_start)),
                            s.out_at(r.end.min(s.src_end)),
                        )
                    }),
            );
        }
    }
    merge(out)
}

fn overlaps(stretches: &[(f64, f64)], (a, b): (f64, f64)) -> bool {
    stretches.iter().any(|(x, y)| *x < b && *y > a)
}

fn silences(
    project: &Project,
    edit: &Edit,
    segs: &[TimelineSegment],
    layers: &Layers,
    pictures: bool,
    words: &[TimedWord],
) -> Result<Vec<(f64, f64)>> {
    let mut quiet = Vec::new();
    for (i, s) in segs.iter().enumerate() {
        quiet.push((s.out_start - gap_before(segs, i), s.out_start));
        if s.freeze {
            quiet.push((s.out_start, s.out_end));
            continue;
        }
        let mut off = project.silences(&s.media_id)?.unwrap_or_default();
        off.extend(sides_off(edit, Side::Sound, &s.media_id));
        quiet.extend(
            off.into_iter()
                .map(|(a, b)| (s.out_at(a.max(s.src_start)), s.out_at(b.min(s.src_end)))),
        );
    }

    // Someone speaking too quietly to measure as speech still has words.
    let mut wanted: Vec<(f64, f64)> = words.iter().map(|w| (w.start, w.end)).collect();
    if pictures {
        wanted.extend(layers.pictures.iter().map(|l| (l.out_start, l.out_end)));
    }
    for l in &layers.sounds {
        let speaks = project
            .transcript(&l.media_id)?
            .is_some_and(|t| !t.words.is_empty());
        if speaks {
            wanted.push((l.out_start, l.out_end));
        }
    }
    let holds: Vec<f64> = edit
        .markers
        .iter()
        .filter(|m| m.label.trim().to_lowercase().starts_with("hold"))
        .filter_map(|m| {
            segs.iter()
                .find(|s| {
                    s.media_id == m.at.media_id
                        && m.at.time >= s.src_start - 1e-3
                        && m.at.time <= s.src_end + 1e-3
                })
                .map(|s| s.out_at(m.at.time))
        })
        .collect();
    Ok(subtract(&merge(quiet), &wanted)
        .into_iter()
        .filter(|(a, b)| b - a >= LONG)
        .filter(|(a, b)| !holds.iter().any(|h| *h >= a - NEAR && *h <= b + NEAR))
        .collect())
}

/// Where each first saying starts, where the second does, and the words.
fn repeats(words: &[TimedWord]) -> Vec<(f64, f64, String)> {
    let tokens: Vec<String> = words.iter().map(|w| normalize(&w.text)).collect();
    let spoken: Vec<Word> = words
        .iter()
        .map(|w| Word {
            id: w.id.clone(),
            start: w.start,
            end: w.end,
            text: w.text.clone(),
        })
        .collect();
    let mut out: Vec<(f64, f64, String)> = find_retakes(&spoken)
        .into_iter()
        .map(|r| (r.start, r.end, r.phrase))
        .collect();
    let mut i = 0;
    while i < words.len() {
        let twice = |n: usize| {
            let (first, second) = (tokens.get(i..i + n)?, tokens.get(i + n..i + 2 * n)?);
            let stumble = match first {
                [word] => STUMBLES.contains(&word.as_str()),
                [a, b] => a != b && a != "and" && b != "and" && !a.is_empty() && !b.is_empty(),
                _ => false,
            };
            (stumble && first == second && words[i + n].start - words[i + n - 1].end < AT_ONCE)
                .then_some(n)
        };
        let Some(n) = twice(2).or_else(|| twice(1)) else {
            i += 1;
            continue;
        };
        let (start, end) = (words[i].start, words[i + n].start);
        if !out.iter().any(|(a, b, _)| start < *b && end > *a) {
            let phrase: Vec<&str> = words[i..i + n].iter().map(|w| w.text.as_str()).collect();
            out.push((start, end, phrase.join(" ")));
        }
        i += n;
    }
    out
}

// SPDX-License-Identifier: AGPL-3.0-only
//! B-roll moments: stretches of the transcript marked as places for a
//! graphic or one of your own clips, each with a short brief of what to
//! show.
//!
//! They are suggestions, not changes to the edit, so they live beside the
//! transcripts in `.denkocut/index/moments.json`, not in the history.
//! Placing something for a moment is the change. A moment's state follows
//! from the edit: "placed" once something placed for it is applied,
//! "waiting" while a proposal for it waits for review, and "suggested"
//! until then.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::edit;
use crate::error::{conflict, invalid, not_found, Result};
use crate::layout;
use crate::model::{
    Edit, Operation, ProposalStatus, ProposalView, SourcePoint, TimelineSegment, Word,
};
use crate::project::Project;
use crate::util::{round3, write_json};

pub const KINDS: [&str; 2] = ["graphic", "clip"];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Moment {
    /// "mo1", "mo2", ...: never reused, even after a moment is removed.
    pub id: String,
    /// Its words, "m1.w10..m1.w15".
    pub words: String,
    /// The words' text when it was made.
    #[serde(default)]
    pub quote: String,
    pub kind: String,
    #[serde(default)]
    pub brief: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Stored {
    /// The number of the last id given.
    #[serde(default)]
    last: u64,
    #[serde(default)]
    moments: Vec<Moment>,
}

fn path(p: &Project) -> std::path::PathBuf {
    p.dir.join("index").join("moments.json")
}

fn load(p: &Project) -> Result<Stored> {
    let path = path(p);
    if !path.is_file() {
        return Ok(Stored::default());
    }
    let mut stored: Stored = serde_json::from_slice(&std::fs::read(&path)?).map_err(|e| {
        conflict(format!(
            "{} can't be read ({e}). Move it away to start the moments again.",
            path.display()
        ))
    })?;
    for m in &mut stored.moments {
        if m.kind == "footage" {
            m.kind = "clip".into();
        }
    }
    Ok(stored)
}

/// Change the stored moments with the project's write lock held.
fn change<T>(p: &Project, f: impl FnOnce(&mut Stored) -> Result<T>) -> Result<T> {
    let _lock = p.write_lock()?;
    let mut stored = load(p)?;
    let out = f(&mut stored)?;
    std::fs::create_dir_all(p.dir.join("index"))?;
    write_json(&path(p), &stored)?;
    Ok(out)
}

fn next_id(s: &mut Stored) -> String {
    let highest = s
        .moments
        .iter()
        .filter_map(|m| m.id.strip_prefix("mo")?.parse::<u64>().ok())
        .max()
        .unwrap_or(0);
    s.last = s.last.max(highest) + 1;
    format!("mo{}", s.last)
}

pub fn all(p: &Project) -> Result<Vec<Moment>> {
    Ok(load(p)?.moments)
}

pub fn find(p: &Project, id: &str) -> Result<Moment> {
    all(p)?
        .into_iter()
        .find(|m| m.id == id)
        .ok_or_else(|| not_found(format!("there's no moment {id}. `moments` lists them.")))
}

/// The words of "m1.w10..m1.w15" (or one id): the clip and the first and
/// last word's index.
fn parse_words(spec: &str) -> Result<(String, usize, usize)> {
    let (a, b) = spec.split_once("..").unwrap_or((spec, spec));
    let (media_a, ia) = crate::commands::parse_word_id(a)?;
    let (media_b, ib) = crate::commands::parse_word_id(b)?;
    if media_a != media_b {
        return Err(invalid("a moment's words stay inside one clip"));
    }
    Ok((media_a, ia.min(ib), ia.max(ib)))
}

fn words_of(p: &Project, spec: &str) -> Result<(String, Vec<Word>)> {
    let (media, lo, hi) = parse_words(spec)?;
    let transcript = p
        .transcript(&media)?
        .ok_or_else(|| conflict(format!("clip {media} isn't transcribed yet")))?;
    if hi >= transcript.words.len() {
        return Err(not_found(format!(
            "clip {media} only has {} words",
            transcript.words.len()
        )));
    }
    Ok((media, transcript.words[lo..=hi].to_vec()))
}

fn quote_of(words: &[Word]) -> String {
    words
        .iter()
        .map(|w| w.text.trim())
        .collect::<Vec<_>>()
        .join(" ")
}

fn first_kept(
    edit: &Edit,
    segs: &[TimelineSegment],
    media: &str,
    words: &[Word],
) -> Option<(SourcePoint, f64)> {
    words.iter().find_map(|w| {
        if !edit::plays(edit, media, w.start, w.end) {
            return None;
        }
        let at = SourcePoint {
            media_id: media.to_string(),
            time: w.start,
        };
        layout::out_time(segs, &at).ok().map(|t| (at, t))
    })
}

/// Where something placed for a moment starts: its first word still in
/// the edit.
pub(crate) fn anchor(
    p: &Project,
    edit: &Edit,
    segs: &[TimelineSegment],
    id: &str,
) -> Result<SourcePoint> {
    let m = find(p, id)?;
    let (media, words) = words_of(p, &m.words)?;
    first_kept(edit, segs, &media, &words)
        .map(|(at, _)| at)
        .ok_or_else(|| {
            conflict(format!(
                "the words of moment {id} are cut from the edit, so nothing can start on them. Bring them back with restore, or use --at."
            ))
        })
}

fn view(
    p: &Project,
    edit: &Edit,
    segs: &[TimelineSegment],
    proposals: &[ProposalView],
    m: &Moment,
) -> Value {
    let found = words_of(p, &m.words).ok();
    let quote = found
        .as_ref()
        .map(|(_, w)| quote_of(w))
        .unwrap_or_else(|| m.quote.clone());
    let at = found
        .as_ref()
        .and_then(|(media, w)| first_kept(edit, segs, media, w))
        .map(|(_, t)| round3(t));
    let range = found.as_ref().map(|(media, w)| {
        (
            media.clone(),
            w.first().map_or(0.0, |x| x.start),
            w.last().map_or(0.0, |x| x.end),
        )
    });
    let within = |at: &SourcePoint| {
        range.as_ref().is_some_and(|(media, a, b)| {
            &at.media_id == media && at.time >= a - 0.05 && at.time <= *b
        })
    };
    let for_it = |graphic_moment: Option<&str>, track: &str, at: &SourcePoint, is_graphic: bool| {
        if is_graphic {
            graphic_moment == Some(m.id.as_str())
        } else {
            // A clip placed on a picture track at its words.
            track.starts_with('v') && track != "v1" && within(at)
        }
    };
    let placed = edit.placed.iter().find(|x| {
        let g = x.graphic.as_deref();
        for_it(
            g.and_then(|g| g.moment.as_deref()),
            &x.track,
            &x.at,
            g.is_some(),
        )
    });
    let waiting = || {
        proposals
            .iter()
            .filter(|x| x.status == ProposalStatus::Proposed)
            .find_map(|x| match &x.operation {
                Operation::PlaceGraphic {
                    item,
                    graphic,
                    track,
                    at,
                    ..
                } if for_it(graphic.moment.as_deref(), track, at, true) => {
                    Some(item.clone().unwrap_or_else(|| x.id.clone()))
                }
                Operation::Place { track, at, .. } if for_it(None, track, at, false) => {
                    Some(x.id.clone())
                }
                _ => None,
            })
    };
    let (state, item) = match (placed, waiting()) {
        (Some(x), _) => ("placed", Some(x.id.clone())),
        (None, Some(id)) => ("waiting", Some(id)),
        (None, None) => ("suggested", None),
    };
    json!({
        "id": m.id,
        "words": m.words,
        "quote": quote,
        "at": at,
        "kind": m.kind,
        "brief": m.brief,
        "state": state,
        "item": item,
    })
}

/// Every moment as `moments` shows it, in the order they play (cut ones
/// last, in the order they were made).
pub fn list_json(p: &Project) -> Result<Value> {
    let edit = p.edit()?;
    let segs = crate::render::segments(p, &edit);
    let proposals = p.proposals()?;
    let mut views: Vec<Value> = all(p)?
        .iter()
        .map(|m| view(p, &edit, &segs, &proposals, m))
        .collect();
    views.sort_by(|a, b| {
        let t = |v: &Value| v["at"].as_f64().unwrap_or(f64::INFINITY);
        t(a).total_cmp(&t(b))
    });
    Ok(json!({ "moments": views }))
}

fn check_kind(kind: &str) -> Result<()> {
    if KINDS.contains(&kind) {
        Ok(())
    } else {
        Err(invalid(format!("--kind is one of {}", KINDS.join(", "))))
    }
}

fn check_brief(brief: &str) -> Result<String> {
    if brief.chars().count() > 500 {
        return Err(invalid("--brief is at most 500 characters"));
    }
    Ok(brief.trim().to_string())
}

pub fn add(p: &Project, words: &str, kind: &str, brief: &str) -> Result<String> {
    check_kind(kind)?;
    let brief = check_brief(brief)?;
    let (media, found) = words_of(p, words)?;
    let (first, last) = match (found.first(), found.last()) {
        (Some(a), Some(b)) => (a.id.clone(), b.id.clone()),
        _ => return Err(invalid("give --words, e.g. m1.w10..m1.w15")),
    };
    let spec = if first == last {
        first
    } else {
        format!("{first}..{last}")
    };
    let _ = media;
    change(p, |s| {
        let id = next_id(s);
        s.moments.push(Moment {
            id: id.clone(),
            words: spec,
            quote: quote_of(&found),
            kind: kind.to_string(),
            brief,
        });
        Ok(id)
    })
}

/// What was placed for it stays placed.
pub fn remove(p: &Project, id: &str) -> Result<()> {
    change(p, |s| {
        let before = s.moments.len();
        s.moments.retain(|m| m.id != id);
        if s.moments.len() == before {
            return Err(not_found(format!("there's no moment {id}")));
        }
        Ok(())
    })
}

pub fn set(p: &Project, id: &str, kind: Option<&str>, brief: Option<&str>) -> Result<()> {
    if kind.is_none() && brief.is_none() {
        return Err(invalid("set needs --kind or --brief"));
    }
    if let Some(k) = kind {
        check_kind(k)?;
    }
    let brief = brief.map(check_brief).transpose()?;
    change(p, |s| {
        let m = s
            .moments
            .iter_mut()
            .find(|m| m.id == id)
            .ok_or_else(|| not_found(format!("there's no moment {id}")))?;
        if let Some(k) = kind {
            m.kind = k.to_string();
        }
        if let Some(b) = brief {
            m.brief = b;
        }
        Ok(())
    })
}

const NUMBER_WORDS: &[&str] = &[
    "zero",
    "one",
    "two",
    "three",
    "four",
    "five",
    "six",
    "seven",
    "eight",
    "nine",
    "ten",
    "eleven",
    "twelve",
    "thirteen",
    "fourteen",
    "fifteen",
    "sixteen",
    "seventeen",
    "eighteen",
    "nineteen",
    "twenty",
    "thirty",
    "forty",
    "fifty",
    "sixty",
    "seventy",
    "eighty",
    "ninety",
    "hundred",
    "thousand",
    "million",
    "billion",
    "trillion",
    "half",
    "dozen",
];
/// Number words that make a figure worth showing on their own.
const SCALES: &[&str] = &[
    "hundred", "thousand", "million", "billion", "trillion", "dozen",
];
/// Words after a number that make it a stat: percent, money.
const UNITS: &[&str] = &[
    "percent", "per", "cent", "dollars", "dollar", "euros", "euro", "pounds", "bucks", "x",
];
/// Words that join number words into one figure ("two point five").
const JOINERS: &[&str] = &["and", "point", "a"];

/// A word as a lowercase token, without the punctuation around it (but
/// keeping %, and currency signs in front).
fn token(text: &str) -> String {
    text.trim()
        .trim_start_matches(|c: char| !(c.is_alphanumeric() || "$€£".contains(c)))
        .trim_end_matches(|c: char| !(c.is_alphanumeric() || c == '%'))
        .to_lowercase()
}

fn has_digit(t: &str) -> bool {
    t.chars().any(|c| c.is_ascii_digit())
}

/// "2024" or "1999" on its own: a year, not a stat.
fn is_year(t: &str) -> bool {
    t.len() == 4 && t.parse::<u32>().is_ok_and(|y| (1900..=2099).contains(&y))
}

/// "1st", "22nd": an ordinal, not a stat.
fn is_ordinal(t: &str) -> bool {
    ["st", "nd", "rd", "th"].iter().any(|s| {
        t.strip_suffix(s)
            .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
    })
}

fn is_number(t: &str) -> bool {
    (has_digit(t) && !is_ordinal(t)) || NUMBER_WORDS.contains(&t)
}

/// Whether a run of number words is a figure worth a graphic: digits (not a
/// lone year), a percentage, money or a big round number.
fn is_stat(run: &[String]) -> bool {
    let lone_year = run.len() == 1 && is_year(&run[0]);
    !lone_year
        && run.iter().any(|t| {
            (has_digit(t) && !is_ordinal(t))
                || t.contains('%')
                || t.starts_with(['$', '€', '£'])
                || SCALES.contains(&t.as_str())
                || UNITS.contains(&t.as_str())
        })
}

fn ends_sentence(text: &str) -> bool {
    text.trim_end().ends_with(['.', '?', '!'])
}

/// Stats in one clip's words: (first, last) word indexes, the run of
/// number words plus up to three words after it in the same sentence.
fn stats_in(words: &[Word], kept: impl Fn(&Word) -> bool) -> Vec<(usize, usize)> {
    let tokens: Vec<String> = words.iter().map(|w| token(&w.text)).collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < words.len() {
        if !is_number(&tokens[i]) || !kept(&words[i]) {
            i += 1;
            continue;
        }
        let mut j = i;
        while j + 1 < words.len() && kept(&words[j + 1]) && !ends_sentence(&words[j].text) {
            let next = &tokens[j + 1];
            let joined =
                JOINERS.contains(&next.as_str()) && tokens.get(j + 2).is_some_and(|t| is_number(t));
            if is_number(next) || UNITS.contains(&next.as_str()) || joined {
                j += 1;
            } else {
                break;
            }
        }
        if !is_stat(&tokens[i..=j]) {
            i = j + 1;
            continue;
        }
        let mut k = j;
        while k < j + 3
            && k + 1 < words.len()
            && kept(&words[k + 1])
            && !ends_sentence(&words[k].text)
            && !words[k].text.trim_end().ends_with(',')
        {
            k += 1;
        }
        out.push((i, k));
        i = k + 1;
    }
    out
}

/// Add a moment for each spoken number, percentage or sum of money in the
/// main video that no moment covers yet (kind graphic, brief "Stat: …").
/// Agents add every other kind of moment themselves.
pub fn suggest(p: &Project) -> Result<Vec<String>> {
    let edit = p.edit()?;
    let mut found: Vec<(String, Vec<Word>, usize, usize)> = Vec::new();
    for clip in edit.clips.iter().filter(|c| c.enabled) {
        let Some(t) = p.transcript(&clip.media_id)? else {
            continue;
        };
        let kept = |w: &Word| edit::plays(&edit, &clip.media_id, w.start, w.end);
        for (a, b) in stats_in(&t.words, kept) {
            found.push((clip.media_id.clone(), t.words.clone(), a, b));
        }
    }
    change(p, |s| {
        let mut covered: Vec<(String, usize, usize)> = s
            .moments
            .iter()
            .filter_map(|m| parse_words(&m.words).ok())
            .collect();
        let mut added = Vec::new();
        for (media, words, a, b) in found {
            let overlaps = covered
                .iter()
                .any(|(m, lo, hi)| m == &media && a <= *hi && b >= *lo);
            if overlaps {
                continue;
            }
            let quote = quote_of(&words[a..=b]);
            let brief = format!(
                "Stat: {}",
                quote.trim_end_matches(|c: char| ".,;:!?".contains(c))
            );
            let id = next_id(s);
            s.moments.push(Moment {
                id: id.clone(),
                words: format!("{}..{}", words[a].id, words[b].id),
                quote,
                kind: "graphic".into(),
                brief,
            });
            covered.push((media, a, b));
            added.push(id);
        }
        Ok(added)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(text: &str) -> Vec<Word> {
        text.split(' ')
            .enumerate()
            .map(|(i, t)| Word {
                id: format!("m1.w{i}"),
                start: i as f64,
                end: i as f64 + 0.8,
                text: t.into(),
            })
            .collect()
    }

    fn found(text: &str) -> Vec<String> {
        let w = words(text);
        stats_in(&w, |_| true)
            .into_iter()
            .map(|(a, b)| quote_of(&w[a..=b]))
            .collect()
    }

    #[test]
    fn spoken_numbers_percentages_and_money_are_stats() {
        assert_eq!(
            found("We grew 40% in a year and saved $5,000 every month."),
            vec!["40% in a year", "$5,000 every month."]
        );
        assert_eq!(
            found("About two point five million people watch."),
            vec!["two point five million people watch."]
        );
        assert_eq!(
            found("It costs 30 dollars, which is fine."),
            vec!["30 dollars,"]
        );
    }

    #[test]
    fn plain_counting_years_and_ordinals_are_not() {
        assert!(found("One of the things I love is this.").is_empty());
        assert!(found("Back in 2024 we started.").is_empty());
        assert!(found("The 1st step is easy.").is_empty());
        assert!(found("I have two kids.").is_empty());
    }

    #[test]
    fn cut_words_are_skipped() {
        let w = words("We grew 40% this year.");
        assert!(stats_in(&w, |x| x.id != "m1.w2").is_empty());
        // Context stops at a cut word.
        let quotes: Vec<String> = stats_in(&w, |x| x.id != "m1.w4")
            .into_iter()
            .map(|(a, b)| quote_of(&w[a..=b]))
            .collect();
        assert_eq!(quotes, vec!["40% this"]);
    }

    #[test]
    fn ids_are_never_reused() {
        let mut s = Stored::default();
        assert_eq!(next_id(&mut s), "mo1");
        s.moments.push(Moment {
            id: "mo1".into(),
            words: "m1.w0".into(),
            quote: String::new(),
            kind: "graphic".into(),
            brief: String::new(),
        });
        assert_eq!(next_id(&mut s), "mo2");
        s.moments.clear();
        assert_eq!(next_id(&mut s), "mo3");
    }
}

use std::io::{BufReader, ErrorKind, Read};
use std::path::Path;
use std::process::Stdio;

use serde::Serialize;

use crate::edit::{merge, subtract};
use crate::error::{conflict, tool_missing, Error, Result};
use crate::model::{Author, Operation, ProposalView, TimeRange, Word};
use crate::project::Project;
use crate::tools::Tools;
use crate::util::{command, last_lines, round3};

pub const DEFAULT_MAX_PAUSE: f64 = 0.6;
pub const DEFAULT_KEEP_PAUSE: f64 = 0.15;

#[derive(Debug, Clone)]
pub struct CleanOptions {
    /// Pauses longer than this (seconds) are shortened.
    pub max_pause: f64,
    /// How much of each pause to keep on both sides (seconds).
    pub keep_pause: f64,
    pub pauses: bool,
    pub fillers: bool,
    pub retakes: bool,
    pub no_speech: bool,
}

impl Default for CleanOptions {
    fn default() -> Self {
        Self {
            max_pause: DEFAULT_MAX_PAUSE,
            keep_pause: DEFAULT_KEEP_PAUSE,
            pauses: true,
            fillers: true,
            retakes: true,
            no_speech: true,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct CreatedProposal {
    pub id: String,
    pub summary: String,
    pub reason: String,
}

/// Levels are read in 10 ms blocks, averaged over 50 ms.
const RATE: usize = 16_000;
const BLOCK: usize = 160;
const WINDOW: usize = 5;
/// Seconds; anything shorter is the space between words.
const SHORTEST_SILENCE: f64 = 0.3;
/// How far (dB) under a recording's own speech a pause sits.
const UNDER_SPEECH: f64 = 20.0;
/// dB. Without speech in a recording, its room would set the level.
const ALWAYS_SILENT: f64 = -47.0;

/// Measured against the recording's own speech: a phone turns its microphone
/// up between words, so no fixed limit fits.
pub fn detect_silences(tools: &Tools, path: &Path, duration: f64) -> Result<Vec<(f64, f64)>> {
    Ok(silences(&block_powers(tools, path)?, duration))
}

fn block_powers(tools: &Tools, path: &Path) -> Result<Vec<f64>> {
    let mut child = command(tools.ffmpeg()?)
        .args(["-hide_banner", "-v", "error", "-nostdin", "-i"])
        .arg(path)
        // Sound that starts late or has holes keeps its place in the file.
        .args(["-map", "0:a:0", "-af", "aresample=async=1:first_pts=0"])
        .args(["-ac", "1", "-ar"])
        .arg(RATE.to_string())
        .args(["-f", "s16le", "-"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| tool_missing(format!("could not start ffmpeg: {e}")))?;
    let mut powers = Vec::new();
    if let Some(stdout) = child.stdout.take() {
        let mut sound = BufReader::new(stdout);
        let mut block = [0u8; BLOCK * 2];
        loop {
            match sound.read_exact(&mut block) {
                Ok(()) => {}
                Err(e) if e.kind() == ErrorKind::UnexpectedEof => break,
                Err(e) => return Err(e.into()),
            }
            let sum: f64 = block
                .as_chunks::<2>()
                .0
                .iter()
                .map(|b| (f64::from(i16::from_le_bytes(*b)) / 32768.0).powi(2))
                .sum();
            powers.push(sum / BLOCK as f64);
        }
    }
    let out = child.wait_with_output()?;
    if !out.status.success() {
        return Err(Error::ToolFailed {
            tool: "ffmpeg (pause detection)".into(),
            code: out.status.code(),
            stderr: last_lines(&String::from_utf8_lossy(&out.stderr), 15),
        });
    }
    Ok(powers)
}

/// Speech holds nearly all the energy, however long the silences around it.
fn speech_power(powers: &[f64]) -> f64 {
    let mut loudest = powers.to_vec();
    loudest.sort_by(|a, b| b.total_cmp(a));
    let half = powers.iter().sum::<f64>() / 2.0;
    let mut heard = 0.0;
    loudest
        .into_iter()
        .find(|p| {
            heard += p;
            heard >= half
        })
        .unwrap_or(0.0)
}

fn silences(powers: &[f64], duration: f64) -> Vec<(f64, f64)> {
    let mean = |p: &[f64]| p.iter().sum::<f64>() / p.len().max(1) as f64;
    let limit = (speech_power(powers) * 10f64.powf(-UNDER_SPEECH / 10.0))
        .max(10f64.powf(ALWAYS_SILENT / 10.0));

    let seconds = BLOCK as f64 / RATE as f64;
    let half = WINDOW / 2;
    let quiet =
        |i: usize| mean(&powers[i.saturating_sub(half)..(i + half + 1).min(powers.len())]) < limit;
    let mut out = Vec::new();
    let mut start = None;
    for i in 0..=powers.len() {
        if i < powers.len() && quiet(i) {
            // The first levels are averaged over less, so they can jump.
            start.get_or_insert(if i < WINDOW { 0 } else { i });
        } else if let Some(from) = start.take() {
            let end = if i == powers.len() {
                duration.max(i as f64 * seconds)
            } else {
                i as f64 * seconds
            };
            let from = from as f64 * seconds;
            if end - from >= SHORTEST_SILENCE {
                out.push((round3(from), round3(end)));
            }
        }
    }
    out
}

pub fn analyze_pauses(tools: &Tools, project: &Project, media_id: &str) -> Result<Vec<(f64, f64)>> {
    let item = project.media(media_id)?;
    if !item.info.has_audio {
        return Ok(Vec::new());
    }
    let silences = detect_silences(tools, &project.media_path(item), item.info.duration)?;
    project.save_silences(media_id, &silences)?;
    if let Some(mut transcript) = project.heard(media_id)? {
        refine_words(&mut transcript.words, &silences);
        project.save_transcript(&transcript)?;
    }
    Ok(silences)
}

/// whisper often stretches a word across the pause after it (or before it);
/// the measured audio silence is more accurate, so it wins.
pub(crate) fn refine_words(words: &mut [Word], silences: &[(f64, f64)]) {
    for w in words.iter_mut() {
        for &(s, e) in silences {
            if e - s < 0.25 {
                continue;
            }
            if s > w.start + 0.08 && s < w.end {
                w.end = round3(s + 0.03);
            }
            if s <= w.start && e > w.start && e < w.end - 0.08 {
                w.start = round3((e - 0.03).max(s));
            }
        }
        if w.end < w.start + 0.05 {
            w.end = round3(w.start + 0.05);
        }
    }
}

pub(crate) const FILLERS: [&str; 14] = [
    "um", "umm", "uh", "uhh", "uhm", "erm", "er", "ah", "ahh", "hmm", "hm", "mm", "mhm", "eh",
];

pub(crate) fn normalize(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

pub(crate) fn pause_cuts(
    silences: &[(f64, f64)],
    words: &[Word],
    clip: (f64, f64),
    opts: &CleanOptions,
) -> Vec<(f64, f64)> {
    let protect: Vec<(f64, f64)> = words
        .iter()
        .map(|w| (w.start - 0.04, w.end + 0.04))
        .collect();
    let mut cuts = Vec::new();
    for &(s, e) in silences {
        let (s, e) = (s.max(clip.0), e.min(clip.1));
        if e - s <= opts.max_pause {
            continue;
        }
        let a = if s <= clip.0 + 0.05 {
            s
        } else {
            s + opts.keep_pause
        };
        let b = if e >= clip.1 - 0.05 {
            e
        } else {
            e - opts.keep_pause
        };
        for (x, y) in subtract(&[(a, b)], &protect) {
            if y - x >= 0.15 {
                cuts.push((round3(x), round3(y)));
            }
        }
    }
    cuts
}

pub(crate) fn filler_cuts(words: &[Word]) -> Vec<(f64, f64)> {
    let mut cuts = Vec::new();
    for (i, w) in words.iter().enumerate() {
        if !FILLERS.contains(&normalize(&w.text).as_str()) {
            continue;
        }
        let lo = if i > 0 { words[i - 1].end } else { 0.0 };
        let hi = if i + 1 < words.len() {
            words[i + 1].start
        } else {
            w.end + 0.2
        };
        let a = (w.start - 0.03).max(lo);
        let b = (w.end + 0.03).min(hi);
        if b > a {
            cuts.push((round3(a), round3(b)));
        }
    }
    cuts
}

/// The first attempt is cut, the retake is kept.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Retake {
    pub start: f64,
    pub end: f64,
    pub phrase: String,
}

pub(crate) fn find_retakes(words: &[Word]) -> Vec<Retake> {
    let tokens: Vec<String> = words.iter().map(|w| normalize(&w.text)).collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < words.len() {
        let mut found: Option<(usize, usize)> = None;
        for j in (i + 2)..words.len() {
            if j - i > 25 || words[j].start - words[i].start > 15.0 {
                break;
            }
            if tokens[i].is_empty() || tokens[i] != tokens[j] {
                continue;
            }
            let mut k = 0;
            while i + k < j
                && j + k < words.len()
                && !tokens[i + k].is_empty()
                && tokens[i + k] == tokens[j + k]
            {
                k += 1;
            }
            let chars: usize = tokens[i..i + k].iter().map(String::len).sum();
            if k >= 3 && chars >= 10 {
                found = Some((j, k));
                break;
            }
        }
        match found {
            Some((j, k)) => {
                let lo = if i > 0 { words[i - 1].end } else { 0.0 };
                let start = (words[i].start - 0.05).max(lo);
                let end = (words[j].start - 0.05).max(start);
                let phrase = words[i..i + k]
                    .iter()
                    .map(|w| w.text.as_str())
                    .collect::<Vec<_>>()
                    .join(" ")
                    .trim_end_matches(|c: char| c.is_ascii_punctuation())
                    .to_string();
                if end - start > 0.2 {
                    out.push(Retake {
                        start: round3(start),
                        end: round3(end),
                        phrase,
                    });
                }
                i = j;
            }
            None => i += 1,
        }
    }
    out
}

/// Whatever their status, so running a clean-up again adds nothing new, and
/// a rejected or undone suggestion isn't made a second time.
#[derive(Debug, Default)]
pub(crate) struct Covered {
    ranges: Vec<TimeRange>,
    clips: Vec<String>,
}

impl Covered {
    pub(crate) fn from_proposals(proposals: &[ProposalView]) -> Self {
        let mut covered = Self::default();
        for p in proposals {
            match &p.operation {
                Operation::RemoveRanges { ranges, .. } => {
                    covered.ranges.extend(ranges.iter().cloned())
                }
                Operation::SetClipEnabled { media_id, .. } => covered.clips.push(media_id.clone()),
                _ => {}
            }
        }
        covered
    }

    pub(crate) fn uncovered(&self, media_id: &str, cuts: Vec<(f64, f64)>) -> Vec<(f64, f64)> {
        let covered: Vec<(f64, f64)> = self
            .ranges
            .iter()
            .filter(|r| r.media_id == media_id)
            .map(|r| (r.start, r.end))
            .collect();
        subtract(&merge(cuts), &covered)
            .into_iter()
            .filter(|(a, b)| b - a >= 0.1)
            .collect()
    }

    pub(crate) fn has_clip(&self, media_id: &str) -> bool {
        self.clips.iter().any(|c| c == media_id)
    }
}

pub fn clean(
    tools: &Tools,
    project: &mut Project,
    opts: &CleanOptions,
    author: &Author,
) -> Result<Vec<CreatedProposal>> {
    let edit = project.edit()?;
    let covered = Covered::from_proposals(&project.proposals()?);
    let mut pauses: Vec<TimeRange> = Vec::new();
    let mut fillers: Vec<TimeRange> = Vec::new();
    let mut retakes: Vec<(TimeRange, String)> = Vec::new();
    let mut silent_clips: Vec<String> = Vec::new();
    let mut transcribed = 0;

    for clip in edit.clips.iter().filter(|c| c.enabled) {
        let item = project.media(&clip.media_id)?;
        let Some(transcript) = project.transcript(&clip.media_id)? else {
            continue;
        };
        transcribed += 1;
        let words: Vec<Word> = transcript
            .words
            .iter()
            .filter(|w| w.end > clip.start && w.start < clip.end)
            .cloned()
            .collect();

        if opts.no_speech && words.len() <= 2 && item.info.duration > 1.0 {
            if !covered.has_clip(&clip.media_id) {
                silent_clips.push(clip.media_id.clone());
            }
            continue;
        }
        let range = |(a, b): (f64, f64)| TimeRange {
            media_id: clip.media_id.clone(),
            start: a,
            end: b,
        };

        if opts.pauses && item.info.has_audio {
            let silences = match project.silences(&clip.media_id)? {
                Some(s) => s,
                None => analyze_pauses(tools, project, &clip.media_id)?,
            };
            let cuts = pause_cuts(&silences, &words, (clip.start, clip.end), opts);
            pauses.extend(
                covered
                    .uncovered(&clip.media_id, cuts)
                    .into_iter()
                    .map(range),
            );
        }
        if opts.fillers {
            let cuts = filler_cuts(&words);
            fillers.extend(
                covered
                    .uncovered(&clip.media_id, cuts)
                    .into_iter()
                    .map(range),
            );
        }
        if opts.retakes {
            for r in find_retakes(&words) {
                for cut in covered.uncovered(&clip.media_id, vec![(r.start, r.end)]) {
                    retakes.push((range(cut), r.phrase.clone()));
                }
            }
        }
    }
    if transcribed == 0 {
        return Err(conflict(
            "no transcripts yet. Run `denkocut transcribe <project>` (or `analyze`) first.",
        ));
    }

    let mut created = Vec::new();
    let mut add = |reason: String, op: Operation| -> Result<()> {
        crate::edit::check_unlocked(&edit, &op)?;
        let (summary, _) = crate::edit::summarize(&op);
        let id = project.propose(author, &reason, op)?;
        created.push(CreatedProposal {
            id,
            summary,
            reason,
        });
        Ok(())
    };
    if !pauses.is_empty() {
        let secs: f64 = pauses.iter().map(|r| r.end - r.start).sum();
        add(
            format!(
                "Shorten {} pause{} longer than {:.1} s, keeping {:.2} s of breathing room ({:.1} s saved).",
                pauses.len(),
                if pauses.len() == 1 { "" } else { "s" },
                opts.max_pause,
                opts.keep_pause,
                secs
            ),
            Operation::RemoveRanges { ranges: pauses, label: "pause".into() },
        )?;
    }
    if !fillers.is_empty() {
        add(
            format!("Remove {} filler words (um, uh, ...).", fillers.len()),
            Operation::RemoveRanges {
                ranges: fillers,
                label: "filler".into(),
            },
        )?;
    }
    for (range, phrase) in retakes {
        add(
            format!(
                "The speaker restarts \"{phrase}\". Keep the second attempt and remove the first."
            ),
            Operation::RemoveRanges {
                ranges: vec![range],
                label: "retake".into(),
            },
        )?;
    }
    for media_id in silent_clips {
        add(
            format!("Clip {media_id} has no speech (likely B-roll). Leave it out of the main edit for now."),
            Operation::SetClipEnabled { media_id, enabled: false },
        )?;
    }
    Ok(created)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ProposalStatus;

    fn w(i: usize, text: &str, start: f64, end: f64) -> Word {
        Word {
            id: format!("m1.w{i}"),
            start,
            end,
            text: text.into(),
        }
    }

    /// From (dB, seconds) pairs.
    fn powers(parts: &[(f64, f64)]) -> Vec<f64> {
        parts
            .iter()
            .flat_map(|(db, secs)| vec![10f64.powf(db / 10.0); (secs * 100.0).round() as usize])
            .collect()
    }

    #[test]
    fn a_recording_with_no_speech_is_one_silence() {
        assert_eq!(silences(&powers(&[(-55.0, 4.0)]), 4.0), vec![(0.0, 4.0)]);
        assert_eq!(silences(&[], 4.0), vec![]);
        let hum = powers(&[(-46.6, 0.02), (-47.1, 3.98)]);
        assert_eq!(silences(&hum, 4.0), vec![(0.0, 4.0)]);
    }

    #[test]
    fn silence_after_the_sound_stops_runs_to_the_end_of_the_clip() {
        let sound = powers(&[(-20.0, 2.0), (-60.0, 1.0)]);
        let found = silences(&sound, 5.0);
        assert_eq!(found.len(), 1);
        assert!((found[0].0 - 2.0).abs() < 0.03, "{found:?}");
        assert_eq!(found[0].1, 5.0);
    }

    #[test]
    fn a_few_words_in_a_long_silence_still_set_the_level() {
        let sound = powers(&[(-38.0, 60.0), (-15.0, 2.0), (-38.0, 60.0)]);
        assert_eq!(silences(&sound, 122.0).len(), 2);
    }

    #[test]
    fn pause_cuts_keep_breathing_room_and_spare_words() {
        let words = vec![w(0, "hello", 0.2, 1.0), w(1, "there", 3.0, 3.5)];
        let cuts = pause_cuts(&[(1.0, 3.0)], &words, (0.0, 4.0), &CleanOptions::default());
        assert_eq!(cuts, vec![(1.15, 2.85)]);
        assert!(pause_cuts(&[(1.0, 1.4)], &words, (0.0, 4.0), &CleanOptions::default()).is_empty());
    }

    #[test]
    fn leading_silence_is_removed_entirely() {
        let words = vec![w(0, "hi", 2.0, 2.4)];
        let cuts = pause_cuts(&[(0.0, 2.0)], &words, (0.0, 3.0), &CleanOptions::default());
        assert_eq!(cuts, vec![(0.0, 1.85)]);
    }

    #[test]
    fn filler_words_are_found() {
        let words = vec![
            w(0, "So,", 0.0, 0.3),
            w(1, "um,", 0.5, 0.8),
            w(2, "yes", 1.0, 1.3),
        ];
        assert_eq!(filler_cuts(&words), vec![(0.47, 0.83)]);
    }

    #[test]
    fn restarted_phrase_is_detected() {
        let text = "Welcome back. Today we are going to Today we are going to talk about editing";
        let mut words = Vec::new();
        let mut t = 0.0;
        for (i, token) in text.split(' ').enumerate() {
            words.push(w(i, token, t, t + 0.3));
            t += 0.4;
        }
        let retakes = find_retakes(&words);
        assert_eq!(retakes.len(), 1);
        assert_eq!(retakes[0].phrase, "Today we are going to");
        // Cut starts at the first "Today" (index 2) and ends before the second (index 7).
        assert!((retakes[0].start - 0.75).abs() < 1e-6);
        assert!((retakes[0].end - 2.75).abs() < 1e-6);
    }

    #[test]
    fn word_boundaries_are_pulled_out_of_silence() {
        // whisper stretched "demo." across the pause that follows it.
        let mut words = vec![
            w(0, "the", 1.0, 1.3),
            w(1, "demo.", 1.4, 4.3),
            w(2, "Today", 4.3, 4.6),
        ];
        refine_words(&mut words, &[(2.0, 4.1)]);
        assert_eq!(words[1].end, 2.03);
        assert_eq!(words[0].end, 1.3);
        let mut words = vec![w(0, "Hello", 0.0, 2.0)];
        refine_words(&mut words, &[(0.0, 1.5)]);
        assert_eq!(words[0].start, 1.47);
    }

    fn proposal(id: &str, status: ProposalStatus, operation: Operation) -> ProposalView {
        ProposalView {
            id: id.into(),
            status,
            author: Author::agent("test"),
            reason: String::new(),
            summary: String::new(),
            seconds_removed: 0.0,
            operation,
            proposed_at: String::new(),
            decided_by: None,
        }
    }

    fn remove(media_id: &str, ranges: &[(f64, f64)]) -> Operation {
        Operation::RemoveRanges {
            ranges: ranges
                .iter()
                .map(|&(start, end)| TimeRange {
                    media_id: media_id.into(),
                    start,
                    end,
                })
                .collect(),
            label: "pause".into(),
        }
    }

    #[test]
    fn earlier_proposals_of_any_status_are_not_proposed_again() {
        let covered = Covered::from_proposals(&[
            proposal("p1", ProposalStatus::Applied, remove("m1", &[(1.0, 2.0)])),
            proposal("p2", ProposalStatus::Rejected, remove("m1", &[(5.0, 6.0)])),
            proposal("p3", ProposalStatus::Undone, remove("m2", &[(0.0, 9.0)])),
        ]);
        let cuts = vec![(1.0, 2.0), (5.0, 6.0), (8.0, 9.0)];
        assert_eq!(covered.uncovered("m1", cuts.clone()), vec![(8.0, 9.0)]);
        assert!(covered.uncovered("m2", cuts).is_empty());
    }

    #[test]
    fn a_partly_covered_cut_keeps_only_its_new_part_and_drops_slivers() {
        let covered = Covered::from_proposals(&[proposal(
            "p1",
            ProposalStatus::Proposed,
            remove("m1", &[(1.0, 2.0)]),
        )]);
        assert_eq!(covered.uncovered("m1", vec![(0.5, 2.05)]), vec![(0.5, 1.0)]);
        assert_eq!(
            covered.uncovered("m3", vec![(0.5, 2.05)]),
            vec![(0.5, 2.05)]
        );
    }

    #[test]
    fn a_clip_with_an_include_or_leave_out_proposal_is_covered() {
        let covered = Covered::from_proposals(&[proposal(
            "p1",
            ProposalStatus::Rejected,
            Operation::SetClipEnabled {
                media_id: "m2".into(),
                enabled: false,
            },
        )]);
        assert!(covered.has_clip("m2"));
        assert!(!covered.has_clip("m1"));
    }

    #[test]
    fn normal_speech_has_no_retakes() {
        let text = "the quick brown fox jumps over the lazy dog and the quick cat";
        let words: Vec<Word> = text
            .split(' ')
            .enumerate()
            .map(|(i, s)| w(i, s, i as f64 * 0.4, i as f64 * 0.4 + 0.3))
            .collect();
        assert!(find_retakes(&words).is_empty());
    }
}

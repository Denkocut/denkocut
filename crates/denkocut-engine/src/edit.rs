// SPDX-License-Identifier: AGPL-3.0-only

use std::collections::HashMap;

use crate::error::{locked, Error, Result};
use crate::model::{
    AudioJoin, CaptionText, ClipUse, Edit, Event, Insert, InsertCut, Marker, MediaItem, MediaKind,
    Operation, Placed, ProposalStatus, ProposalView, Removal, Side, SideOff, SourcePoint,
    SpeedRange, Splice, TimeRange, TimelineSegment, Track, TrackKind, Transition, Word, WordText,
};
use crate::util::round3;

/// Kept pieces shorter than this are dropped: about four frames, shorter than
/// any real word, and on screen just a flash between two cuts.
pub const MIN_SEGMENT: f64 = 0.15;

pub fn merge(mut ranges: Vec<(f64, f64)>) -> Vec<(f64, f64)> {
    ranges.retain(|(a, b)| b > a);
    ranges.sort_by(|x, y| x.0.total_cmp(&y.0));
    let mut out: Vec<(f64, f64)> = Vec::new();
    for (a, b) in ranges {
        if let Some(last) = out.last_mut() {
            if a <= last.1 {
                if b > last.1 {
                    last.1 = b;
                }
                continue;
            }
        }
        out.push((a, b));
    }
    out
}

pub fn subtract(base: &[(f64, f64)], cuts: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let cuts = merge(cuts.to_vec());
    let mut out = Vec::new();
    for &(a, b) in base {
        let mut pieces = vec![(a, b)];
        for &(c, d) in &cuts {
            let mut next = Vec::new();
            for (x, y) in pieces {
                if d <= x || c >= y {
                    next.push((x, y));
                    continue;
                }
                if c > x {
                    next.push((x, c));
                }
                if d < y {
                    next.push((d, y));
                }
            }
            pieces = next;
        }
        out.extend(pieces);
    }
    out
}

/// The starting point: every video clip in media-list order (stills and
/// sounds are never in it), nothing removed. Videos added with
/// `--leave-out` are there but left out until placed.
pub fn base_edit(media: &[MediaItem]) -> Edit {
    let clips = media
        .iter()
        .filter(|m| m.kind == MediaKind::Video && !m.info.is_still_image)
        .map(|m| ClipUse {
            media_id: m.id.clone(),
            start: 0.0,
            end: m.info.duration,
            enabled: !m.starts_left_out,
        })
        .collect();
    Edit {
        clips,
        ..Edit::default()
    }
}

const SAME: f64 = 0.0005;

fn same_point(a: &SourcePoint, b: &SourcePoint) -> bool {
    a.media_id == b.media_id && (a.time - b.time).abs() < SAME
}

/// A transition matches within a frame and a half, since cuts move onto the
/// frame grid when they render.
pub fn transition_at<'a>(
    edit: &'a Edit,
    media_id: &str,
    time: f64,
    fps: u32,
) -> Option<&'a Transition> {
    let tolerance = 1.5 / fps.max(1) as f64;
    edit.transitions
        .iter()
        .find(|t| t.at.media_id == media_id && (t.at.time - time).abs() <= tolerance)
}

fn cut_speeds(edit: &mut Edit, media_id: &str, start: f64, end: f64) {
    let mut kept = Vec::new();
    for r in edit.speeds.drain(..) {
        if r.media_id != media_id {
            kept.push(r);
            continue;
        }
        for (a, b) in subtract(&[(r.start, r.end)], &[(start, end)]) {
            kept.push(SpeedRange {
                start: a,
                end: b,
                ..r.clone()
            });
        }
    }
    edit.speeds = kept;
}

pub fn speed_at(edit: &Edit, media_id: &str, t: f64) -> f64 {
    edit.speeds
        .iter()
        .rev()
        .find(|r| r.media_id == media_id && t >= r.start && t < r.end)
        .map(|r| r.speed)
        .unwrap_or(1.0)
}

pub fn sides_off(edit: &Edit, side: Side, media_id: &str) -> Vec<(f64, f64)> {
    merge(
        edit.sides_off
            .iter()
            .filter(|s| s.side == side && s.media_id == media_id)
            .map(|s| (s.start, s.end))
            .collect(),
    )
}

/// Where a track sits: video tracks from the highest number down to V1,
/// then audio tracks from A1 up (a Captions track, only in old projects,
/// between them).
fn track_order(t: &Track) -> (u8, i64) {
    match t.kind {
        TrackKind::Video => (0, -(t.number() as i64)),
        TrackKind::Captions => (1, 0),
        TrackKind::Audio => (2, t.number() as i64),
    }
}

pub fn locked_error(track: &Track) -> Error {
    locked(format!(
        "track {} is locked. Unlock it first.",
        track.id.to_uppercase()
    ))
}

pub fn check_unlocked(edit: &Edit, op: &Operation) -> Result<()> {
    for id in op.tracks_touched(edit) {
        if let Some(t) = edit.tracks.iter().find(|t| t.id == id && t.locked) {
            return Err(locked_error(t));
        }
    }
    Ok(())
}

pub fn ensure_track(edit: &mut Edit, id: &str) {
    if edit.tracks.iter().any(|t| t.id == id) {
        return;
    }
    edit.tracks.push(Track::new(id));
    edit.tracks.sort_by_key(track_order);
}

pub fn next_track_id(edit: &Edit, kind: TrackKind) -> String {
    let prefix = if kind == TrackKind::Video { 'v' } else { 'a' };
    let highest = edit
        .tracks
        .iter()
        .filter(|t| t.kind == kind)
        .map(Track::number)
        .max()
        .unwrap_or(1);
    format!("{prefix}{}", highest + 1)
}

fn spliced(op_id: &str, s: &Splice) -> Insert {
    Insert {
        id: op_id.to_string(),
        at: s.at.clone(),
        media_id: s.media_id.clone(),
        start: s.start,
        end: s.end,
        cut: Vec::new(),
    }
}

/// A cut reaches footage already spliced in: the part of each range inside
/// it is cut there too (with `gap`, leaving black and silence).
fn cut_inserts(edit: &mut Edit, ranges: &[TimeRange], gap: bool) {
    for insert in &mut edit.inserts {
        for r in ranges.iter().filter(|r| r.media_id == insert.media_id) {
            let (start, end) = (r.start.max(insert.start), r.end.min(insert.end));
            if end > start {
                insert.cut.push(InsertCut { start, end, gap });
            }
        }
    }
}

pub fn apply_operation(edit: &mut Edit, op_id: &str, op: &Operation) {
    apply_one(edit, op_id, op);
    edit.applied.push(op_id.to_string());
}

fn apply_one(edit: &mut Edit, op_id: &str, op: &Operation) {
    match op {
        Operation::RemoveRanges { ranges, label } => {
            for r in ranges {
                if r.end > r.start {
                    edit.removed.push(Removal {
                        op_id: op_id.to_string(),
                        media_id: r.media_id.clone(),
                        start: r.start,
                        end: r.end,
                        label: label.clone(),
                        gap: false,
                    });
                }
            }
            cut_inserts(edit, ranges, false);
        }
        Operation::RemoveWithGap { ranges } => {
            for r in ranges.iter().filter(|r| r.end > r.start) {
                edit.removed.push(Removal {
                    op_id: op_id.to_string(),
                    media_id: r.media_id.clone(),
                    start: r.start,
                    end: r.end,
                    label: "delete".into(),
                    gap: true,
                });
            }
            cut_inserts(edit, ranges, true);
        }
        Operation::CloseGap { ranges } => {
            for removal in edit.removed.iter_mut().filter(|x| x.gap) {
                let overlaps = ranges.iter().any(|r| {
                    r.media_id == removal.media_id
                        && r.start < removal.end - SAME
                        && r.end > removal.start + SAME
                });
                if overlaps {
                    removal.gap = false;
                }
            }
            for insert in &mut edit.inserts {
                for c in insert.cut.iter_mut().filter(|c| c.gap) {
                    if ranges.iter().any(|r| {
                        r.media_id == insert.media_id
                            && r.start < c.end - SAME
                            && r.end > c.start + SAME
                    }) {
                        c.gap = false;
                    }
                }
            }
        }
        Operation::Insert { insert } => {
            edit.inserts.retain(|i| i.id != op_id);
            edit.inserts.push(spliced(op_id, insert));
        }
        Operation::ReplaceRange {
            remove,
            remove_inserts,
            insert,
        } => {
            apply_one(
                edit,
                op_id,
                &Operation::RemoveRanges {
                    ranges: remove.clone(),
                    label: "replace".into(),
                },
            );
            edit.inserts
                .retain(|i| i.id != op_id && !remove_inserts.contains(&i.id));
            edit.inserts.push(spliced(op_id, insert));
        }
        Operation::RemoveInsert { id } => edit.inserts.retain(|i| &i.id != id),
        Operation::SetAudioJoin {
            from,
            to,
            kind,
            seconds,
        } => {
            edit.audio_joins
                .retain(|j| !(same_point(&j.from, from) && same_point(&j.to, to)));
            if kind != "straight" && *seconds > 0.0 {
                edit.audio_joins.push(AudioJoin {
                    from: from.clone(),
                    to: to.clone(),
                    kind: kind.clone(),
                    seconds: *seconds,
                });
            }
        }
        Operation::SetAudio { crossfade_frames } => {
            edit.audio.crossfade_frames = Some(*crossfade_frames);
        }
        Operation::SetRoomTone { on } => {
            edit.audio.room_tone_off = !on;
        }
        Operation::RestoreRanges { ranges } => {
            let mut kept = Vec::new();
            for removal in edit.removed.drain(..) {
                let cuts: Vec<(f64, f64)> = ranges
                    .iter()
                    .filter(|r| r.media_id == removal.media_id)
                    .map(|r| (r.start, r.end))
                    .collect();
                if cuts.is_empty() {
                    kept.push(removal);
                    continue;
                }
                for (a, b) in subtract(&[(removal.start, removal.end)], &cuts) {
                    kept.push(Removal {
                        start: a,
                        end: b,
                        ..removal.clone()
                    });
                }
            }
            edit.removed = kept;
            // Footage brought back plays again where it was spliced in, too.
            for insert in &mut edit.inserts {
                let back: Vec<(f64, f64)> = ranges
                    .iter()
                    .filter(|r| r.media_id == insert.media_id)
                    .map(|r| (r.start, r.end))
                    .collect();
                if back.is_empty() {
                    continue;
                }
                insert.cut = insert
                    .cut
                    .iter()
                    .flat_map(|c| {
                        subtract(&[(c.start, c.end)], &back)
                            .into_iter()
                            .map(|(start, end)| InsertCut {
                                start,
                                end,
                                gap: c.gap,
                            })
                    })
                    .collect();
            }
        }
        Operation::SetClipEnabled { media_id, enabled } => {
            if let Some(c) = edit.clips.iter_mut().find(|c| &c.media_id == media_id) {
                c.enabled = *enabled;
            }
        }
        Operation::SetClipBounds {
            media_id,
            start,
            end,
        } => {
            if let Some(c) = edit.clips.iter_mut().find(|c| &c.media_id == media_id) {
                if end > start {
                    c.start = start.max(0.0);
                    c.end = *end;
                }
            }
        }
        Operation::SetClipOrder { order } => {
            let mut reordered: Vec<ClipUse> = Vec::new();
            for id in order {
                if let Some(pos) = edit.clips.iter().position(|c| &c.media_id == id) {
                    reordered.push(edit.clips.remove(pos));
                }
            }
            reordered.append(&mut edit.clips);
            edit.clips = reordered;
        }
        Operation::SetCaptions {
            enabled,
            style,
            max_words,
            position,
            lines,
            case,
            size,
            highlight_word,
            highlight_color,
            follow_transcript,
            horizontal,
            place_horizontal,
            place_vertical,
            box_color,
            box_text_color,
            emphasis_color,
            font,
        } => {
            let c = &mut edit.captions;
            if let Some(e) = enabled {
                c.enabled = *e;
            }
            if let Some(s) = style {
                // The older looks. Picking one turned the highlight off, as
                // only the "highlight" style had it then.
                let (name, highlight) = match s.as_str() {
                    "bold" => ("outline", Some(false)),
                    "clean" | "minimal" => ("shadow", Some(false)),
                    other => (other, None),
                };
                c.style = name.to_string();
                if let Some(h) = highlight {
                    c.highlight_word = h;
                }
            }
            if let Some(m) = max_words {
                c.max_words = (*m).clamp(1, 12);
            }
            if let Some(p) = position {
                c.position = p.clone();
            }
            if let Some(l) = lines {
                c.lines = (*l).min(2);
            }
            if let Some(x) = case {
                c.case = x.clone();
            }
            if let Some(x) = size {
                c.size = (*x).clamp(50, 200);
            }
            if let Some(h) = highlight_word {
                c.highlight_word = *h;
            }
            if let Some(h) = highlight_color {
                c.highlight_color = h.clone();
            }
            if let Some(f) = follow_transcript {
                c.follow_transcript = *f;
            }
            if let Some(h) = horizontal {
                c.horizontal = *h;
            }
            if let Some(y) = place_horizontal {
                c.place_horizontal = place(*y);
            }
            if let Some(y) = place_vertical {
                c.place_vertical = place(*y);
            }
            if let Some(x) = box_color {
                c.box_color = x.clone();
            }
            if let Some(x) = box_text_color {
                c.box_text_color = x.clone();
            }
            if let Some(x) = emphasis_color {
                c.emphasis_color = x.clone();
            }
            if let Some(x) = font {
                c.font = x.clone();
            }
        }
        Operation::SetEmphasis { words, on } => {
            // Marked off, a word stays off: the "keywords" style won't pick it.
            edit.emphasis.retain(|w| !words.contains(w));
            edit.emphasis_off.retain(|w| !words.contains(w));
            if *on {
                edit.emphasis.extend(words.iter().cloned());
            } else {
                edit.emphasis_off.extend(words.iter().cloned());
            }
        }
        Operation::SetCaptionBreak { word, kind } => {
            edit.caption_breaks.retain(|b| &b.word != word);
            if let Some(kind) = kind {
                edit.caption_breaks.push(crate::model::CaptionBreak {
                    word: word.clone(),
                    join: kind == "join",
                });
            }
        }
        Operation::SetCaptionText { at, words, text } => {
            // One caption has one text: it replaces any written over the
            // same words.
            edit.caption_texts
                .retain(|t| !t.words.iter().any(|w| words.contains(w)));
            if let Some(text) = text {
                edit.caption_texts.push(CaptionText {
                    at: at.clone(),
                    words: words.clone(),
                    text: text.clone(),
                });
            }
        }
        Operation::SetWordText {
            media_id,
            start,
            text,
            ..
        } => {
            // One word has one spelling: it replaces any written before.
            edit.word_texts
                .retain(|t| !(&t.media_id == media_id && (t.start - start).abs() < WORD_SAME));
            if let Some(text) = text {
                edit.word_texts.push(WordText {
                    media_id: media_id.clone(),
                    start: *start,
                    text: text.clone(),
                });
            }
        }
        Operation::Place {
            track,
            new_track,
            media_id,
            at,
            src_in,
            length,
            gain_db,
            leave_out_of_main,
            reanchor,
        } => {
            for r in reanchor {
                if let Some(p) = edit.placed.iter_mut().find(|p| p.id == r.id) {
                    p.at = r.at.clone();
                }
            }
            if *new_track {
                ensure_track(edit, track);
            }
            if *leave_out_of_main {
                if let Some(c) = edit.clips.iter_mut().find(|c| &c.media_id == media_id) {
                    c.enabled = false;
                }
            }
            if edit.tracks.iter().any(|t| &t.id == track) && *length > 0.0 {
                edit.placed.retain(|p| p.id != op_id);
                edit.placed.push(Placed {
                    id: op_id.to_string(),
                    track: track.clone(),
                    media_id: media_id.clone(),
                    at: at.clone(),
                    src_in: src_in.max(0.0),
                    length: *length,
                    gain_db: *gain_db,
                    fade_in: 0.0,
                    fade_out: 0.0,
                    duck_db: 0.0,
                    speed: 1.0,
                    transform: Default::default(),
                    keyframes: Vec::new(),
                    playback: Default::default(),
                    grade: Default::default(),
                    graphic: None,
                });
            }
        }
        Operation::MovePlaced {
            id,
            track,
            new_track,
            at,
        } => {
            if *new_track {
                ensure_track(edit, track);
            }
            let exists = edit.tracks.iter().any(|t| &t.id == track);
            if let Some(p) = edit.placed.iter_mut().find(|p| &p.id == id) {
                if exists {
                    p.track = track.clone();
                }
                p.at = at.clone();
            }
        }
        Operation::Unplace { id } => edit.placed.retain(|p| &p.id != id),
        Operation::PlaceInSequence { media_id, before } => {
            if let Some(pos) = edit.clips.iter().position(|c| &c.media_id == media_id) {
                let mut clip = edit.clips.remove(pos);
                clip.enabled = true;
                let at = before
                    .as_ref()
                    .and_then(|b| edit.clips.iter().position(|c| &c.media_id == b))
                    .unwrap_or(edit.clips.len());
                edit.clips.insert(at, clip);
            }
        }
        Operation::AddTrack { id } => ensure_track(edit, id),
        Operation::RemoveTrack { id } => {
            if !Track::new(id).is_main() {
                edit.tracks.retain(|t| &t.id != id);
                edit.placed.retain(|p| &p.track != id);
            }
        }
        Operation::SetTrack {
            id,
            hidden,
            muted,
            locked,
        } => {
            if let Some(t) = edit.tracks.iter_mut().find(|t| &t.id == id) {
                if let Some(h) = hidden {
                    t.hidden = *h;
                }
                if let Some(m) = muted {
                    t.muted = *m;
                }
                if let Some(l) = locked {
                    t.locked = *l;
                }
            }
        }
        Operation::Steps { steps, .. } => {
            for step in steps {
                apply_one(edit, op_id, step);
            }
        }
        Operation::Split { at } => {
            if !edit.splits.iter().any(|s| same_point(s, at)) {
                edit.splits.push(at.clone());
            }
        }
        Operation::Join { at } => edit.splits.retain(|s| !same_point(s, at)),
        Operation::SplitPlaced { id, offset, at } => {
            if let Some(pos) = edit.placed.iter().position(|p| &p.id == id) {
                let first = &mut edit.placed[pos];
                if *offset > 0.04 && *offset < first.length - 0.04 {
                    let second = Placed {
                        id: op_id.to_string(),
                        at: at.clone(),
                        src_in: first.src_in + offset * first.speed,
                        length: first.length - offset,
                        ..first.clone()
                    };
                    first.length = *offset;
                    edit.placed.retain(|p| p.id != op_id);
                    edit.placed.push(second);
                }
            }
        }
        Operation::SetSpeed {
            media_id,
            start,
            end,
            speed,
        } => {
            if end > start {
                cut_speeds(edit, media_id, *start, *end);
                // A piece's bounds are snapped to frames, so what's left of
                // an older range beside them can be a sliver too short to
                // be a piece. It joins the new stretch instead of lingering.
                let (mut start, mut end) = (*start, *end);
                edit.speeds.retain(|r| {
                    let sliver = r.media_id == *media_id && r.end - r.start < MIN_SEGMENT;
                    if sliver && r.start <= end + SAME && r.end >= start - SAME {
                        start = start.min(r.start);
                        end = end.max(r.end);
                    }
                    !sliver
                });
                if (speed - 1.0).abs() > 1e-6 && *speed > 0.0 {
                    // Touching ranges at the same speed become one, so the
                    // piece stays one piece.
                    let mut range = SpeedRange {
                        media_id: media_id.clone(),
                        start,
                        end,
                        speed: *speed,
                    };
                    edit.speeds.retain(|r| {
                        let touches = r.media_id == range.media_id
                            && (r.speed - range.speed).abs() < 1e-6
                            && r.start <= range.end + SAME
                            && r.end >= range.start - SAME;
                        if touches {
                            range.start = range.start.min(r.start);
                            range.end = range.end.max(r.end);
                        }
                        !touches
                    });
                    edit.speeds.push(range);
                }
            }
        }
        Operation::SetPlaced {
            id,
            at,
            src_in,
            length,
            speed,
            gain_db,
        } => {
            if let Some(p) = edit.placed.iter_mut().find(|p| &p.id == id) {
                if let Some(a) = at {
                    p.at = a.clone();
                }
                if let Some(s) = src_in {
                    p.src_in = s.max(0.0);
                }
                if let Some(l) = length {
                    if *l > 0.0 {
                        p.length = *l;
                    }
                }
                if let Some(s) = speed {
                    if *s > 0.0 {
                        p.speed = *s;
                    }
                }
                if let Some(g) = gain_db {
                    p.gain_db = *g;
                }
            }
        }
        Operation::SetSide { side, ranges, off } => {
            if *off {
                for r in ranges.iter().filter(|r| r.end > r.start) {
                    edit.sides_off.push(SideOff {
                        side: *side,
                        media_id: r.media_id.clone(),
                        start: r.start,
                        end: r.end,
                    });
                }
            } else {
                let mut kept = Vec::new();
                for s in edit.sides_off.drain(..) {
                    let cuts: Vec<(f64, f64)> = ranges
                        .iter()
                        .filter(|r| s.side == *side && r.media_id == s.media_id)
                        .map(|r| (r.start, r.end))
                        .collect();
                    for (a, b) in subtract(&[(s.start, s.end)], &cuts) {
                        kept.push(SideOff {
                            start: a,
                            end: b,
                            ..s.clone()
                        });
                    }
                }
                edit.sides_off = kept;
            }
        }
        Operation::AddTransition { at, kind, duration } => {
            edit.transitions.retain(|t| !same_point(&t.at, at));
            edit.transitions.push(Transition {
                at: at.clone(),
                kind: kind.clone(),
                duration: *duration,
            });
        }
        Operation::RemoveTransition { at } => edit.transitions.retain(|t| !same_point(&t.at, at)),
        Operation::AddMarker { at, label } => {
            edit.markers.retain(|m| m.id != op_id);
            edit.markers.push(Marker {
                id: op_id.to_string(),
                at: at.clone(),
                label: label.clone(),
            });
        }
        Operation::RemoveMarker { id } => edit.markers.retain(|m| &m.id != id),
        Operation::SetTransform { .. }
        | Operation::SetGain { .. }
        | Operation::SetPlayback { .. }
        | Operation::InsertFreeze { .. } => crate::piece::apply(edit, op_id, op),
        Operation::SetGrade { .. } => crate::grade::apply(edit, op),
        Operation::PlaceGraphic { .. } | Operation::SetGraphicsStyle { .. } => {
            crate::graphics::apply(edit, op_id, op)
        }
        Operation::SetVoice {
            media_id,
            clean,
            strength,
            tone,
            even,
        } => {
            edit.voice.retain(|v| &v.media_id != media_id);
            if clean != "off" || tone.is_some() || even.is_some() {
                edit.voice.push(crate::model::VoiceClean {
                    media_id: media_id.clone(),
                    clean: clean.clone(),
                    strength: strength.clone(),
                    tone: tone.clone(),
                    even: even.clone(),
                });
            }
        }
        Operation::SetClipSound {
            media_id,
            level_db,
            channel,
        } => {
            edit.clip_sound.retain(|c| &c.media_id != media_id);
            if *level_db != 0.0 || channel.is_some() {
                edit.clip_sound.push(crate::model::ClipSound {
                    media_id: media_id.clone(),
                    level_db: *level_db,
                    channel: channel.clone(),
                });
            }
        }
    }
}

pub fn materialize(media: &[MediaItem], events: &[Event]) -> (Edit, Vec<ProposalView>) {
    let mut proposals: Vec<ProposalView> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    let mut applied_order: Vec<String> = Vec::new();
    // When each proposal was first applied: a change undone and applied
    // again goes back to its place, so redo restores the same edit.
    let mut first_applied: HashMap<String, usize> = HashMap::new();
    let mut names: HashMap<String, String> = media
        .iter()
        .map(|m| (m.id.clone(), crate::sync::file_name(&m.path)))
        .collect();

    for (n, ev) in events.iter().enumerate() {
        match ev {
            Event::Propose {
                id,
                time,
                author,
                reason,
                operation,
            } => {
                let (raw, seconds) = summarize(operation);
                let summary = with_names(&raw, &names);
                // Without a reason of its own, a change was given its summary.
                let reason = if *reason == raw {
                    summary.clone()
                } else {
                    reason.clone()
                };
                if let Operation::Place { media_id, .. } = &**operation {
                    if let Some(name) = names.get(media_id).cloned() {
                        names.insert(id.clone(), name);
                    }
                }
                index.insert(id.clone(), proposals.len());
                proposals.push(ProposalView {
                    id: id.clone(),
                    status: ProposalStatus::Proposed,
                    author: author.clone(),
                    reason,
                    summary,
                    seconds_removed: seconds,
                    operation: (**operation).clone(),
                    proposed_at: time.clone(),
                    decided_by: None,
                });
            }
            Event::Apply { id, author, .. } => {
                if let Some(&i) = index.get(id) {
                    if proposals[i].status != ProposalStatus::Applied {
                        proposals[i].status = ProposalStatus::Applied;
                        proposals[i].decided_by = Some(author.clone());
                        applied_order.push(id.clone());
                        first_applied.entry(id.clone()).or_insert(n);
                    }
                }
            }
            Event::Reject { id, author, .. } => {
                if let Some(&i) = index.get(id) {
                    if proposals[i].status == ProposalStatus::Proposed {
                        proposals[i].status = ProposalStatus::Rejected;
                        proposals[i].decided_by = Some(author.clone());
                    }
                }
            }
            Event::Undo { id, author, .. } => {
                if let Some(&i) = index.get(id) {
                    if proposals[i].status == ProposalStatus::Applied {
                        proposals[i].status = ProposalStatus::Undone;
                        proposals[i].decided_by = Some(author.clone());
                        applied_order.retain(|x| x != id);
                    }
                }
            }
            // Versions are resolved before replaying (versions.rs).
            Event::Fork { .. } | Event::NameVersion { .. } => {}
        }
    }

    applied_order.sort_by_key(|id| first_applied.get(id).copied().unwrap_or(usize::MAX));
    let mut edit = base_edit(media);
    for id in &applied_order {
        if let Some(&i) = index.get(id) {
            let op = proposals[i].operation.clone();
            apply_operation(&mut edit, id, &op);
        }
    }
    (edit, proposals)
}

/// What a change holds values for that were worked out from the edit when
/// it was proposed: a placed item's moment, length or split point, a clip's
/// in and out points, the order of clips ("item:p12", "clip:m2", "order").
/// Every other change points at moments of the source footage, which stay
/// put whatever else changes.
fn derived_from(op: &Operation, out: &mut Vec<String>) {
    match op {
        Operation::SetPlaced { id, .. }
        | Operation::MovePlaced { id, .. }
        | Operation::SplitPlaced { id, .. } => out.push(format!("item:{id}")),
        Operation::SetClipBounds { media_id, .. } => out.push(format!("clip:{media_id}")),
        Operation::SetClipOrder { .. } => out.push("order".into()),
        Operation::Steps { steps, .. } => steps.iter().for_each(|s| derived_from(s, out)),
        _ => {}
    }
}

fn alters(op: &Operation, out: &mut Vec<String>) {
    match op {
        Operation::Unplace { id } => out.push(format!("item:{id}")),
        Operation::PlaceInSequence { .. } => out.push("order".into()),
        Operation::Steps { steps, .. } => steps.iter().for_each(|s| alters(s, out)),
        other => derived_from(other, out),
    }
}

/// Why applying proposal `id` now would build on an edit that has moved on,
/// if it would: it holds values worked out from the edit when it was
/// proposed (its place in the history), and a change applied or undone
/// since then altered the same thing. Applying it anyway would quietly
/// undo that change.
pub fn stale_reason(events: &[Event], id: &str) -> Option<String> {
    let mut ops: HashMap<&str, &Operation> = HashMap::new();
    let mut proposed_at = None;
    for (n, e) in events.iter().enumerate() {
        if let Event::Propose {
            id: p, operation, ..
        } = e
        {
            ops.insert(p, operation);
            if p == id {
                proposed_at = Some(n);
            }
        }
    }
    let at = proposed_at?;
    let mut needed = Vec::new();
    derived_from(ops.get(id)?, &mut needed);
    if needed.is_empty() {
        return None;
    }
    for e in &events[at + 1..] {
        let other = match e {
            Event::Apply { id: o, .. } | Event::Undo { id: o, .. } if o != id => o,
            _ => continue,
        };
        let mut changed = Vec::new();
        if let Some(op) = ops.get(other.as_str()) {
            alters(op, &mut changed);
        }
        if let Some(key) = needed.iter().find(|k| changed.contains(k)) {
            let what = match key.split_once(':') {
                Some(("item", item)) => format!("placed item {item}"),
                Some(("clip", clip)) => format!("in and out points of clip {clip}"),
                _ => "order of the clips".to_string(),
            };
            return Some(format!(
                "{id} was worked out before {other} changed the {what}, so applying it would undo that change; propose it again from the edit as it is now"
            ));
        }
    }
    None
}

pub fn undo_target(events: &[Event], proposals: &[ProposalView]) -> Option<String> {
    events.iter().rev().find_map(|e| match e {
        Event::Apply { id, .. }
            if proposals
                .iter()
                .any(|x| &x.id == id && x.status == ProposalStatus::Applied) =>
        {
            Some(id.clone())
        }
        _ => None,
    })
}

/// Only while no new change has been applied since (applying a change made
/// fresh clears it). Redoing one undo leaves the earlier ones available in
/// turn.
pub fn redo_target(events: &[Event], proposals: &[ProposalView]) -> Option<String> {
    let undone_before = |id: &str, at: usize| {
        events[..at]
            .iter()
            .any(|e| matches!(e, Event::Undo { id: u, .. } if u == id))
    };
    for (i, e) in events.iter().enumerate().rev() {
        match e {
            Event::Undo { id, .. } => {
                if proposals
                    .iter()
                    .any(|x| &x.id == id && x.status == ProposalStatus::Undone)
                {
                    return Some(id.clone());
                }
            }
            // A redo (applying something undone earlier) keeps the chain going.
            Event::Apply { id, .. } if undone_before(id, i) => {}
            Event::Apply { .. } => return None,
            Event::Propose { .. }
            | Event::Reject { .. }
            | Event::Fork { .. }
            | Event::NameVersion { .. } => {}
        }
    }
    None
}

/// Summaries name things by id; people read the file each id stands for.
fn with_names(summary: &str, names: &HashMap<String, String>) -> String {
    let mut out = String::with_capacity(summary.len());
    let mut word = String::new();
    for c in summary.chars().chain(std::iter::once(' ')) {
        if c.is_ascii_alphanumeric() || c == '-' {
            word.push(c);
            continue;
        }
        out.push_str(names.get(&word).map_or(&word, |n| n));
        word.clear();
        out.push(c);
    }
    out.pop();
    out
}

/// A one-line summary and the seconds of footage an operation removes.
pub fn summarize(op: &Operation) -> (String, f64) {
    match op {
        Operation::RemoveRanges { ranges, label } => {
            let secs: f64 = ranges.iter().map(|r| (r.end - r.start).max(0.0)).sum();
            let noun = match label.as_str() {
                "pause" => "pause",
                "filler" => "filler word",
                "retake" => "repeated take",
                _ => "section",
            };
            let plural = if ranges.len() == 1 { "" } else { "s" };
            (
                format!("Remove {} {noun}{plural} ({secs:.1} s)", ranges.len()),
                round3(secs),
            )
        }
        Operation::RestoreRanges { ranges } => {
            let secs: f64 = ranges.iter().map(|r| (r.end - r.start).max(0.0)).sum();
            let plural = if ranges.len() == 1 { "" } else { "s" };
            (
                format!("Bring back {} section{plural} ({secs:.1} s)", ranges.len()),
                0.0,
            )
        }
        Operation::SetClipEnabled { media_id, enabled } => (
            if *enabled {
                format!("Include clip {media_id}")
            } else {
                format!("Leave out clip {media_id}")
            },
            0.0,
        ),
        Operation::SetClipBounds {
            media_id,
            start,
            end,
        } => (
            format!("Trim clip {media_id} to {start:.2}–{end:.2} s"),
            0.0,
        ),
        Operation::SetClipOrder { order } => (format!("Reorder clips: {}", order.join(", ")), 0.0),
        Operation::SetCaptions {
            enabled,
            style,
            max_words,
            position,
            lines,
            case,
            size,
            highlight_word,
            highlight_color,
            follow_transcript,
            horizontal,
            place_horizontal,
            place_vertical,
            box_color,
            box_text_color,
            emphasis_color,
            font,
        } => {
            let mut parts = Vec::new();
            if let Some(e) = enabled {
                parts.push(if *e {
                    "captions on".to_string()
                } else {
                    "captions off".to_string()
                });
            }
            if let Some(s) = style {
                parts.push(format!("style {s}"));
            }
            if let Some(m) = max_words {
                parts.push(format!("{m} words per caption"));
            }
            if let Some(p) = position {
                parts.push(if p == "under-face" {
                    "under the face".to_string()
                } else {
                    format!("at the {p}")
                });
            }
            match lines {
                Some(0) => parts.push("lines as they fit".to_string()),
                Some(1) => parts.push("one line".to_string()),
                Some(n) => parts.push(format!("{n} lines")),
                None => {}
            }
            if let Some(c) = case {
                parts.push(if c == "upper" {
                    "upper case".to_string()
                } else {
                    "case as spoken".to_string()
                });
            }
            if let Some(x) = size {
                parts.push(format!("size {x}%"));
            }
            if let Some(h) = highlight_word {
                parts.push(if *h {
                    "spoken word highlighted".to_string()
                } else {
                    "no word highlight".to_string()
                });
            }
            if let Some(h) = highlight_color {
                parts.push(format!("{h} highlight"));
            }
            if let Some(f) = follow_transcript {
                parts.push(if *f {
                    "follow the transcript".to_string()
                } else {
                    "keep written text".to_string()
                });
            }
            if let Some(h) = horizontal {
                parts.push(if *h {
                    "on 16:9 video too".to_string()
                } else {
                    "off on 16:9 video".to_string()
                });
            }
            for (y, shape) in [(place_horizontal, "16:9"), (place_vertical, "vertical")] {
                match y {
                    // With a position, "at the bottom" already says where.
                    Some(y) if *y == 0.0 && position.is_none() => {
                        parts.push(format!("back to the set position on {shape} video"))
                    }
                    Some(y) if *y != 0.0 => {
                        parts.push(format!("{}% down on {shape} video", place(*y)))
                    }
                    _ => {}
                }
            }
            if let Some(x) = box_color {
                parts.push(format!("box {x}"));
            }
            if let Some(x) = box_text_color {
                parts.push(format!("text {x}"));
            }
            if let Some(x) = emphasis_color {
                parts.push(if x.is_empty() {
                    "emphasis in the brand colour".to_string()
                } else {
                    format!("emphasis {x}")
                });
            }
            if let Some(x) = font {
                parts.push(format!("{x} font"));
            }
            (format!("Captions: {}", parts.join(", ")), 0.0)
        }
        Operation::SetCaptionText { text, .. } => match text {
            Some(t) => (format!("Caption text: \"{t}\""), 0.0),
            None => ("Caption back to the transcript's words".to_string(), 0.0),
        },
        Operation::SetEmphasis { words, on } => {
            let n = words.len();
            let what = if n == 1 {
                "1 word".to_string()
            } else {
                format!("{n} words")
            };
            if *on {
                (format!("Emphasize {what} in captions"), 0.0)
            } else {
                (format!("Stop emphasizing {what}"), 0.0)
            }
        }
        Operation::SetCaptionBreak { word, kind } => match kind.as_deref() {
            Some("join") => (
                format!("Keep the captions either side of {word} together"),
                0.0,
            ),
            Some(_) => (format!("End a caption after {word}"), 0.0),
            None => (format!("Captions fall as they would after {word}"), 0.0),
        },
        Operation::SetWordText { was, text, .. } => match text {
            Some(t) => (format!("Spell \"{was}\" as \"{t}\""), 0.0),
            None => (format!("\"{was}\" back to what was heard"), 0.0),
        },
        Operation::Place {
            track, media_id, ..
        } => (format!("Place {media_id} on {}", track.to_uppercase()), 0.0),
        Operation::MovePlaced { id, track, .. } => {
            (format!("Move {id} on {}", track.to_uppercase()), 0.0)
        }
        Operation::Unplace { id } => (format!("Take {id} off its track"), 0.0),
        Operation::PlaceInSequence { media_id, .. } => {
            (format!("Put {media_id} in the main video"), 0.0)
        }
        Operation::AddTrack { id } => (format!("Add track {}", id.to_uppercase()), 0.0),
        Operation::RemoveTrack { id } => (format!("Remove track {}", id.to_uppercase()), 0.0),
        Operation::SetTrack {
            id,
            hidden,
            muted,
            locked,
        } => {
            let mut parts = Vec::new();
            if let Some(h) = hidden {
                parts.push(if *h { "hide" } else { "show" });
            }
            if let Some(m) = muted {
                parts.push(if *m { "mute" } else { "unmute" });
            }
            if let Some(l) = locked {
                parts.push(if *l { "lock" } else { "unlock" });
            }
            let verb = parts.join(" and ");
            let mut text = format!("{verb} track {}", id.to_uppercase());
            if let Some(first) = text.get_mut(0..1) {
                first.make_ascii_uppercase();
            }
            (text, 0.0)
        }
        Operation::Steps { label, steps } => {
            let removed: f64 = steps.iter().map(|s| summarize(s).1).sum();
            (label.clone(), round3(removed))
        }
        Operation::Split { at } => (format!("Split {} at {:.2} s", at.media_id, at.time), 0.0),
        Operation::Join { at } => (format!("Join {} at {:.2} s", at.media_id, at.time), 0.0),
        Operation::SplitPlaced { id, offset, .. } => (format!("Split {id} {offset:.2} s in"), 0.0),
        Operation::SetSpeed {
            media_id,
            start,
            end,
            speed,
        } => (
            format!(
                "Play {media_id} {start:.2}–{end:.2} s at {:.0}%",
                speed * 100.0
            ),
            0.0,
        ),
        Operation::SetPlaced { id, .. } => (format!("Change {id}"), 0.0),
        Operation::SetSide { side, ranges, off } => {
            let what = match (side, off) {
                (Side::Sound, true) => "Silence",
                (Side::Sound, false) => "Bring back the sound of",
                (Side::Picture, true) => "Blank the picture of",
                (Side::Picture, false) => "Bring back the picture of",
            };
            let plural = if ranges.len() == 1 { "" } else { "s" };
            (format!("{what} {} section{plural}", ranges.len()), 0.0)
        }
        Operation::AddTransition { kind, duration, .. } => (
            format!("Add a {} s {}", round3(*duration), transition_name(kind)),
            0.0,
        ),
        Operation::RemoveWithGap { ranges } => {
            let secs: f64 = ranges.iter().map(|r| (r.end - r.start).max(0.0)).sum();
            (format!("Delete {secs:.1} s and leave a gap"), round3(secs))
        }
        Operation::CloseGap { ranges } => {
            let plural = if ranges.len() == 1 { "" } else { "s" };
            (format!("Close {} gap{plural}", ranges.len()), 0.0)
        }
        Operation::Insert { insert } => (
            format!(
                "Insert {} {:.2}–{:.2} s",
                insert.media_id, insert.start, insert.end
            ),
            0.0,
        ),
        Operation::ReplaceRange { remove, insert, .. } => {
            let secs: f64 = remove.iter().map(|r| (r.end - r.start).max(0.0)).sum();
            (
                format!(
                    "Replace {secs:.1} s with {} {:.2}–{:.2} s",
                    insert.media_id, insert.start, insert.end
                ),
                round3(secs),
            )
        }
        Operation::RemoveInsert { id } => (format!("Take out the footage {id} put in"), 0.0),
        Operation::SetAudioJoin { kind, seconds, .. } => (
            match kind.as_str() {
                "j" => format!("J cut: the next sound starts {seconds:.2} s early"),
                "l" => format!("L cut: the sound carries on {seconds:.2} s"),
                _ => "Straight cut for the sound".to_string(),
            },
            0.0,
        ),
        Operation::SetAudio { crossfade_frames } => (
            match crossfade_frames {
                0 => "No sound crossfade at the cuts".to_string(),
                1 => "Crossfade the sound 1 frame at every cut".to_string(),
                n => format!("Crossfade the sound {n} frames at every cut"),
            },
            0.0,
        ),
        Operation::SetRoomTone { on } => (
            if *on {
                "Fill gaps in the room with its room tone".to_string()
            } else {
                "Leave gaps in the room silent".to_string()
            },
            0.0,
        ),
        Operation::RemoveTransition { .. } => ("Remove a transition".to_string(), 0.0),
        Operation::AddMarker { label, .. } => (format!("Add marker \"{label}\""), 0.0),
        Operation::RemoveMarker { id } => (format!("Remove marker {id}"), 0.0),
        Operation::SetTransform { .. }
        | Operation::SetGain { .. }
        | Operation::SetPlayback { .. }
        | Operation::InsertFreeze { .. } => (crate::piece::summarize(op).unwrap_or_default(), 0.0),
        Operation::SetGrade { .. } => (crate::grade::summarize(op), 0.0),
        Operation::PlaceGraphic { .. } | Operation::SetGraphicsStyle { .. } => {
            (crate::graphics::summarize(op), 0.0)
        }
        Operation::SetVoice {
            media_id,
            clean,
            strength,
            tone,
            even,
        } => {
            let shape: Vec<String> = tone
                .iter()
                .map(|_| "tone".to_string())
                .chain(even.iter().map(|e| format!("even out ({e})")))
                .collect();
            let what = match (clean.as_str(), strength.as_deref() == Some("light")) {
                ("noise", true) => format!("Take some of the noise out of {media_id}'s sound"),
                ("noise", false) => format!("Remove the noise from {media_id}'s sound"),
                ("voice", true) => format!("Lift the voice in {media_id}, keeping the room"),
                ("voice", false) => format!("Isolate the voice in {media_id}"),
                _ if !shape.is_empty() => {
                    format!("Set the voice in {media_id}: {}", shape.join(" and "))
                }
                _ => format!("{media_id}'s sound back to as recorded"),
            };
            match (clean.as_str(), shape.is_empty()) {
                ("off", _) | (_, true) => (what, 0.0),
                _ => (format!("{what}, with {}", shape.join(" and ")), 0.0),
            }
        }
        Operation::SetClipSound {
            media_id,
            level_db,
            channel,
        } => (
            match (channel.as_deref(), *level_db == 0.0) {
                (Some(c), true) => format!("Play only the {c} channel of {media_id}"),
                (Some(c), false) => format!(
                    "Set {media_id}'s level to {level_db:+.1} dB, playing only its {c} channel"
                ),
                (None, false) => format!("Set {media_id}'s level to {level_db:+.1} dB"),
                (None, true) => format!("{media_id}'s level and channels back to as recorded"),
            },
            0.0,
        ),
    }
}

fn removals_for(edit: &Edit, media_id: &str) -> Vec<(f64, f64)> {
    merge(
        edit.removed
            .iter()
            .filter(|r| r.media_id == media_id)
            .map(|r| (r.start, r.end))
            .collect(),
    )
}

/// Stretches of a clip that were removed leaving a gap (and not also
/// removed closing it), within its bounds, merged.
pub fn gaps_for(edit: &Edit, clip: &ClipUse) -> Vec<(f64, f64)> {
    let of = |gap: bool| -> Vec<(f64, f64)> {
        edit.removed
            .iter()
            .filter(|r| r.media_id == clip.media_id && r.gap == gap)
            .map(|r| (r.start.max(clip.start), r.end.min(clip.end)))
            .collect()
    };
    subtract(&merge(of(true)), &of(false))
        .into_iter()
        .filter(|(a, b)| b - a >= MIN_SEGMENT)
        .collect()
}

pub fn has_main_gaps(edit: &Edit) -> bool {
    edit.clips
        .iter()
        .filter(|c| c.enabled)
        .any(|c| !gaps_for(edit, c).is_empty())
}

enum Part<'a> {
    Kept(f64, f64),
    Gap(f64, f64),
    Spliced(&'a Insert),
}

/// Kept stretches are split into pieces at split points and where the speed
/// changes; a split that would leave a piece shorter than MIN_SEGMENT is
/// skipped, so no footage is lost to it. A gap moves what follows it later;
/// footage spliced in at a moment plays there.
pub fn timeline(edit: &Edit) -> Vec<TimelineSegment> {
    lay_out(edit).0
}

/// The footage removed to leave each gap of the main video, gap by gap in
/// the order they play (a gap can span the end of one clip and the start
/// of the next).
pub fn gap_footage(edit: &Edit) -> Vec<Vec<TimeRange>> {
    let mut groups: Vec<(usize, Vec<TimeRange>)> = Vec::new();
    for (before, range) in lay_out(edit).1 {
        match groups.last_mut() {
            Some((b, g)) if *b == before => g.push(range),
            _ => groups.push((before, vec![range])),
        }
    }
    groups.into_iter().map(|(_, g)| g).collect()
}

/// The timeline, and each gap's footage with the index of the piece it
/// plays before.
fn lay_out(edit: &Edit) -> (Vec<TimelineSegment>, Vec<(usize, TimeRange)>) {
    let mut out = Vec::new();
    let mut gaps = Vec::new();
    let mut t = 0.0;
    for clip in edit.clips.iter().filter(|c| c.enabled) {
        let removed = removals_for(edit, &clip.media_id);
        let mut parts: Vec<(f64, u8, Part)> = Vec::new();
        let mut kept = subtract(&[(clip.start, clip.end)], &removed);
        let inserts: Vec<&Insert> = edit
            .inserts
            .iter()
            .filter(|i| {
                i.at.media_id == clip.media_id
                    && i.at.time >= clip.start - SAME
                    && i.at.time <= clip.end + SAME
            })
            .collect();
        for i in &inserts {
            // A moment inside kept footage splits it, unless that would
            // leave a sliver: then it goes to the nearer end. (A cut's
            // moment on the frame grid can sit a little inside the kept
            // footage after it, which starts off the grid.)
            let mut x = i.at.time;
            if let Some(k) = kept.iter().position(|&(a, b)| x > a && x < b) {
                let (a, b) = kept[k];
                if x - a >= MIN_SEGMENT && b - x >= MIN_SEGMENT {
                    kept.splice(k..=k, [(a, x), (x, b)]);
                } else if x - a < b - x {
                    x = a;
                } else {
                    x = b;
                }
            }
            parts.push((x, 0, Part::Spliced(i)));
        }
        parts.extend(kept.into_iter().map(|(a, b)| (a, 1, Part::Kept(a, b))));
        parts.extend(
            gaps_for(edit, clip)
                .into_iter()
                .map(|(a, b)| (a, 1, Part::Gap(a, b))),
        );
        // Stable: inserts at one moment keep the order they were made in.
        parts.sort_by(|x, y| x.0.total_cmp(&y.0).then(x.1.cmp(&y.1)));
        for (_, _, part) in parts {
            match part {
                Part::Kept(a, b) => pieces(edit, &clip.media_id, a, b, &mut t, &mut out),
                Part::Spliced(i) => spliced_pieces(edit, i, &mut t, &mut out, &mut gaps),
                Part::Gap(a, b) => {
                    t += (b - a) / speed_at(edit, &clip.media_id, (a + b) / 2.0);
                    let range = TimeRange {
                        media_id: clip.media_id.clone(),
                        start: a,
                        end: b,
                    };
                    gaps.push((out.len(), range));
                }
            }
        }
    }
    (out, gaps)
}

/// Spliced-in footage as pieces at `t`, without what was cut from it since,
/// and with black where a cut left a gap.
fn spliced_pieces(
    edit: &Edit,
    i: &Insert,
    t: &mut f64,
    out: &mut Vec<TimelineSegment>,
    gaps: &mut Vec<(usize, TimeRange)>,
) {
    let of = |gap: bool| -> Vec<(f64, f64)> {
        i.cut
            .iter()
            .filter(|c| c.gap == gap)
            .map(|c| (c.start, c.end))
            .collect()
    };
    let all: Vec<(f64, f64)> = i.cut.iter().map(|c| (c.start, c.end)).collect();
    let mut parts: Vec<(f64, f64, bool)> = subtract(&[(i.start, i.end)], &all)
        .into_iter()
        .map(|(a, b)| (a, b, false))
        .collect();
    parts.extend(
        subtract(&merge(of(true)), &of(false))
            .into_iter()
            .filter(|(a, b)| b - a >= MIN_SEGMENT)
            .map(|(a, b)| (a, b, true)),
    );
    parts.sort_by(|x, y| x.0.total_cmp(&y.0));
    for (a, b, gap) in parts {
        if gap {
            *t += (b - a) / speed_at(edit, &i.media_id, (a + b) / 2.0);
            let range = TimeRange {
                media_id: i.media_id.clone(),
                start: a,
                end: b,
            };
            gaps.push((out.len(), range));
        } else {
            pieces(edit, &i.media_id, a, b, t, out);
        }
    }
}

fn pieces(
    edit: &Edit,
    media_id: &str,
    a: f64,
    b: f64,
    t: &mut f64,
    out: &mut Vec<TimelineSegment>,
) {
    if b - a < MIN_SEGMENT {
        return;
    }
    let mut points: Vec<f64> = edit
        .splits
        .iter()
        .filter(|s| s.media_id == media_id)
        .map(|s| s.time)
        .collect();
    for r in edit.speeds.iter().filter(|r| r.media_id == media_id) {
        points.push(r.start);
        points.push(r.end);
    }
    points.extend(crate::piece::split_points(edit, media_id));
    points.sort_by(f64::total_cmp);
    let mut bounds = vec![a];
    for &x in &points {
        let last = bounds.last().copied().unwrap_or(a);
        if x - last >= MIN_SEGMENT && b - x >= MIN_SEGMENT {
            bounds.push(x);
        }
    }
    bounds.push(b);
    // Freeze frames go on the piece boundary nearest their moment.
    let freezes = crate::piece::freezes_at(edit, media_id, &bounds);
    for (k, w) in bounds.windows(2).enumerate() {
        let (x, y) = (w[0], w[1]);
        crate::piece::push_freezes(&freezes, k, media_id, t, out);
        let speed = speed_at(edit, media_id, (x + y) / 2.0);
        let speed = crate::piece::piece_speed(edit, media_id, x, y, speed);
        let len = (y - x) / speed;
        out.push(TimelineSegment {
            media_id: media_id.to_string(),
            src_start: round3(x),
            src_end: round3(y),
            out_start: round3(*t),
            out_end: round3(*t + len),
            speed,
            freeze: false,
        });
        *t += len;
    }
    crate::piece::push_freezes(&freezes, bounds.len() - 1, media_id, t, out);
}

/// The gap before piece `i`: how far it starts after the piece before it
/// ends (or after the start, for the first). 0 where they touch.
pub fn gap_before(segs: &[TimelineSegment], i: usize) -> f64 {
    let end = if i == 0 { 0.0 } else { segs[i - 1].out_end };
    (segs[i].out_start - end).max(0.0)
}

pub fn output_length(segs: &[TimelineSegment]) -> f64 {
    (0..segs.len())
        .map(|i| segs[i].out_len() + gap_before(segs, i))
        .sum()
}

pub fn planned_duration(edit: &Edit) -> f64 {
    round3(output_length(&timeline(edit)))
}

/// "dip" is what older histories call a dip to black.
pub fn transition_name(kind: &str) -> &'static str {
    match kind {
        "dissolve" => "dissolve",
        "black" | "dip" => "dip to black",
        "white" => "dip to white",
        "wipe" => "wipe",
        "push" => "push",
        _ => "transition",
    }
}

/// Whether the moment `[start, end]` of a media file is cut from the edit
/// (removed, outside the clip's bounds, or in a clip that's left out).
pub fn is_removed(edit: &Edit, media_id: &str, start: f64, end: f64) -> bool {
    let mid = (start + end) / 2.0;
    match edit.clips.iter().find(|c| c.media_id == media_id) {
        None => true,
        Some(c) if !c.enabled || mid < c.start || mid > c.end => true,
        Some(_) => edit
            .removed
            .iter()
            .any(|r| r.media_id == media_id && mid >= r.start && mid <= r.end),
    }
}

/// How near a word's start a spelling sits to belong to it (seconds).
const WORD_SAME: f64 = 0.05;

/// The edit's spellings of a transcript's words, written over them: each
/// goes to the word starting nearest its time, within 50 ms.
pub fn spell_words(edit: &Edit, media_id: &str, words: &mut [Word]) {
    for t in edit.word_texts.iter().filter(|t| t.media_id == media_id) {
        let nearest = words
            .iter_mut()
            .filter(|w| (w.start - t.start).abs() < WORD_SAME)
            .min_by(|a, b| {
                (a.start - t.start)
                    .abs()
                    .total_cmp(&(b.start - t.start).abs())
            });
        if let Some(w) = nearest {
            w.text = t.text.clone();
        }
    }
}

/// Footage spliced into the main video that plays: its moment is inside a
/// clip that's in the edit (as `lay_out` places it).
fn playing_inserts<'a>(edit: &'a Edit, media_id: &'a str) -> impl Iterator<Item = &'a Insert> {
    edit.inserts.iter().filter(move |i| {
        i.media_id == media_id
            && edit.clips.iter().any(|c| {
                c.enabled
                    && c.media_id == i.at.media_id
                    && i.at.time >= c.start - SAME
                    && i.at.time <= c.end + SAME
            })
    })
}

/// Whether a stretch of a file plays in the main video: kept in its own
/// clip, or in footage spliced in from it and not cut since.
pub fn plays(edit: &Edit, media_id: &str, start: f64, end: f64) -> bool {
    if !is_removed(edit, media_id, start, end) {
        return true;
    }
    let mid = (start + end) / 2.0;
    playing_inserts(edit, media_id).any(|i| {
        mid >= i.start && mid <= i.end && !i.cut.iter().any(|c| mid >= c.start && mid <= c.end)
    })
}

/// Whether any of a file is in the main video: its own clip, or footage
/// spliced in from it.
pub fn in_main_video(edit: &Edit, media_id: &str) -> bool {
    edit.clips
        .iter()
        .any(|c| c.enabled && c.media_id == media_id)
        || playing_inserts(edit, media_id).next().is_some()
}

/// A caption place as kept: 0 (follow the position), or 5 to 95 percent to
/// a tenth.
fn place(y: f64) -> f64 {
    if y == 0.0 || !y.is_finite() {
        return 0.0;
    }
    (y.clamp(5.0, 95.0) * 10.0).round() / 10.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Author, TimeRange};
    use crate::probe::MediaInfo;

    fn media(id: &str, duration: f64) -> MediaItem {
        MediaItem {
            id: id.into(),
            path: format!("{id}.mp4"),
            fingerprint: String::new(),
            kind: MediaKind::Video,
            starts_left_out: false,
            info: MediaInfo {
                duration,
                has_video: true,
                has_audio: true,
                width: Some(1920),
                height: Some(1080),
                fps: Some(30.0),
                variable_frame_rate: false,
                rotation: 0,
                video_codec: None,
                audio_codec: None,
                sample_rate: None,
                channels: None,
                is_still_image: false,
                warnings: vec![],
                ..MediaInfo::default()
            },
        }
    }

    fn propose(id: &str, op: Operation) -> Event {
        Event::Propose {
            id: id.into(),
            time: String::new(),
            author: Author::human(),
            reason: String::new(),
            operation: Box::new(op),
        }
    }
    fn apply(id: &str) -> Event {
        Event::Apply {
            id: id.into(),
            time: String::new(),
            author: Author::human(),
        }
    }
    fn undo(id: &str) -> Event {
        Event::Undo {
            id: id.into(),
            time: String::new(),
            author: Author::human(),
        }
    }
    fn cut(media_id: &str, start: f64, end: f64) -> Operation {
        Operation::RemoveRanges {
            ranges: vec![TimeRange {
                media_id: media_id.into(),
                start,
                end,
            }],
            label: "manual".into(),
        }
    }

    fn ev(kind: &str, id: &str) -> Event {
        let (id, time, author) = (id.to_string(), String::new(), Author::human());
        match kind {
            "apply" => Event::Apply { id, time, author },
            _ => Event::Undo { id, time, author },
        }
    }

    fn view(id: &str, status: ProposalStatus) -> ProposalView {
        ProposalView {
            id: id.into(),
            status,
            author: Author::human(),
            reason: String::new(),
            summary: String::new(),
            seconds_removed: 0.0,
            operation: Operation::SetClipOrder { order: vec![] },
            proposed_at: String::new(),
            decided_by: None,
        }
    }

    #[test]
    fn redo_walks_back_through_undos_and_a_new_change_clears_it() {
        use ProposalStatus::{Applied, Undone};
        let events = vec![
            ev("apply", "p1"),
            ev("apply", "p2"),
            ev("undo", "p2"),
            ev("undo", "p1"),
        ];
        let views = vec![view("p1", Undone), view("p2", Undone)];
        assert_eq!(redo_target(&events, &views).as_deref(), Some("p1"));
        let mut after = events.clone();
        after.push(ev("apply", "p1"));
        let views = vec![view("p1", Applied), view("p2", Undone)];
        assert_eq!(redo_target(&after, &views).as_deref(), Some("p2"));
        after.push(ev("apply", "p3"));
        let mut views = views;
        views.push(view("p3", Applied));
        assert_eq!(redo_target(&after, &views), None);
        // Undo takes back the most recent application: the redo of p1 here,
        // then p3 once it's applied.
        let (redone, views) = (
            [events.clone(), vec![ev("apply", "p1")]].concat(),
            vec![view("p1", Applied), view("p2", Undone)],
        );
        assert_eq!(undo_target(&redone, &views).as_deref(), Some("p1"));
        assert_eq!(
            undo_target(&events, &[view("p1", Undone), view("p2", Undone)]),
            None
        );
    }

    #[test]
    fn merge_and_subtract() {
        assert_eq!(
            merge(vec![(3.0, 4.0), (1.0, 2.0), (1.5, 3.2)]),
            vec![(1.0, 4.0)]
        );
        assert_eq!(
            subtract(&[(0.0, 10.0)], &[(2.0, 3.0), (5.0, 6.0)]),
            vec![(0.0, 2.0), (3.0, 5.0), (6.0, 10.0)]
        );
        assert_eq!(subtract(&[(0.0, 10.0)], &[(-1.0, 11.0)]), vec![]);
    }

    #[test]
    fn summaries_name_files_and_placed_clips_not_ids() {
        let mut talk = media("m1", 10.0);
        talk.path = "D:/clips/talking.mp4".into();
        let mut city = media("m2", 5.0);
        city.path = "D:/clips/city.mp4".into();
        let place = Operation::Place {
            track: "v2".into(),
            new_track: false,
            media_id: "m2".into(),
            at: SourcePoint {
                media_id: "m1".into(),
                time: 1.0,
            },
            src_in: 0.0,
            length: 2.0,
            gain_db: 0.0,
            leave_out_of_main: false,
            reanchor: vec![],
        };
        let (_, props) = materialize(
            &[talk, city],
            &[
                propose(
                    "p1",
                    Operation::SetClipEnabled {
                        media_id: "m1".into(),
                        enabled: false,
                    },
                ),
                propose("p2", place),
                propose("p3", Operation::Unplace { id: "p2".into() }),
            ],
        );
        let summaries: Vec<&str> = props.iter().map(|p| p.summary.as_str()).collect();
        assert_eq!(
            summaries,
            [
                "Leave out clip talking.mp4",
                "Place city.mp4 on V2",
                "Take city.mp4 off its track"
            ]
        );
        let mut talk = media("m1", 10.0);
        talk.path = "talking.mp4".into();
        let op = Operation::SetClipEnabled {
            media_id: "m1".into(),
            enabled: true,
        };
        let unexplained = Event::Propose {
            id: "p1".into(),
            time: String::new(),
            author: Author::human(),
            reason: summarize(&op).0,
            operation: Box::new(op),
        };
        let (_, props) = materialize(&[talk], &[unexplained]);
        assert_eq!(props[0].reason, "Include clip talking.mp4");
    }

    #[test]
    fn proposals_only_change_the_edit_once_applied() {
        let m = vec![media("m1", 10.0)];
        let (edit, props) = materialize(&m, &[propose("p1", cut("m1", 2.0, 4.0))]);
        assert_eq!(planned_duration(&edit), 10.0);
        assert_eq!(props[0].status, ProposalStatus::Proposed);

        let (edit, _) = materialize(&m, &[propose("p1", cut("m1", 2.0, 4.0)), apply("p1")]);
        assert_eq!(planned_duration(&edit), 8.0);
        let tl = timeline(&edit);
        assert_eq!(tl.len(), 2);
        assert_eq!(tl[1].out_start, 2.0);
    }

    #[test]
    fn undo_and_reapply_are_append_only() {
        let m = vec![media("m1", 10.0)];
        let events = vec![propose("p1", cut("m1", 2.0, 4.0)), apply("p1"), undo("p1")];
        let (edit, props) = materialize(&m, &events);
        assert_eq!(planned_duration(&edit), 10.0);
        assert_eq!(props[0].status, ProposalStatus::Undone);

        let mut again = events.clone();
        again.push(apply("p1"));
        let (edit, _) = materialize(&m, &again);
        assert_eq!(planned_duration(&edit), 8.0);
    }

    #[test]
    fn redoing_an_undone_change_restores_the_same_edit() {
        let m = vec![media("m1", 30.0)];
        let restore = Operation::RestoreRanges {
            ranges: vec![TimeRange {
                media_id: "m1".into(),
                start: 3.0,
                end: 4.0,
            }],
        };
        let mut events = vec![
            propose("p1", cut("m1", 2.0, 6.0)),
            apply("p1"),
            propose("p2", restore),
            apply("p2"),
        ];
        let (before, _) = materialize(&m, &events);
        assert_eq!(planned_duration(&before), 27.0);
        events.push(undo("p1"));
        events.push(apply("p1"));
        let (after, _) = materialize(&m, &events);
        assert_eq!(planned_duration(&after), 27.0);
        assert_eq!(after.applied, vec!["p1", "p2"]);
    }

    #[test]
    fn restore_splits_an_existing_removal() {
        let m = vec![media("m1", 10.0)];
        let restore = Operation::RestoreRanges {
            ranges: vec![TimeRange {
                media_id: "m1".into(),
                start: 3.0,
                end: 4.0,
            }],
        };
        let events = vec![
            propose("p1", cut("m1", 2.0, 6.0)),
            apply("p1"),
            propose("p2", restore),
            apply("p2"),
        ];
        let (edit, _) = materialize(&m, &events);
        assert_eq!(planned_duration(&edit), 7.0);
        assert!(is_removed(&edit, "m1", 2.2, 2.4));
        assert!(!is_removed(&edit, "m1", 3.2, 3.4));
    }

    #[test]
    fn disabled_clips_and_order() {
        let m = vec![media("m1", 5.0), media("m2", 3.0)];
        let events = vec![
            propose(
                "p1",
                Operation::SetClipOrder {
                    order: vec!["m2".into()],
                },
            ),
            apply("p1"),
            propose(
                "p2",
                Operation::SetClipEnabled {
                    media_id: "m1".into(),
                    enabled: false,
                },
            ),
            apply("p2"),
        ];
        let (edit, _) = materialize(&m, &events);
        assert_eq!(edit.clips[0].media_id, "m2");
        assert_eq!(planned_duration(&edit), 3.0);
        assert!(is_removed(&edit, "m1", 1.0, 1.2));
    }

    fn place(track: &str, media: &str, at: f64, length: f64) -> Operation {
        Operation::Place {
            track: track.into(),
            new_track: false,
            media_id: media.into(),
            at: crate::model::SourcePoint {
                media_id: "m1".into(),
                time: at,
            },
            src_in: 0.0,
            length,
            gain_db: 0.0,
            leave_out_of_main: false,
            reanchor: vec![],
        }
    }

    fn point(m: &str, t: f64) -> SourcePoint {
        SourcePoint {
            media_id: m.into(),
            time: t,
        }
    }

    #[test]
    fn splits_make_pieces_without_losing_footage() {
        let m = vec![media("m1", 10.0)];
        let events = vec![
            propose(
                "p1",
                Operation::Split {
                    at: point("m1", 4.0),
                },
            ),
            apply("p1"),
            // Too close to the start to make a piece: skipped, nothing dropped.
            propose(
                "p2",
                Operation::Split {
                    at: point("m1", 0.05),
                },
            ),
            apply("p2"),
        ];
        let (edit, _) = materialize(&m, &events);
        let segs = timeline(&edit);
        assert_eq!(segs.len(), 2);
        assert_eq!((segs[0].src_end, segs[1].src_start), (4.0, 4.0));
        assert_eq!(planned_duration(&edit), 10.0);
    }

    #[test]
    fn speed_changes_how_long_a_stretch_takes() {
        let m = vec![media("m1", 10.0)];
        let events = vec![
            propose(
                "p1",
                Operation::SetSpeed {
                    media_id: "m1".into(),
                    start: 2.0,
                    end: 6.0,
                    speed: 0.5,
                },
            ),
            apply("p1"),
        ];
        let (edit, _) = materialize(&m, &events);
        let segs = timeline(&edit);
        assert_eq!(segs.len(), 3);
        assert_eq!(segs[1].speed, 0.5);
        assert_eq!((segs[1].out_start, segs[1].out_end), (2.0, 10.0));
        assert_eq!(planned_duration(&edit), 14.0);
        assert_eq!(segs[1].out_at(4.0), 6.0);
        assert_eq!(segs[1].src_at(6.0), 4.0);
        // 100% takes the range back out.
        let mut events = events;
        events.push(propose(
            "p2",
            Operation::SetSpeed {
                media_id: "m1".into(),
                start: 2.0,
                end: 6.0,
                speed: 1.0,
            },
        ));
        events.push(apply("p2"));
        let (edit, _) = materialize(&m, &events);
        assert!(edit.speeds.is_empty());
        assert_eq!(planned_duration(&edit), 10.0);
    }

    #[test]
    fn a_new_speed_on_snapped_bounds_leaves_no_slivers_of_the_old_one() {
        let m = vec![media("m1", 10.0)];
        let speed = |id: &str, start: f64, end: f64, speed: f64| {
            propose(
                id,
                Operation::SetSpeed {
                    media_id: "m1".into(),
                    start,
                    end,
                    speed,
                },
            )
        };
        // The piece's snapped bounds sit a few milliseconds inside the
        // range the first speed change made.
        let mut events = vec![speed("p1", 2.0, 6.0, 0.5), apply("p1")];
        events.extend([speed("p2", 2.004, 5.996, 2.0), apply("p2")]);
        let (edit, _) = materialize(&m, &events);
        assert_eq!(edit.speeds.len(), 1, "{:?}", edit.speeds);
        assert_eq!((edit.speeds[0].start, edit.speeds[0].end), (2.0, 6.0));
        assert_eq!(edit.speeds[0].speed, 2.0);
        // Back to 100% on the same snapped bounds: nothing is left over.
        events.extend([speed("p3", 2.004, 5.996, 1.0), apply("p3")]);
        let (edit, _) = materialize(&m, &events);
        assert!(edit.speeds.is_empty(), "{:?}", edit.speeds);
        assert_eq!(planned_duration(&edit), 10.0);
    }

    #[test]
    fn steps_apply_and_undo_together() {
        let m = vec![media("m1", 10.0)];
        let trim = Operation::Steps {
            label: "Slip".into(),
            steps: vec![
                Operation::RestoreRanges {
                    ranges: vec![TimeRange {
                        media_id: "m1".into(),
                        start: 6.0,
                        end: 7.0,
                    }],
                },
                Operation::RemoveRanges {
                    ranges: vec![TimeRange {
                        media_id: "m1".into(),
                        start: 2.0,
                        end: 3.0,
                    }],
                    label: "slip".into(),
                },
            ],
        };
        let mut events = vec![
            propose(
                "p1",
                Operation::RemoveRanges {
                    ranges: vec![TimeRange {
                        media_id: "m1".into(),
                        start: 6.0,
                        end: 10.0,
                    }],
                    label: "manual".into(),
                },
            ),
            apply("p1"),
            propose("p2", trim),
            apply("p2"),
        ];
        let (edit, _) = materialize(&m, &events);
        let segs = timeline(&edit);
        assert_eq!(
            segs.iter()
                .map(|s| (s.src_start, s.src_end))
                .collect::<Vec<_>>(),
            vec![(0.0, 2.0), (3.0, 7.0)]
        );
        events.push(undo("p2"));
        let (edit, _) = materialize(&m, &events);
        assert_eq!(planned_duration(&edit), 6.0);
        assert!(!is_removed(&edit, "m1", 2.0, 3.0));
    }

    #[test]
    fn a_silenced_stretch_can_be_brought_back() {
        let m = vec![media("m1", 10.0)];
        let range = |a: f64, b: f64| TimeRange {
            media_id: "m1".into(),
            start: a,
            end: b,
        };
        let events = vec![
            propose(
                "p1",
                Operation::SetSide {
                    side: Side::Sound,
                    ranges: vec![range(2.0, 5.0)],
                    off: true,
                },
            ),
            apply("p1"),
            propose(
                "p2",
                Operation::SetSide {
                    side: Side::Sound,
                    ranges: vec![range(3.0, 4.0)],
                    off: false,
                },
            ),
            apply("p2"),
        ];
        let (edit, _) = materialize(&m, &events);
        assert_eq!(
            sides_off(&edit, Side::Sound, "m1"),
            vec![(2.0, 3.0), (4.0, 5.0)]
        );
        assert!(sides_off(&edit, Side::Picture, "m1").is_empty());
        assert_eq!(planned_duration(&edit), 10.0);
    }

    #[test]
    fn a_clip_leaving_the_main_video_takes_its_anchored_items_along() {
        let m = vec![media("m1", 10.0), media("m2", 4.0), media("m3", 6.0)];
        let mut music = place("a2", "m3", 0.0, 6.0);
        if let Operation::Place { at, .. } = &mut music {
            at.media_id = "m2".into();
            at.time = 1.0;
        }
        let mut broll = place("v2", "m2", 2.0, 4.0);
        if let Operation::Place {
            leave_out_of_main,
            reanchor,
            ..
        } = &mut broll
        {
            *leave_out_of_main = true;
            reanchor.push(crate::model::Reanchor {
                id: "p1".into(),
                at: crate::model::SourcePoint {
                    media_id: "m1".into(),
                    time: 0.0,
                },
            });
        }
        let mut events = vec![
            propose("p1", music),
            apply("p1"),
            propose("p2", broll),
            apply("p2"),
        ];
        let (edit, _) = materialize(&m, &events);
        assert_eq!(edit.placed[0].at.media_id, "m1");
        assert!(
            !edit
                .clips
                .iter()
                .find(|c| c.media_id == "m2")
                .unwrap()
                .enabled
        );
        events.push(undo("p2"));
        let (edit, _) = materialize(&m, &events);
        assert_eq!(edit.placed[0].at.media_id, "m2");
    }

    #[test]
    fn placing_moving_and_unplacing_are_undoable() {
        let m = vec![media("m1", 10.0), media("m2", 4.0)];
        let mut events = vec![propose("p1", place("v2", "m2", 2.0, 3.0)), apply("p1")];
        let (edit, _) = materialize(&m, &events);
        assert_eq!(edit.placed.len(), 1);
        assert_eq!(edit.placed[0].id, "p1");

        events.push(propose(
            "p2",
            Operation::MovePlaced {
                id: "p1".into(),
                track: "v3".into(),
                new_track: true,
                at: crate::model::SourcePoint {
                    media_id: "m1".into(),
                    time: 5.0,
                },
            },
        ));
        events.push(apply("p2"));
        let (edit, _) = materialize(&m, &events);
        assert_eq!(edit.placed[0].track, "v3");
        assert_eq!(edit.tracks[0].id, "v3", "new video tracks go on top");

        events.push(undo("p2"));
        let (edit, _) = materialize(&m, &events);
        assert_eq!(edit.placed[0].track, "v2");
        assert_eq!(edit.placed[0].at.time, 2.0);
        assert!(!edit.tracks.iter().any(|t| t.id == "v3"));

        events.push(propose("p3", Operation::Unplace { id: "p1".into() }));
        events.push(apply("p3"));
        assert!(materialize(&m, &events).0.placed.is_empty());
    }

    #[test]
    fn placing_b_roll_from_the_main_video_leaves_it_out_there() {
        let m = vec![media("m1", 10.0), media("m2", 4.0)];
        let mut op = place("v2", "m2", 2.0, 3.0);
        if let Operation::Place {
            leave_out_of_main, ..
        } = &mut op
        {
            *leave_out_of_main = true;
        }
        let (edit, _) = materialize(&m, &[propose("p1", op), apply("p1")]);
        assert_eq!(planned_duration(&edit), 10.0);
        assert!(
            !edit
                .clips
                .iter()
                .find(|c| c.media_id == "m2")
                .unwrap()
                .enabled
        );
    }

    #[test]
    fn an_older_edit_reads_without_its_captions_track() {
        let mut old = serde_json::to_value(Edit::default()).unwrap_or_default();
        old["tracks"] = serde_json::json!([
            { "id": "v1", "kind": "video" },
            { "id": "c1", "kind": "captions", "locked": true },
            { "id": "a1", "kind": "audio" },
            { "id": "a3", "kind": "audio" },
        ]);
        let edit: Edit = serde_json::from_value(old).unwrap_or_default();
        let ids: Vec<&str> = edit.tracks.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, ["v1", "a1", "a3"]);
    }

    #[test]
    fn tracks_are_added_removed_and_set() {
        let m = vec![media("m1", 10.0)];
        let events = vec![
            propose("p1", Operation::AddTrack { id: "a3".into() }),
            apply("p1"),
            propose("p2", place("a3", "m1", 0.0, 2.0)),
            apply("p2"),
            propose(
                "p3",
                Operation::SetTrack {
                    id: "a3".into(),
                    hidden: None,
                    muted: Some(true),
                    locked: None,
                },
            ),
            apply("p3"),
        ];
        let (edit, _) = materialize(&m, &events);
        let ids: Vec<&str> = edit.tracks.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, ["v2", "v1", "a1", "a2", "a3"]);
        assert!(edit.tracks[4].muted);
        let mut more = events.clone();
        more.push(propose("p4", Operation::RemoveTrack { id: "a3".into() }));
        more.push(apply("p4"));
        more.push(propose("p5", Operation::RemoveTrack { id: "v1".into() }));
        more.push(apply("p5"));
        let (edit, _) = materialize(&m, &more);
        assert!(edit.placed.is_empty(), "items go with their track");
        assert!(
            edit.tracks.iter().any(|t| t.id == "v1"),
            "V1 can't be removed"
        );
    }

    #[test]
    fn a_format_one_edit_serializes_as_before() {
        let m = vec![media("m1", 10.0)];
        let (edit, _) = materialize(&m, &[propose("p1", cut("m1", 2.0, 4.0)), apply("p1")]);
        let text = serde_json::to_string(&edit).unwrap();
        assert!(
            !text.contains("tracks") && !text.contains("placed"),
            "{text}"
        );
    }

    #[test]
    fn placing_in_the_sequence_reorders_and_includes() {
        let m = vec![media("m1", 5.0), media("m2", 3.0)];
        let events = vec![
            propose(
                "p1",
                Operation::SetClipEnabled {
                    media_id: "m2".into(),
                    enabled: false,
                },
            ),
            apply("p1"),
            propose(
                "p2",
                Operation::PlaceInSequence {
                    media_id: "m2".into(),
                    before: Some("m1".into()),
                },
            ),
            apply("p2"),
        ];
        let (edit, _) = materialize(&m, &events);
        assert_eq!(edit.clips[0].media_id, "m2");
        assert!(edit.clips[0].enabled);
        assert_eq!(planned_duration(&edit), 8.0);
    }

    #[test]
    fn each_change_says_who_decided_it_last() {
        let m = vec![media("m1", 5.0)];
        let by_agent = Event::Apply {
            id: "p1".into(),
            time: String::new(),
            author: Author::agent("editor"),
        };
        let mut events = vec![propose("p1", cut("m1", 1.0, 2.0))];
        assert_eq!(materialize(&m, &events).1[0].decided_by, None);
        events.push(by_agent);
        let decided = materialize(&m, &events).1[0].decided_by.clone();
        assert_eq!(decided.map(|a| a.name), Some("editor".to_string()));
        events.push(undo("p1"));
        let decided = materialize(&m, &events).1[0].decided_by.clone();
        assert_eq!(decided.map(|a| a.kind), Some(Author::human().kind));
    }

    /// m1 (5 s) is the main video; m2 (4 s) waits out of it.
    fn main_and_spare() -> Vec<MediaItem> {
        let mut spare = media("m2", 4.0);
        spare.starts_left_out = true;
        vec![media("m1", 5.0), spare]
    }

    /// All of m2 spliced in at the end of m1.
    fn splice_m2() -> Operation {
        Operation::Insert {
            insert: Splice {
                at: SourcePoint {
                    media_id: "m1".into(),
                    time: 5.0,
                },
                media_id: "m2".into(),
                start: 0.0,
                end: 4.0,
            },
        }
    }

    #[test]
    fn a_cut_made_after_footage_was_spliced_in_cuts_it_there() {
        let m = main_and_spare();
        let mut events = vec![propose("p1", splice_m2()), apply("p1")];
        assert_eq!(planned_duration(&materialize(&m, &events).0), 9.0);
        events.extend([propose("p2", cut("m2", 1.0, 2.0)), apply("p2")]);
        assert_eq!(planned_duration(&materialize(&m, &events).0), 8.0);
        let back = Operation::RestoreRanges {
            ranges: vec![TimeRange {
                media_id: "m2".into(),
                start: 1.0,
                end: 2.0,
            }],
        };
        events.extend([propose("p3", back), apply("p3")]);
        assert_eq!(planned_duration(&materialize(&m, &events).0), 9.0);
    }

    fn spell(start: f64, text: Option<&str>) -> Operation {
        Operation::SetWordText {
            media_id: "m1".into(),
            start,
            was: "cloud".into(),
            text: text.map(String::from),
        }
    }

    fn spelled(edit: &Edit) -> Vec<String> {
        let mut words: Vec<Word> = [(0.5, "the"), (1.02, "cloud"), (2.0, "code")]
            .iter()
            .enumerate()
            .map(|(i, (start, text))| Word {
                id: format!("m1.w{i}"),
                start: *start,
                end: start + 0.3,
                text: text.to_string(),
            })
            .collect();
        spell_words(edit, "m1", &mut words);
        words.into_iter().map(|w| w.text).collect()
    }

    #[test]
    fn a_word_spelled_another_way_reads_so_until_undone_or_reset() {
        let m = vec![media("m1", 5.0)];
        // Saved with the time the word had then: a new transcript's word a
        // little off it still takes the spelling.
        let mut events = vec![propose("p1", spell(1.0, Some("Claude"))), apply("p1")];
        assert_eq!(
            spelled(&materialize(&m, &events).0),
            ["the", "Claude", "code"]
        );
        events.extend([propose("p2", spell(1.0, Some("Claude Code"))), apply("p2")]);
        assert_eq!(
            spelled(&materialize(&m, &events).0),
            ["the", "Claude Code", "code"]
        );
        events.push(undo("p2"));
        assert_eq!(
            spelled(&materialize(&m, &events).0),
            ["the", "Claude", "code"]
        );
        events.extend([propose("p3", spell(1.0, None)), apply("p3")]);
        assert_eq!(
            spelled(&materialize(&m, &events).0),
            ["the", "cloud", "code"]
        );
        // Nowhere near a word, it changes nothing.
        let events = vec![propose("p4", spell(3.0, Some("x"))), apply("p4")];
        assert_eq!(
            spelled(&materialize(&m, &events).0),
            ["the", "cloud", "code"]
        );
    }

    #[test]
    fn footage_spliced_in_plays_in_the_main_video() {
        let m = main_and_spare();
        let mut events = vec![propose("p1", splice_m2()), apply("p1")];
        let edit = materialize(&m, &events).0;
        // m2 is still left out as a clip of its own, but its footage plays.
        assert!(is_removed(&edit, "m2", 1.0, 1.2));
        assert!(plays(&edit, "m2", 1.0, 1.2));
        assert!(in_main_video(&edit, "m2"));
        events.extend([propose("p2", cut("m2", 1.0, 2.0)), apply("p2")]);
        let edit = materialize(&m, &events).0;
        assert!(!plays(&edit, "m2", 1.4, 1.6));
        assert!(plays(&edit, "m2", 3.0, 3.2));
        // Spliced into a clip that's left out, nothing of it plays.
        let off = Operation::SetClipEnabled {
            media_id: "m1".into(),
            enabled: false,
        };
        events.extend([propose("p3", off), apply("p3")]);
        let edit = materialize(&m, &events).0;
        assert!(!plays(&edit, "m2", 3.0, 3.2));
        assert!(!in_main_video(&edit, "m2"));
    }

    #[test]
    fn footage_cut_before_it_was_spliced_in_still_plays_there() {
        let m = main_and_spare();
        let events = vec![
            propose("p1", cut("m2", 0.0, 4.0)),
            apply("p1"),
            propose("p2", splice_m2()),
            apply("p2"),
        ];
        assert_eq!(planned_duration(&materialize(&m, &events).0), 9.0);
    }

    #[test]
    fn deleting_inside_spliced_footage_can_leave_a_gap_there() {
        let m = main_and_spare();
        let gap = Operation::RemoveWithGap {
            ranges: vec![TimeRange {
                media_id: "m2".into(),
                start: 1.0,
                end: 2.0,
            }],
        };
        let events = vec![
            propose("p1", splice_m2()),
            apply("p1"),
            propose("p2", gap),
            apply("p2"),
        ];
        let (edit, _) = materialize(&m, &events);
        let spans: Vec<(f64, f64)> = timeline(&edit)
            .iter()
            .map(|s| (s.out_start, s.out_end))
            .collect();
        assert_eq!(spans, vec![(0.0, 5.0), (5.0, 6.0), (7.0, 9.0)]);
    }

    #[test]
    fn videos_added_left_out_wait_until_placed() {
        let mut later = media("m2", 3.0);
        later.starts_left_out = true;
        let m = vec![media("m1", 5.0), later];
        let (edit, _) = materialize(&m, &[]);
        assert!(edit.clips[0].enabled);
        assert!(!edit.clips[1].enabled);
        assert_eq!(planned_duration(&edit), 5.0);
        let place = Operation::PlaceInSequence {
            media_id: "m2".into(),
            before: None,
        };
        let (edit, _) = materialize(&m, &[propose("p1", place), apply("p1")]);
        assert!(edit.clips[1].enabled);
        assert_eq!(planned_duration(&edit), 8.0);
    }

    #[test]
    fn tiny_fragments_are_dropped() {
        let m = vec![media("m1", 10.0)];
        let events = vec![propose("p1", cut("m1", 0.0, 9.97)), apply("p1")];
        let (edit, _) = materialize(&m, &events);
        assert!(timeline(&edit).is_empty());
    }
}

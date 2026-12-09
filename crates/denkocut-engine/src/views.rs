// SPDX-License-Identifier: AGPL-3.0-only

use std::collections::HashMap;

use serde_json::{json, Value};

use crate::captions;
use crate::commands::Ctx;
use crate::edit;
use crate::error::Result;
use crate::layout;
use crate::model::{
    Edit, MediaKind, Operation, Placed, ProposalStatus, Side, TimelineSegment, Word,
};
use crate::project::Project;
use crate::render;
use crate::util::{clock, round3};
use crate::waveform::{self, Peaks};

pub(crate) fn status_json(p: &Project) -> Result<Value> {
    let edit = p.edit()?;
    let proposals = p.proposals()?;
    let pending = proposals
        .iter()
        .filter(|x| x.status == ProposalStatus::Proposed)
        .count();
    let mut clips = Vec::new();
    for m in &p.file.media {
        let transcript = p.transcript_with(&edit, &m.id)?;
        let path = p.media_path(m);
        clips.push(json!({
            "id": m.id,
            "file": m.path,
            "path": path.display().to_string(),
            "outside_folder": !path.starts_with(&p.root),
            "kind": m.kind,
            "duration": m.info.duration,
            "size": m.info.width.zip(m.info.height).map(|(w, h)| format!("{w}x{h}")),
            "fps": m.info.fps,
            // Its own clip, or footage spliced in from it, is in the main video.
            "in_edit": edit::in_main_video(&edit, &m.id),
            "transcribed": transcript.is_some(),
            "transcribing": p.transcribing(&m.id),
            "words": transcript.as_ref().map(|t| t.words.len()),
            "language": transcript.and_then(|t| t.language),
            "speech_seconds": p.speech(&m.id)?,
            "voice": crate::voice::mode_of(&edit, &m.id),
            "voice_strength": crate::voice::clean_of(&edit, &m.id)
                .filter(|v| v.clean != "off")
                .map(|v| if v.light() { "light" } else { "strong" }),
            "voice_tone": crate::voice::clean_of(&edit, &m.id).and_then(|v| v.tone.clone()),
            "voice_even": crate::voice::clean_of(&edit, &m.id).and_then(|v| v.even.clone()),
            "level_db": crate::voice::level_of(&edit, &m.id),
            "channel": crate::voice::channel_of(&edit, &m.id),
            "warnings": m.info.warnings,
        }));
    }
    // What Undo and Redo would act on: the most recently applied proposal,
    // and the most recently undone one that is still undone.
    let (events, history_warning) = p.events_checked()?;
    let undo = edit::undo_target(&events, &proposals);
    let redo = edit::redo_target(&events, &proposals);
    Ok(json!({
        "project": p.root.display().to_string(),
        "name": p.file.name,
        "clips": clips,
        "edit": {
            "planned_duration": render::snapped_duration(p, &edit),
            "segments": render::segments(p, &edit).len(),
            "applied_proposals": edit.applied,
            "captions": edit.captions,
            "clip_order": edit.clips.iter().map(|c| c.media_id.clone()).collect::<Vec<_>>(),
            "undo": undo,
            "redo": redo,
        },
        "pending_proposals": pending,
        "stills_allowed": p.file.agents_see_stills,
        // The person's answer on 16:9 captions for new projects; null until given.
        "horizontal_captions_saved": crate::brand::config_dir()
            .ok()
            .and_then(|dir| crate::captions::saved_horizontal_in(&dir)),
        "targets": p.file.targets,
        "version": p.versions()?.into_iter().find(|v| v.current).map(|v| json!({ "id": v.id, "name": v.name })),
        "warnings": history_warning.into_iter().collect::<Vec<_>>(),
    }))
}

/// "[m1.w0–m1.w12 | 0.00–3.41] words ~~removed~~ words".
fn flush_line(
    text: &mut String,
    line: &mut Vec<String>,
    first: Option<&Word>,
    last: &Word,
    in_removed: &mut bool,
) {
    if line.is_empty() {
        return;
    }
    if *in_removed {
        if let Some(l) = line.last_mut() {
            l.push_str("~~");
        }
        *in_removed = false;
    }
    if let Some(f) = first {
        text.push_str(&format!(
            "[{}–{} | {:.2}–{:.2}] {}\n",
            f.id,
            last.id,
            f.start,
            last.end,
            line.join(" ")
        ));
    }
    line.clear();
}

pub(crate) fn transcript_lines(
    p: &Project,
    edit: &Edit,
    only: Option<&str>,
) -> Result<(String, Vec<Value>)> {
    let mut text = String::new();
    let mut media_json = Vec::new();
    let mut ids: Vec<String> = edit.clips.iter().map(|c| c.media_id.clone()).collect();
    for m in &p.file.media {
        if !ids.contains(&m.id) && m.kind != MediaKind::Image {
            ids.push(m.id.clone());
        }
    }
    for id in ids {
        if only.map(|o| o != id).unwrap_or(false) {
            continue;
        }
        let item = p.media(&id)?;
        let state = if edit::in_main_video(edit, &id) {
            "in the edit"
        } else {
            "left out"
        };
        text.push_str(&format!(
            "## {id} · {} · {} · {state}\n",
            item.path,
            clock(item.info.duration)
        ));
        let Some(t) = p.transcript_with(edit, &id)? else {
            let why = if !item.info.has_audio {
                "(no sound)"
            } else if p.speech(&id)?.is_some_and(|s| s < 1.0) {
                "(no speech heard)"
            } else {
                "(not transcribed yet)"
            };
            text.push_str(why);
            text.push_str("\n\n");
            continue;
        };
        let mut words_json = Vec::new();
        let mut line: Vec<String> = Vec::new();
        let mut line_first: Option<&Word> = None;
        let mut in_removed = false;
        for (i, w) in t.words.iter().enumerate() {
            let removed = !edit::plays(edit, &id, w.start, w.end);
            words_json.push(json!({"id": w.id, "start": w.start, "end": w.end, "text": w.text, "kept": !removed}));
            if line_first.is_none() {
                line_first = Some(w);
            }
            let mut piece = w.text.clone();
            if removed && !in_removed {
                piece = format!("~~{piece}");
                in_removed = true;
            } else if !removed && in_removed {
                if let Some(l) = line.last_mut() {
                    l.push_str("~~");
                }
                in_removed = false;
            }
            line.push(piece);
            let next_gap = t.words.get(i + 1).map(|n| n.start - w.end).unwrap_or(0.0);
            let sentence_end = w.text.trim_end().ends_with(['.', '?', '!']);
            if line.len() >= 14 || next_gap > 0.8 || sentence_end || i + 1 == t.words.len() {
                flush_line(&mut text, &mut line, line_first, w, &mut in_removed);
                line_first = None;
            }
        }
        text.push('\n');
        media_json.push(json!({"id": id, "language": t.language, "words": words_json}));
    }
    text.push_str(
        "Removed words are shown as ~~struck through~~. Use word ids with `cut` and `restore`.\n",
    );
    Ok((text, media_json))
}

/// At its whole length; `plays_to` says where it stops playing when that's
/// sooner (the end of the main video).
fn shown_json(
    p: &Project,
    r: &layout::Resolved,
    status: &str,
    peaks: &mut HashMap<String, Option<Peaks>>,
    ctx: &Ctx,
) -> Result<Value> {
    let mut v = placed_json(p, &r.placed, r.out_start, r.full_end, status, peaks, ctx)?;
    if r.out_end < r.full_end - 1e-3 {
        v["plays_to"] = json!(round3(r.out_end));
    }
    Ok(v)
}
pub(crate) fn placed_json(
    p: &Project,
    item: &Placed,
    out_start: f64,
    out_end: f64,
    status: &str,
    peaks: &mut HashMap<String, Option<Peaks>>,
    ctx: &Ctx,
) -> Result<Value> {
    if let Some(g) = &item.graphic {
        return Ok(crate::graphics::item_json(
            item, g, out_start, out_end, status,
        ));
    }
    let media = p.media(&item.media_id)?;
    let mut value = json!({
        "id": item.id,
        "track": item.track,
        "media_id": item.media_id,
        "file": media.path,
        "media_kind": media.kind,
        "at": item.at,
        "src_in": round3(item.src_in),
        "length": round3(item.length),
        "gain_db": item.gain_db,
        "fade_in": item.fade_in,
        "fade_out": item.fade_out,
        "duck_db": item.duck_db,
        "speed": item.speed,
        "out_start": round3(out_start),
        "out_end": round3(out_end),
        "status": status,
    });
    crate::piece::extend_placed_json(&mut value, item, out_start);
    if media.kind == MediaKind::Audio {
        if !peaks.contains_key(&item.media_id) {
            let progress = |m: &str| ctx.say(m);
            let loaded = waveform::ensure_peaks(&ctx.tools, p, &item.media_id, &progress).ok();
            peaks.insert(item.media_id.clone(), loaded);
        }
        if let Some(Some(found)) = peaks.get(&item.media_id) {
            value["levels"] = json!(found.slice(
                item.src_in,
                item.src_in + (out_end - out_start) * item.speed
            ));
        }
    }
    Ok(value)
}

pub(crate) fn timeline_json(ctx: &Ctx, p: &Project, target: &str) -> Result<Value> {
    let edit = p.edit()?;
    let fps = render::choose_fps(p, &edit);
    let segs = render::segments(p, &edit);
    let target = &crate::graphics::frame_target(p, target)?;

    let mut warnings: Vec<String> = Vec::new();
    let mut peaks: HashMap<String, Option<Peaks>> = HashMap::new();
    let segments = segments_json(ctx, p, &edit, &segs, &mut peaks, &mut warnings)?;
    let (mut tracks, hidden) = tracks_json(ctx, p, &edit, &segs, &mut peaks)?;
    crate::graphics::add_renders(p, &edit, target, &mut tracks)?;
    let graphics_style = crate::graphics::current_style(&edit);
    warnings.extend(graphics_style.warning.clone());
    Ok(json!({
        "duration": round3(segs.last().map(|s| s.out_end).unwrap_or(0.0)),
        "markers": markers_json(&edit, &segs),
        "tracks": tracks,
        "hidden": hidden,
        "fps": fps,
        "levels_per_second": waveform::LEVELS_PER_SECOND,
        "segments": segments,
        "cuts": cuts_json(p, &edit, &segs, fps),
        "captions": {
            "enabled": edit.captions.enabled,
            "style": edit.captions.style,
            "max_words": edit.captions.max_words,
            "cues": cues_json(p, &edit, &segs, target)?,
        },
        "captions_settings": edit.captions,
        "audio_settings": {
            "crossfade_frames": crate::join::crossfade_frames(p, &edit),
            "room_tone": !edit.audio.room_tone_off,
        },
        "graphics_style": graphics_style,
        // Where the words play, for sound that dips under them (duck.rs).
        "speech": crate::duck::speech(p, &edit, &segs)?
            .iter()
            .map(|(a, b)| [*a, *b])
            .collect::<Vec<_>>(),
        "warnings": warnings,
    }))
}

/// Levels are read once per file into `peaks`; a file whose levels can't be
/// read adds a warning.
fn segments_json(
    ctx: &Ctx,
    p: &Project,
    edit: &Edit,
    segs: &[TimelineSegment],
    peaks: &mut HashMap<String, Option<Peaks>>,
    warnings: &mut Vec<String>,
) -> Result<Vec<Value>> {
    let progress = |m: &str| ctx.say(m);
    let mut segments = Vec::new();
    let mut faces: HashMap<String, Option<crate::faces::Faces>> = HashMap::new();
    let fps = render::choose_fps(p, edit);
    for (i, s) in segs.iter().enumerate() {
        // A gap (black and silence) before the piece.
        let gap = edit::gap_before(segs, i);
        if gap > 1e-6 {
            segments.push(json!({
                "kind": "gap",
                "out_start": round3(s.out_start - gap),
                "out_end": round3(s.out_start),
            }));
        }
        let item = p.media(&s.media_id)?;
        if !peaks.contains_key(&s.media_id) {
            let loaded = if item.info.has_audio {
                match waveform::ensure_peaks(&ctx.tools, p, &s.media_id, &progress) {
                    Ok(found) => Some(found),
                    Err(e) => {
                        warnings.push(format!(
                            "Could not read the audio levels of {}: {e}",
                            item.path
                        ));
                        None
                    }
                }
            } else {
                None
            };
            peaks.insert(s.media_id.clone(), loaded);
        }
        let levels = peaks
            .get(&s.media_id)
            .and_then(Option::as_ref)
            .map(|found| found.slice(s.src_start, s.src_end))
            .unwrap_or_default();
        let off = |side: Side| -> Vec<[f64; 2]> {
            edit::sides_off(edit, side, &s.media_id)
                .iter()
                .filter_map(|(a, b)| {
                    let x = a.max(s.src_start);
                    let y = b.min(s.src_end);
                    (y > x).then(|| [round3(s.out_at(x)), round3(s.out_at(y))])
                })
                .collect()
        };
        let mut segment = json!({
            "media_id": s.media_id,
            "file": item.path,
            "src_start": round3(s.src_start),
            "src_end": round3(s.src_end),
            "out_start": round3(s.out_start),
            "out_end": round3(s.out_end),
            "speed": s.speed,
            "picture_off": off(Side::Picture),
            "sound_off": off(Side::Sound),
            "levels": levels,
            // A video with no sound track has nothing on A1.
            "has_audio": item.info.has_audio,
        });
        crate::piece::extend_segment_json(&mut segment, edit, s, fps);
        // As fractions of its picture.
        if let Some(face) = faces
            .entry(s.media_id.clone())
            .or_insert_with(|| crate::faces::cached(p, &s.media_id))
            .as_ref()
            .and_then(|f| f.main_face(s.src_start, s.src_end))
        {
            segment["face"] = json!({ "x": face.x, "y": face.y, "w": face.w, "h": face.h });
        }
        if let Some(spliced) = crate::main_edits::insert_of(edit, s, fps) {
            segment["kind"] = json!("insert");
            segment["insert"] = json!(spliced.id);
        }
        segments.push(segment);
    }
    Ok(segments)
}

/// `removed_by` is empty where two different clips meet.
fn cuts_json(p: &Project, edit: &Edit, segs: &[TimelineSegment], fps: u32) -> Vec<Value> {
    let tolerance = 1.5 / fps.max(1) as f64;
    let length = |id: &str| p.media(id).ok().map(|m| m.info.duration);
    let pictures = crate::join::picture_joins(edit, segs, fps, length);
    let joins: Vec<render::Join> = pictures.iter().map(|j| j.join).collect();
    let sound = crate::join::sound(
        edit,
        segs,
        &joins,
        fps,
        crate::join::crossfade_seconds(p, edit, fps),
        length,
        |id| p.media(id).is_ok_and(|m| m.info.has_audio),
    );
    (1..segs.len())
        .map(|i| {
            let (a, b) = (&segs[i - 1], &segs[i]);
            let mut by: Vec<String> = Vec::new();
            if a.media_id == b.media_id {
                for r in &edit.removed {
                    let between = r.media_id == a.media_id
                        && r.start <= b.src_start + tolerance
                        && r.end >= a.src_end - tolerance;
                    if between && !by.contains(&r.op_id) {
                        by.push(r.op_id.clone());
                    }
                }
            }
            let picture = &pictures[i];
            // As it renders: shortened to the footage there is, and a
            // dissolve, wipe or push without any dips to black instead.
            let transition = picture.kind.as_ref().map(|kind| {
                json!({
                    "kind": kind,
                    "duration": picture.asked,
                    "seconds_used": round3(picture.used),
                    "shortened_because": picture.shortened_because,
                    "dips": matches!(picture.join, render::Join::Dip(_)),
                })
            });
            let cut = sound.cuts.get(i).cloned().unwrap_or_default();
            json!({
                "at": round3(b.out_start),
                "media_id": b.media_id,
                "out": { "media_id": a.media_id, "time": round3(a.src_end) },
                "in": { "media_id": b.media_id, "time": round3(b.src_start) },
                "removed_by": by,
                "continuous": picture.join == render::Join::Continuous,
                "gap": round3(edit::gap_before(segs, i)),
                "transition": transition,
                "audio": {
                    "kind": if cut.kind.is_empty() { "straight".to_string() } else { cut.kind },
                    "seconds": round3(cut.seconds),
                    "shortened_because": cut.shortened_because,
                    "crossfade": round3(cut.crossfade),
                },
            })
        })
        .collect()
}

fn cues_json(
    p: &Project,
    edit: &Edit,
    segs: &[TimelineSegment],
    target: &crate::model::Target,
) -> Result<Vec<Value>> {
    let frame = (target.width, target.height);
    if !edit.captions.enabled || (frame.0 >= frame.1 && !edit.captions.horizontal) {
        return Ok(Vec::new());
    }
    let mut cues = captions::build_cues(p, edit, segs, frame.0, frame.1)?;
    // Moved off faces, as the render burns them.
    captions::off_faces(p, segs, &mut cues, frame, &target.fit, &edit.captions);
    let aside = crate::graphic_notes::shown_by_graphics(edit, segs, &cues);
    Ok(cues
        .iter()
        .zip(aside)
        .map(|(c, aside)| {
            let mut cue = json!({
                "id": c.id,
                "start": round3(c.start),
                "end": round3(c.end),
                "text": c.text,
                "words": c.words,
                "edited": c.edited,
            });
            if let Some(position) = &c.position {
                cue["position"] = json!(position);
            }
            if let Some(y) = c.y {
                cue["y"] = json!(round3(y * 100.0));
            }
            if !c.emphasis.is_empty() {
                cue["emphasis"] = json!(c.emphasis);
            }
            // Breaks set by hand among its words (`caption-break`): a join
            // inside it, or the end after its last word.
            let set: Vec<Value> = edit
                .caption_breaks
                .iter()
                .filter(|b| {
                    let at = c.words.iter().position(|w| *w == b.word);
                    at.is_some_and(|i| b.join || i + 1 == c.words.len())
                })
                .map(|b| json!({ "word": b.word, "join": b.join }))
                .collect();
            if !set.is_empty() {
                cue["breaks"] = json!(set);
            }
            // A phrase or quote graphic shows these words: not burned in.
            if aside {
                cue["under_graphic"] = json!(true);
            }
            cue
        })
        .collect())
}

fn tracks_json(
    ctx: &Ctx,
    p: &Project,
    edit: &Edit,
    segs: &[TimelineSegment],
    peaks: &mut HashMap<String, Option<Peaks>>,
) -> Result<(Vec<Value>, Vec<Value>)> {
    let (shown, hidden) = layout::resolve(edit, segs);
    let mut placed_by_track: HashMap<String, Vec<Value>> = HashMap::new();
    for r in &shown {
        let mut v = shown_json(p, r, "applied", peaks, ctx)?;
        // Its clip's own level (`gain --media`), on top of its volume.
        v["level_db"] = json!(crate::voice::level_of(edit, &r.placed.media_id));
        placed_by_track
            .entry(r.placed.track.clone())
            .or_default()
            .push(v);
    }
    for prop in p.proposals()? {
        if prop.status != ProposalStatus::Proposed {
            continue;
        }
        if let Operation::Place { .. } | Operation::PlaceGraphic { item: None, .. } = prop.operation
        {
            let mut preview = edit.clone();
            edit::apply_operation(&mut preview, &prop.id, &prop.operation);
            let (would, _) = layout::resolve(&preview, segs);
            if let Some(r) = would.iter().find(|r| r.placed.id == prop.id) {
                let mut v = shown_json(p, r, "proposed", peaks, ctx)?;
                v["level_db"] = json!(crate::voice::level_of(edit, &r.placed.media_id));
                placed_by_track
                    .entry(r.placed.track.clone())
                    .or_default()
                    .push(v);
            }
        }
    }
    let tracks: Vec<Value> = edit
        .tracks
        .iter()
        .map(|t| {
            json!({
                "id": t.id,
                "kind": t.kind,
                "name": t.id.to_uppercase(),
                "label": t.label(),
                "main": t.is_main(),
                "hidden": t.hidden,
                "muted": t.muted,
                "locked": t.locked,
                "accepts": t.accepts(),
                "items": placed_by_track.remove(&t.id).unwrap_or_default(),
            })
        })
        .collect();
    let hidden: Vec<Value> = hidden
        .iter()
        .map(|h| {
            let file = edit
                .placed
                .iter()
                .find(|x| x.id == h.id)
                .and_then(|x| p.media(&x.media_id).ok())
                .map(|m| m.path.clone());
            json!({ "id": h.id, "track": h.track, "reason": h.reason, "file": file })
        })
        .collect();
    Ok((tracks, hidden))
}

/// A marker whose moment is cut sits on the next kept moment; one whose clip
/// is left out isn't shown.
fn markers_json(edit: &Edit, segs: &[TimelineSegment]) -> Vec<Value> {
    let mut markers: Vec<Value> = edit
        .markers
        .iter()
        .filter_map(|m| {
            layout::out_time(segs, &m.at)
                .ok()
                .map(|t| json!({ "id": m.id, "label": m.label, "at": round3(t) }))
        })
        .collect();
    markers.sort_by(|a, b| {
        a["at"]
            .as_f64()
            .unwrap_or(0.0)
            .total_cmp(&b["at"].as_f64().unwrap_or(0.0))
    });
    markers
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{default_targets, MediaItem, MediaKind};
    use crate::project::ProjectFile;

    fn clip(id: &str, has_audio: bool) -> MediaItem {
        MediaItem {
            id: id.into(),
            path: format!("{id}.mp4"),
            fingerprint: String::new(),
            kind: MediaKind::Video,
            starts_left_out: true,
            info: crate::probe::MediaInfo {
                duration: 4.0,
                has_video: true,
                has_audio,
                fps: Some(30.0),
                ..Default::default()
            },
        }
    }

    #[test]
    fn a_clip_without_a_transcript_says_why() {
        let root = std::env::temp_dir().join(format!("denkocut-views-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let media = vec![clip("m1", false), clip("m2", true), clip("m3", true)];
        let p = Project {
            dir: root.join(crate::project::PROJECT_DIR),
            root: root.clone(),
            file: ProjectFile {
                format_version: 1,
                name: "views".into(),
                engine_version: String::new(),
                created: String::new(),
                media: media.clone(),
                targets: default_targets(),
                current_version: None,
                default_crossfade_frames: None,
                agents_see_stills: false,
            },
        };
        p.save_speech("m2", 0.0).unwrap();
        let (edit, _) = edit::materialize(&media, &[]);
        let (text, _) = transcript_lines(&p, &edit, None).unwrap();
        let notes: Vec<&str> = text.lines().filter(|l| l.starts_with('(')).collect();
        assert_eq!(
            notes,
            ["(no sound)", "(no speech heard)", "(not transcribed yet)"]
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}

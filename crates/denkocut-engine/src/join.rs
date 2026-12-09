// SPDX-License-Identifier: AGPL-3.0-only
//! Picture and sound are joined separately, so a cut's sound can start
//! before its picture (a J cut) or carry on after it (an L cut). A dissolve,
//! wipe, push or sound crossfade borrows half its length from the footage
//! cut away on each side, so nothing changes length; where there isn't
//! enough footage it's shortened, and says why.

use crate::edit::gap_before;
use crate::model::{AudioJoin, Edit, SourcePoint, TimelineSegment};
use crate::project::Project;
use crate::render::Join;

/// Shortest sound a piece keeps after a J or L cut or a crossfade, in frames.
const MIN_FRAMES: f64 = 2.0;

pub const SHORT_PIECES: &str = "the pieces either side of the cut are too short";
pub const NO_FOOTAGE_BEFORE: &str = "there isn't enough footage before the next piece";
pub const NO_FOOTAGE_AFTER: &str = "there isn't enough footage after the piece before the cut";
pub const NO_FOOTAGE_DIP: &str =
    "there's no footage past the cut on one side, so it dips to black instead";

#[derive(Debug, Clone, PartialEq)]
pub struct PictureJoin {
    pub join: Join,
    pub kind: Option<String>,
    pub asked: f64,
    /// The length it renders at.
    pub used: f64,
    pub shortened_because: Option<&'static str>,
}

impl PictureJoin {
    fn plain(join: Join) -> Self {
        Self {
            join,
            kind: None,
            asked: 0.0,
            used: 0.0,
            shortened_because: None,
        }
    }
}

/// The transition stored on the cut before a piece starting at `time` of a
/// clip. It matches within a frame and a half, since cuts move onto the
/// frame grid when they render.
fn transition_on<'a>(edit: &'a Edit, at: &SourcePoint, fps: u32) -> Option<(&'a str, f64)> {
    crate::edit::transition_at(edit, &at.media_id, at.time, fps)
        .map(|t| (t.kind.as_str(), t.duration))
}

/// The same footage carrying on: a split, not a cut (`cut_joins` and
/// `nearest_cut` agree). A freeze frame's edges are splits too: it holds the
/// frame where the piece before ends and the piece after starts, so they
/// take no transition or J or L cut; the sound fades into and out of its
/// silence there (render.rs).
fn is_continuous(prev: &TimelineSegment, s: &TimelineSegment) -> bool {
    prev.media_id == s.media_id && (prev.src_end - s.src_start).abs() < 0.002
}

/// A transition is shortened to whole frames that fit in both pieces and in
/// the footage past each side of its cut; a dissolve, wipe or push with no
/// footage at all past one side dips to black instead. Pieces with a gap
/// between them meet in a plain cut.
pub fn picture_joins(
    edit: &Edit,
    segs: &[TimelineSegment],
    fps: u32,
    length: impl Fn(&str) -> Option<f64>,
) -> Vec<PictureJoin> {
    let f = fps as f64;
    let mut out = Vec::new();
    for (i, s) in segs.iter().enumerate() {
        let Some(prev) = i.checked_sub(1).map(|j| &segs[j]) else {
            out.push(PictureJoin::plain(Join::Cut));
            continue;
        };
        if is_continuous(prev, s) {
            out.push(PictureJoin::plain(Join::Continuous));
            continue;
        }
        let at = SourcePoint {
            media_id: s.media_id.clone(),
            time: s.src_start,
        };
        let transition = transition_on(edit, &at, fps).filter(|_| gap_before(segs, i) <= 1e-6);
        let Some((kind, asked)) = transition else {
            out.push(PictureJoin::plain(Join::Cut));
            continue;
        };
        let half = ((asked / 2.0)
            .min(prev.out_len() / 2.0)
            .min(s.out_len() / 2.0)
            * f)
            .floor()
            .max(1.0)
            / f;
        let mut because = (asked / 2.0 > half + 1e-9).then_some(SHORT_PIECES);
        let kind_name = match kind {
            "dip" => "black",
            k => k,
        };
        let join = match kind_name {
            "white" => Join::DipWhite(half * 2.0),
            "dissolve" | "wipe" | "push" => {
                let prev_len = length(&prev.media_id).unwrap_or(0.0);
                let fits = |h: f64| {
                    prev.src_end + h * prev.speed <= prev_len - 0.001
                        && s.src_start - h * s.speed >= 0.0
                };
                // Footage past each side, in output seconds, in whole frames.
                let spare = ((prev_len - 0.001 - prev.src_end) / prev.speed)
                    .min(s.src_start / s.speed)
                    .max(0.0);
                let spare = (spare * f).floor() / f;
                let h = if fits(half) {
                    Some(half)
                } else if spare >= 1.0 / f && fits(spare) {
                    because = Some(if prev.src_end + half * prev.speed > prev_len - 0.001 {
                        NO_FOOTAGE_AFTER
                    } else {
                        NO_FOOTAGE_BEFORE
                    });
                    Some(spare)
                } else {
                    None
                };
                match (kind_name, h) {
                    ("dissolve", Some(h)) => Join::Dissolve(h * 2.0),
                    ("wipe", Some(h)) => Join::Wipe(h * 2.0),
                    ("push", Some(h)) => Join::Push(h * 2.0),
                    _ => {
                        because = Some(NO_FOOTAGE_DIP);
                        Join::Dip(half * 2.0)
                    }
                }
            }
            _ => Join::Dip(half * 2.0),
        };
        out.push(PictureJoin {
            used: join_length(join),
            join,
            kind: Some(kind_name.to_string()),
            asked,
            shortened_because: because,
        });
    }
    out
}

pub fn join_length(join: Join) -> f64 {
    match join {
        Join::Cut | Join::Continuous => 0.0,
        Join::Dissolve(d) | Join::Dip(d) | Join::DipWhite(d) | Join::Wipe(d) | Join::Push(d) => d,
    }
}

/// A wipe and a push bring the next picture in from the left.
pub fn xfade(join: Join) -> Option<(&'static str, f64)> {
    match join {
        Join::Dissolve(d) => Some(("fade", d)),
        Join::Wipe(d) => Some(("wiperight", d)),
        Join::Push(d) => Some(("slideright", d)),
        _ => None,
    }
}

/// In frames: what the edit set, else the project's default (none for
/// projects made before crossfades).
pub fn crossfade_frames(project: &Project, edit: &Edit) -> u32 {
    edit.audio
        .crossfade_frames
        .or(project.file.default_crossfade_frames)
        .unwrap_or(0)
}

pub fn crossfade_seconds(project: &Project, edit: &Edit, fps: u32) -> f64 {
    crossfade_frames(project, edit) as f64 / fps.max(1) as f64
}

pub fn audio_join_at<'a>(
    edit: &'a Edit,
    prev: &TimelineSegment,
    s: &TimelineSegment,
    fps: u32,
) -> Option<&'a AudioJoin> {
    let tolerance = 1.5 / fps.max(1) as f64;
    let near = |p: &SourcePoint, media: &str, t: f64| {
        p.media_id == media && (p.time - t).abs() <= tolerance
    };
    edit.audio_joins.iter().find(|j| {
        near(&j.from, &prev.media_id, prev.src_end) && near(&j.to, &s.media_id, s.src_start)
    })
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SoundCut {
    /// "straight", "j" or "l".
    pub kind: String,
    pub asked: f64,
    /// How far the sound leads or trails its picture, as it renders.
    pub seconds: f64,
    pub shortened_because: Option<&'static str>,
    /// The sound crossfade at this cut, in seconds (0: a short fade each side).
    pub crossfade: f64,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Sound {
    /// For each piece: output seconds of sound added before its start and
    /// after its end (negative takes sound away).
    pub extend: Vec<(f64, f64)>,
    pub cuts: Vec<SoundCut>,
}

impl Sound {
    /// Seconds added before and after piece `i` (none when unknown).
    pub fn extend_at(&self, i: usize) -> (f64, f64) {
        self.extend.get(i).copied().unwrap_or((0.0, 0.0))
    }

    pub fn crossfade_at(&self, i: usize) -> f64 {
        self.cuts.get(i).map_or(0.0, |c| c.crossfade)
    }

    pub fn is_plain(&self) -> bool {
        self.extend.iter().all(|&(a, b)| a == 0.0 && b == 0.0)
            && self.cuts.iter().all(|c| c.crossfade == 0.0)
    }
}

/// Where each piece's sound starts and ends: J and L cuts move a cut's sound
/// earlier or later than its picture, then a crossfade of `crossfade`
/// seconds overlaps the sound at every real cut. Each borrows footage cut
/// away next to the cut, so the sound stays as long as the picture; where
/// there isn't enough it's shortened. A file without sound plays silence,
/// which can be as long as needed. `joins` say which cuts are real.
pub fn sound(
    edit: &Edit,
    segs: &[TimelineSegment],
    joins: &[Join],
    fps: u32,
    crossfade: f64,
    length: impl Fn(&str) -> Option<f64>,
    has_audio: impl Fn(&str) -> bool,
) -> Sound {
    let f = fps as f64;
    let n = segs.len();
    let mut extend = vec![(0.0f64, 0.0f64); n];
    let mut cuts = vec![
        SoundCut {
            kind: "straight".into(),
            ..SoundCut::default()
        };
        n
    ];
    let real = |i: usize| {
        i > 0
            && joins.get(i).copied().unwrap_or(Join::Cut) != Join::Continuous
            && gap_before(segs, i) <= 1e-6
    };
    // Footage, in output seconds, before a piece's sound starts and after
    // it ends, given how far it already reaches.
    let room_before = |i: usize, ext: (f64, f64)| {
        let s = &segs[i];
        if !has_audio(&s.media_id) {
            return f64::INFINITY;
        }
        (s.src_start / s.speed - ext.0).max(0.0)
    };
    let room_after = |i: usize, ext: (f64, f64)| {
        let s = &segs[i];
        if !has_audio(&s.media_id) {
            return f64::INFINITY;
        }
        let end = length(&s.media_id).unwrap_or(s.src_end);
        ((end - 0.001 - s.src_end) / s.speed - ext.1).max(0.0)
    };
    let sound_len = |i: usize, ext: (f64, f64)| segs[i].out_len() + ext.0 + ext.1;
    let frames = |x: f64| (x * f + 1e-6).floor() / f;

    for i in (1..n).filter(|&i| real(i)) {
        let Some(j) = audio_join_at(edit, &segs[i - 1], &segs[i], fps) else {
            continue;
        };
        let asked = j.seconds;
        let keep = MIN_FRAMES / f;
        let (limit, because) = if j.kind == "j" {
            // The next sound starts early; the sound before ends early.
            let footage = room_before(i, extend[i]);
            let piece = sound_len(i - 1, extend[i - 1]) - keep;
            if footage < piece {
                (footage, NO_FOOTAGE_BEFORE)
            } else {
                (piece, SHORT_PIECES)
            }
        } else {
            // The sound before carries on; the next sound starts late.
            let footage = room_after(i - 1, extend[i - 1]);
            let piece = sound_len(i, extend[i]) - keep;
            if footage < piece {
                (footage, NO_FOOTAGE_AFTER)
            } else {
                (piece, SHORT_PIECES)
            }
        };
        let used = frames(asked.min(limit).max(0.0));
        let lead = if j.kind == "j" { used } else { -used };
        extend[i - 1].1 -= lead;
        extend[i].0 += lead;
        cuts[i].kind = j.kind.clone();
        cuts[i].asked = asked;
        cuts[i].seconds = used;
        cuts[i].shortened_because = (used + 1e-9 < asked).then_some(because);
    }

    if crossfade > 0.0 {
        for i in (1..n).filter(|&i| real(i)) {
            // Half from each side, no more than the footage there, and
            // leaving each piece's sound longer than its crossfades.
            let before = crossfade_at(&cuts, i - 1);
            let half = (crossfade / 2.0)
                .min(room_after(i - 1, extend[i - 1]))
                .min(room_before(i, extend[i]))
                .min(sound_len(i - 1, extend[i - 1]) - before - 1.0 / f)
                .min(sound_len(i, extend[i]) - 1.0 / f);
            let half = (half * 48000.0).floor() / 48000.0;
            if half >= 0.001 {
                extend[i - 1].1 += half;
                extend[i].0 += half;
                cuts[i].crossfade = half * 2.0;
            }
        }
    }
    Sound { extend, cuts }
}

fn crossfade_at(cuts: &[SoundCut], i: usize) -> f64 {
    cuts.get(i).map_or(0.0, |c| c.crossfade)
}

fn gaps(segs: &[TimelineSegment]) -> Vec<f64> {
    (0..segs.len()).map(|i| gap_before(segs, i)).collect()
}

pub fn has_gaps(segs: &[TimelineSegment]) -> bool {
    gaps(segs).iter().any(|&g| g > 1e-6)
}

/// The sound pieces `[sa{i}]` joined into `[acat]`: concatenated, with
/// room tone for gaps (from `rooms`: an input and its volume, by the piece
/// after the gap) or silence, and runs of pieces crossfaded where `sound` says so.
///
/// A crossfade joins two different moments, whose sounds are unrelated, so
/// its fades are equal power (sine and cosine): with straight lines the room
/// would dip about 3 dB in the middle of every crossfade.
///
/// A crossfade is a faded-out tail and a faded-in head summed (amerge and
/// pan), joined to the rest with concat. Not FFmpeg's acrossfade: it ends
/// its output as soon as its second input has finished, which happens when
/// the next run's footage comes earlier in the file than the end of the run
/// before (a freeze frame's silence, pieces out of order), and the rest of
/// the sound dropped out. Not amix either: under loudnorm it can stall.
pub fn sound_graph(
    segs: &[TimelineSegment],
    sound: &Sound,
    rooms: &[Option<(usize, f64)>],
    graph: &mut String,
) {
    // Runs of sound joined by plain cuts, with their length in seconds;
    // runs meet in a crossfade.
    let mut runs: Vec<(Vec<String>, f64)> = vec![(Vec::new(), 0.0)];
    let mut fades: Vec<f64> = Vec::new();
    for (i, gap) in gaps(segs).into_iter().enumerate() {
        if gap > 1e-6 {
            match rooms.get(i).copied().flatten() {
                Some((n, db)) => graph.push_str(&format!(
                    "[{n}:a:0]asetpts=PTS-STARTPTS,aformat=sample_fmts=fltp:sample_rates=48000:channel_layouts=stereo,atrim=duration={gap:.4},volume={db:.2}dB,afade=t=in:d={e},afade=t=out:st={:.4}:d={e}[ga{i}];\n",
                    (gap - crate::room_tone::EDGE).max(0.0),
                    e = crate::room_tone::EDGE
                )),
                None => graph.push_str(&format!(
                    "anullsrc=r=48000:cl=stereo,atrim=duration={gap:.4}[ga{i}];\n"
                )),
            }
            if let Some(r) = runs.last_mut() {
                r.0.push(format!("[ga{i}]"));
                r.1 += gap;
            }
        }
        if sound.crossfade_at(i) > 0.0 {
            runs.push((Vec::new(), 0.0));
            fades.push(sound.crossfade_at(i));
        }
        if let Some(r) = runs.last_mut() {
            let (pre, post) = sound.extend_at(i);
            r.0.push(format!("[sa{i}]"));
            r.1 += segs[i].out_len() + pre + post;
        }
    }
    if runs.len() == 1 {
        graph.push_str(&format!(
            "{}concat=n={}:v=0:a=1[acat];\n",
            runs[0].0.concat(),
            runs[0].0.len()
        ));
        return;
    }
    // Times are in seconds, not samples: the loudness filter after this runs
    // the whole chain at its own sample rate.
    let mut order = String::new();
    for (k, (inputs, len)) in runs.iter().enumerate() {
        let head = if k > 0 { fades[k - 1] } else { 0.0 };
        let tail = fades.get(k).copied().unwrap_or(0.0);
        let body_end = (len - tail).max(head);
        let outs = [
            (head > 0.0, format!("[rh{k}]")),
            (true, format!("[rb{k}]")),
            (tail > 0.0, format!("[rt{k}]")),
        ];
        let n = outs.iter().filter(|(on, _)| *on).count();
        let outs: String = outs
            .into_iter()
            .filter(|(on, _)| *on)
            .map(|(_, l)| l)
            .collect();
        graph.push_str(&format!(
            "{}concat=n={}:v=0:a=1,asplit={n}{outs};\n",
            inputs.concat(),
            inputs.len()
        ));
        if head > 0.0 {
            graph.push_str(&format!(
                "[rh{k}]atrim=end={head:.6},asetpts=PTS-STARTPTS,afade=t=in:d={head:.6}:curve=qsin[h{k}];\n"
            ));
            graph.push_str(&format!(
                "[t{}][h{k}]amerge=inputs=2,pan=stereo|c0=c0+c2|c1=c1+c3[x{k}];\n",
                k - 1
            ));
            order.push_str(&format!("[x{k}]"));
        }
        let end = if tail > 0.0 {
            format!(":end={body_end:.6}")
        } else {
            String::new()
        };
        graph.push_str(&format!(
            "[rb{k}]atrim=start={head:.6}{end},asetpts=PTS-STARTPTS[b{k}];\n"
        ));
        order.push_str(&format!("[b{k}]"));
        if tail > 0.0 {
            graph.push_str(&format!(
                "[rt{k}]atrim=start={body_end:.6},asetpts=PTS-STARTPTS,afade=t=out:d={tail:.6}:curve=qsin[t{k}];\n"
            ));
        }
    }
    graph.push_str(&format!(
        "{order}concat=n={}:v=0:a=1[acat];\n",
        2 * runs.len() - 1
    ));
}

/// Black for the gaps of the main video, as `[gv{i}]` before piece `i`.
/// Returns, for each piece, the label of the gap before it.
fn black_gaps(
    segs: &[TimelineSegment],
    size: (u32, u32),
    fps: u32,
    graph: &mut String,
) -> Vec<Option<(String, f64)>> {
    let f = fps as f64;
    gaps(segs)
        .into_iter()
        .enumerate()
        .map(|(i, g)| {
            if g <= 1e-6 {
                return None;
            }
            let frames = (g * f).round().max(1.0);
            graph.push_str(&format!(
                "color=c=black:s={}x{}:r={fps},trim=end_frame={frames:.0},setpts=PTS-STARTPTS,setsar=1,format=yuv420p[gv{i}];\n",
                size.0, size.1
            ));
            Some((format!("[gv{i}]"), frames / f))
        })
        .collect()
}

/// The pictures `[sv{i}]` (each `video_len[i]` long, with any transition
/// handles) joined into `[vcat]`: runs of pieces joined by plain cuts and
/// gaps are concatenated, and runs meet in an xfade that overlaps them by
/// its length.
pub fn picture_graph(
    segs: &[TimelineSegment],
    joins: &[Join],
    size: (u32, u32),
    fps: u32,
    video_len: &[f64],
    graph: &mut String,
) {
    let gaps = black_gaps(segs, size, fps, graph);
    let join = |i: usize| joins.get(i).copied().unwrap_or(Join::Cut);
    let mut runs: Vec<(Vec<String>, f64)> = vec![(Vec::new(), 0.0)];
    for (i, gap) in gaps.iter().enumerate() {
        if i > 0 && xfade(join(i)).is_some() {
            runs.push((Vec::new(), 0.0));
        }
        let Some(run) = runs.last_mut() else {
            continue;
        };
        if let Some((label, len)) = gap {
            run.0.push(label.clone());
            run.1 += len;
        }
        run.0.push(format!("[sv{i}]"));
        run.1 += video_len.get(i).copied().unwrap_or(0.0);
    }
    if runs.len() == 1 {
        graph.push_str(&format!(
            "{}concat=n={}:v=1:a=0[vcat];\n",
            runs[0].0.concat(),
            runs[0].0.len()
        ));
        return;
    }
    let starts: Vec<usize> = (1..segs.len())
        .filter(|&i| xfade(join(i)).is_some())
        .collect();
    let mut current = String::new();
    let mut length = 0.0;
    for (k, (inputs, len)) in runs.iter().enumerate() {
        graph.push_str(&format!(
            "{}concat=n={}:v=1:a=0,fps={fps},settb=1/{fps}[g{k}];\n",
            inputs.concat(),
            inputs.len()
        ));
        if k == 0 {
            current = format!("g{k}");
            length = *len;
            continue;
        }
        let (name, d) = xfade(join(starts[k - 1])).unwrap_or(("fade", 0.0));
        graph.push_str(&format!(
            "[{current}][g{k}]xfade=transition={name}:duration={d:.4}:offset={:.4}[x{k}];\n",
            length - d
        ));
        current = format!("x{k}");
        length += len - d;
    }
    graph.push_str(&format!("[{current}]null[vcat];\n"));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Transition;

    fn piece(m: &str, a: f64, b: f64, out: f64) -> TimelineSegment {
        TimelineSegment {
            media_id: m.into(),
            src_start: a,
            src_end: b,
            out_start: out,
            out_end: out + b - a,
            speed: 1.0,
            freeze: false,
        }
    }
    fn point(m: &str, t: f64) -> SourcePoint {
        SourcePoint {
            media_id: m.into(),
            time: t,
        }
    }
    fn with_transition(kind: &str, duration: f64) -> Edit {
        Edit {
            transitions: vec![Transition {
                at: point("m2", 1.0),
                kind: kind.into(),
                duration,
            }],
            ..Edit::default()
        }
    }
    /// m1 2–4 then m2 1–3: a second of footage past each side of the cut.
    fn two() -> Vec<TimelineSegment> {
        vec![piece("m1", 2.0, 4.0, 0.0), piece("m2", 1.0, 3.0, 2.0)]
    }

    #[test]
    fn wipes_and_pushes_overlap_like_a_dissolve_and_dips_to_white_fade() {
        let segs = two();
        let join = |kind: &str| {
            picture_joins(&with_transition(kind, 1.0), &segs, 30, |_| Some(10.0))[1].join
        };
        assert_eq!(join("wipe"), Join::Wipe(1.0));
        assert_eq!(join("push"), Join::Push(1.0));
        assert_eq!(join("white"), Join::DipWhite(1.0));
        assert_eq!(join("black"), Join::Dip(1.0));
        assert_eq!(join("dip"), Join::Dip(1.0), "older histories say dip");
        assert_eq!(xfade(Join::Wipe(1.0)), Some(("wiperight", 1.0)));
    }

    #[test]
    fn a_dissolve_without_enough_footage_is_shortened_and_says_why() {
        // Only 0.2 s of m2 before the cut.
        let segs = vec![piece("m1", 2.0, 4.0, 0.0), piece("m2", 0.2, 2.2, 2.0)];
        let mut edit = with_transition("dissolve", 1.0);
        edit.transitions[0].at.time = 0.2;
        let j = &picture_joins(&edit, &segs, 30, |_| Some(10.0))[1];
        assert_eq!(j.join, Join::Dissolve(0.4));
        assert_eq!((j.asked, j.used), (1.0, 0.4));
        assert_eq!(j.shortened_because, Some(NO_FOOTAGE_BEFORE));
        // None at all: it dips to black.
        let segs = vec![piece("m1", 2.0, 4.0, 0.0), piece("m2", 0.0, 2.0, 2.0)];
        let mut edit = with_transition("push", 1.0);
        edit.transitions[0].at.time = 0.0;
        let j = &picture_joins(&edit, &segs, 30, |_| Some(10.0))[1];
        assert!(matches!(j.join, Join::Dip(_)), "{j:?}");
        assert_eq!(j.shortened_because, Some(NO_FOOTAGE_DIP));
    }

    #[test]
    fn no_transition_plays_across_a_gap() {
        let mut segs = two();
        segs[1].out_start = 3.0;
        segs[1].out_end = 5.0;
        let j = picture_joins(&with_transition("dissolve", 1.0), &segs, 30, |_| Some(10.0));
        assert_eq!(j[1].join, Join::Cut);
        assert!(has_gaps(&segs));
    }

    fn with_audio_join(kind: &str, seconds: f64) -> Edit {
        Edit {
            audio_joins: vec![AudioJoin {
                from: point("m1", 4.0),
                to: point("m2", 1.0),
                kind: kind.into(),
                seconds,
            }],
            ..Edit::default()
        }
    }

    #[test]
    fn a_j_cut_starts_the_next_sound_early_and_an_l_cut_carries_the_sound_on() {
        let segs = two();
        let joins = [Join::Cut, Join::Cut];
        let s = sound(
            &with_audio_join("j", 0.5),
            &segs,
            &joins,
            30,
            0.0,
            |_| Some(10.0),
            |_| true,
        );
        assert_eq!(s.extend, vec![(0.0, -0.5), (0.5, 0.0)]);
        assert_eq!((s.cuts[1].kind.as_str(), s.cuts[1].seconds), ("j", 0.5));
        let s = sound(
            &with_audio_join("l", 0.5),
            &segs,
            &joins,
            30,
            0.0,
            |_| Some(10.0),
            |_| true,
        );
        assert_eq!(s.extend, vec![(0.0, 0.5), (-0.5, 0.0)]);
        // 1.5 s asked, only a second of m2 before the cut.
        let s = sound(
            &with_audio_join("j", 1.5),
            &segs,
            &joins,
            30,
            0.0,
            |_| Some(10.0),
            |_| true,
        );
        assert_eq!(s.cuts[1].seconds, 1.0);
        assert_eq!(s.cuts[1].shortened_because, Some(NO_FOOTAGE_BEFORE));
        assert!(!s.is_plain());
    }

    #[test]
    fn a_crossfade_borrows_half_from_each_side_and_skips_splits_and_gaps() {
        let mut segs = two();
        segs.push(piece("m2", 3.0, 4.0, 4.0)); // a split: carries straight on
        let joins = [Join::Cut, Join::Cut, Join::Continuous];
        let s = sound(
            &Edit::default(),
            &segs,
            &joins,
            30,
            0.1,
            |_| Some(10.0),
            |_| true,
        );
        assert_eq!(
            s.cuts.iter().map(|c| c.crossfade).collect::<Vec<_>>(),
            [0.0, 0.1, 0.0]
        );
        assert!((s.extend[0].1 - 0.05).abs() < 1e-4 && (s.extend[1].0 - 0.05).abs() < 1e-4);
        let mut graph = String::new();
        sound_graph(&segs, &s, &[], &mut graph);
        assert!(
            graph.contains("[sa0]concat=n=1:v=0:a=1,asplit=2[rb0][rt0]"),
            "{graph}"
        );
        assert!(
            graph.contains("[sa1][sa2]concat=n=2:v=0:a=1,asplit=2[rh1][rb1]"),
            "{graph}"
        );
        // The first run's last 0.1 s (of 2.05 s) fades out under the
        // second run's first 0.1 s, then it plays in order.
        assert!(
            graph.contains(
                "[rt0]atrim=start=1.950000,asetpts=PTS-STARTPTS,afade=t=out:d=0.100000:curve=qsin[t0]"
            ),
            "{graph}"
        );
        assert!(
            graph.contains(
                "[rh1]atrim=end=0.100000,asetpts=PTS-STARTPTS,afade=t=in:d=0.100000:curve=qsin[h1]"
            ),
            "{graph}"
        );
        assert!(
            graph.contains("[rb1]atrim=start=0.100000,asetpts=PTS-STARTPTS[b1]"),
            "{graph}"
        );
        assert!(
            graph.contains("[t0][h1]amerge=inputs=2,pan=stereo|c0=c0+c2|c1=c1+c3[x1]"),
            "{graph}"
        );
        assert!(
            graph.contains("[b0][x1][b1]concat=n=3:v=0:a=1[acat]"),
            "{graph}"
        );
        assert!(!graph.contains("acrossfade"), "{graph}");
        // No footage before m2 0.0: no crossfade there.
        let segs = vec![piece("m1", 2.0, 4.0, 0.0), piece("m2", 0.0, 2.0, 2.0)];
        let s = sound(
            &Edit::default(),
            &segs,
            &[Join::Cut, Join::Cut],
            30,
            0.1,
            |_| Some(10.0),
            |_| true,
        );
        assert!(s.is_plain());
    }

    #[test]
    fn a_freeze_frames_edges_are_splits_with_no_transition_or_crossfade() {
        // m2 1–2, the frame at 2 held for a second, then m2 2–3.
        let held = TimelineSegment {
            freeze: true,
            ..piece("m2", 2.0, 2.0, 1.0)
        };
        let held = TimelineSegment {
            out_end: 2.0,
            ..held
        };
        let segs = vec![piece("m2", 1.0, 2.0, 0.0), held, piece("m2", 2.0, 3.0, 2.0)];
        // A transition stored at the freeze's moment doesn't play on it, the
        // same as `nearest_cut` (transition, audio-cut) never offers it.
        let mut edit = with_transition("dissolve", 0.5);
        edit.transitions[0].at.time = 2.0;
        let joins: Vec<Join> = picture_joins(&edit, &segs, 30, |_| Some(10.0))
            .into_iter()
            .map(|j| j.join)
            .collect();
        assert_eq!(joins, [Join::Cut, Join::Continuous, Join::Continuous]);
        assert_eq!(crate::main_edits::nearest_cut(&segs, 1.0), None);
        let s = sound(&edit, &segs, &joins, 30, 0.1, |_| Some(10.0), |_| true);
        assert!(s.is_plain(), "{s:?}");
    }

    #[test]
    fn gaps_are_black_and_silence_between_the_pieces() {
        let mut segs = two();
        segs[1].out_start = 3.0;
        segs[1].out_end = 5.0;
        let mut graph = String::new();
        sound_graph(&segs, &Sound::default(), &[], &mut graph);
        picture_graph(
            &segs,
            &[Join::Cut, Join::Cut],
            (320, 180),
            30,
            &[2.0, 2.0],
            &mut graph,
        );
        assert!(
            graph.contains("anullsrc=r=48000:cl=stereo,atrim=duration=1.0000[ga1]"),
            "{graph}"
        );
        assert!(
            graph.contains("[sa0][ga1][sa1]concat=n=3:v=0:a=1[acat]"),
            "{graph}"
        );
        assert!(
            graph.contains("color=c=black:s=320x180:r=30,trim=end_frame=30"),
            "{graph}"
        );
        assert!(
            graph.contains("[sv0][gv1][sv1]concat=n=3:v=1:a=0[vcat]"),
            "{graph}"
        );
    }
}

//! Laid under the holes an edit leaves, so the background never drops out
//! to digital silence, which on earbuds sounds like a fault.
//!
//! Only pauses no louder than the quietest are used, since a room is the
//! floor under everything and a breath, a chair or a word's tail only adds
//! to it. It's cut from the sound the clip plays (its cleaned-up sound when
//! it has one), so it matches.

use std::path::{Path, PathBuf};

use crate::error::Result;
use crate::project::Project;
use crate::tools::Tools;
use crate::util::{command, temp_beside};

/// Changes when the room tone changes, so old files aren't reused.
const RECIPE: u32 = 4;
/// Seconds of room tone to gather, and the least worth using.
const WANT: f64 = 4.0;
const LEAST: f64 = 0.4;
/// Seconds kept clear of each end of a pause, and the shortest used after
/// (one loudness window and a little).
const CLEAR: f64 = 0.05;
const SHORTEST: f64 = 0.5;
const JOIN: f64 = 0.05;
const SILENT: f64 = -90.0;
/// Pauses louder than the quietest by more than this (dB) hold something
/// else: a breath, a chair, a word's tail.
const NEAR: f64 = 6.0;
/// Pauses this close to the speech (dB) hold more than a room (a music
/// bed, a crowd): looped, they'd sound wrong, so there's no room tone.
const UNDER_SPEECH: f64 = 10.0;
/// Seconds a fill fades in and out at the edges of a hole.
pub const EDGE: f64 = 0.015;

/// Each pause is rated at its loudest momentary loudness wholly inside it
/// (`momentary[i]` covers the 0.4 s up to i/10 s), so a breath in it counts.
/// `speech` is in LUFS.
pub fn pick(pauses: &[(f64, f64)], momentary: &[f64], speech: Option<f64>) -> Vec<(f64, f64)> {
    let level = |a: f64, b: f64| {
        let (from, to) = (
            ((a + 0.4) * 10.0).ceil() as usize,
            (b * 10.0).floor() as usize,
        );
        momentary
            .get(from..=to)
            .and_then(|v| v.iter().copied().reduce(f64::max))
    };
    let mut pauses: Vec<((f64, f64), f64)> = pauses
        .iter()
        .map(|(a, b)| (a + CLEAR, b - CLEAR))
        .filter(|(a, b)| b - a >= SHORTEST)
        .filter_map(|(a, b)| level(a, b).map(|l| ((a, b), l)))
        .filter(|(_, l)| *l > SILENT)
        .collect();
    if pauses.is_empty() {
        return Vec::new();
    }
    pauses.sort_by(|x, y| x.1.total_cmp(&y.1));
    let floor = pauses[0].1;
    if speech.is_some_and(|s| s - floor < UNDER_SPEECH) {
        return Vec::new();
    }
    pauses.retain(|(_, l)| l - floor <= NEAR);
    let mut chosen = Vec::new();
    let mut total = 0.0;
    for ((a, b), _) in pauses {
        if total >= WANT {
            break;
        }
        let b = b.min(a + WANT - total + JOIN);
        total += b - a;
        chosen.push((a, b));
    }
    if total < LEAST {
        return Vec::new();
    }
    chosen.sort_by(|x, y| x.0.total_cmp(&y.0));
    chosen
}

/// `source` is the sound the clip plays. None when it has too few pauses
/// with a room in them.
pub fn ensure(
    tools: &Tools,
    project: &Project,
    media_id: &str,
    source: &Path,
    key: &str,
    progress: &dyn Fn(&str),
) -> Result<Option<PathBuf>> {
    let item = project.media(media_id)?;
    let stamp: String = item
        .fingerprint
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(12)
        .collect();
    let target = project
        .dir
        .join("cache")
        .join("room")
        .join(format!("{media_id}-{stamp}-{key}-v{RECIPE}.wav"));
    if target.is_file() {
        return Ok(Some(target));
    }
    let transcript = project.transcript(media_id)?;
    let pauses = match project.silences(media_id)? {
        Some(pauses) => pauses,
        // Not saved from here: that also moves words, which a render reads.
        None if transcript.is_some() => {
            crate::analyze::detect_silences(tools, &project.media_path(item), item.info.duration)?
        }
        None => return Ok(None),
    };
    let stem = source
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let measured = crate::sound_report::measure(
        tools,
        source,
        &project
            .dir
            .join("cache")
            .join("sound")
            .join(format!("room-{stem}.json")),
        false,
    )?;
    let speech =
        transcript.and_then(|t| crate::sound_report::speech_and_pauses(&measured, &t.words).0);
    let parts = pick(&pauses, &measured.momentary, speech);
    if parts.is_empty() {
        return Ok(None);
    }
    progress(&format!("Gathering the room tone of {} ...", item.path));
    if let Some(dir) = target.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let partial = temp_beside(&target, "wav");
    let mut cmd = command(tools.ffmpeg()?);
    cmd.args(["-y", "-hide_banner", "-v", "error", "-nostdin", "-i"])
        .arg(source)
        .args([
            "-filter_complex",
            &graph(&parts),
            "-map",
            "[room]",
            "-c:a",
            "pcm_s16le",
        ])
        .arg(&partial);
    let run = crate::util::run(&mut cmd, "ffmpeg (room tone)");
    if let Err(e) = run {
        let _ = std::fs::remove_file(&partial);
        return Err(e);
    }
    std::fs::rename(&partial, &target)?;
    Ok(Some(target))
}

/// Faded at both ends so it loops without a click.
fn graph(parts: &[(f64, f64)]) -> String {
    let n = parts.len();
    let outs: String = (0..n).map(|k| format!("[s{k}]")).collect();
    let mut g = format!(
        "[0:a:0]aformat=sample_fmts=fltp:sample_rates=48000:channel_layouts=stereo,asplit={n}{outs};\n"
    );
    for (k, (a, b)) in parts.iter().enumerate() {
        g.push_str(&format!(
            "[s{k}]atrim=start={a:.4}:end={b:.4},asetpts=PTS-STARTPTS[p{k}];\n"
        ));
    }
    let mut last = "p0".to_string();
    for k in 1..n {
        g.push_str(&format!(
            "[{last}][p{k}]acrossfade=d={JOIN}:c1=qsin:c2=qsin[j{k}];\n"
        ));
        last = format!("j{k}");
    }
    let len: f64 = parts.iter().map(|(a, b)| b - a).sum::<f64>() - JOIN * (n - 1) as f64;
    g.push_str(&format!(
        "[{last}]afade=t=in:d={EDGE},afade=t=out:st={:.4}:d={EDGE}[room]",
        (len - EDGE).max(0.0)
    ));
    g
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn room_tone_comes_from_the_quietest_pauses() {
        // Pauses at 1–3 s and 6–8 s (a room at -50), and 4–5.5 s with a
        // breath at -30 in it.
        let pauses = [(1.0, 3.0), (4.0, 5.5), (6.0, 8.0)];
        let mut momentary = vec![-20.0; 90];
        for (from, to, l) in [(14, 31, -50.0), (44, 56, -50.0), (64, 81, -50.0)] {
            momentary[from..to].fill(l);
        }
        momentary[50] = -30.0;
        let parts = pick(&pauses, &momentary, Some(-20.0));
        assert_eq!(parts, vec![(1.05, 2.95), (6.05, 7.95)]);
        assert!(pick(&pauses, &[-120.0; 90], None).is_empty());
        assert!(pick(&pauses, &momentary, Some(-42.0)).is_empty());
        assert!(pick(&[(1.0, 1.4)], &momentary, None).is_empty());
    }

    #[test]
    fn the_pieces_crossfade_and_the_ends_fade_so_it_loops() {
        let g = graph(&[(1.0, 2.0), (3.0, 4.5)]);
        assert!(g.contains("asplit=2[s0][s1]"));
        assert!(g.contains("[p0][p1]acrossfade=d=0.05:c1=qsin:c2=qsin[j1]"));
        // 2.5 s of pieces less one crossfade: the fade out ends at 2.45 s.
        assert!(
            g.ends_with("[j1]afade=t=in:d=0.015,afade=t=out:st=2.4350:d=0.015[room]"),
            "{g}"
        );
    }
}

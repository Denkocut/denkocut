// SPDX-License-Identifier: AGPL-3.0-only
//! For agents, which can't hear the sound. Each file is measured once (one
//! FFmpeg pass) and kept in `cache/sound/`.

use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::model::{MediaKind, VoiceClean, Word};
use crate::project::Project;
use crate::tools::Tools;
use crate::util::{command, round3, write_json};

/// Changes when what's measured changes, so old measurements aren't reused.
const VERSION: u32 = 1;
/// A true peak at or above this may mean clipped words.
const CLIP_DBTP: f64 = -0.5;
/// Two channels this far apart in level, or less alike than this, are
/// likely two different mics.
const CHANNELS_APART_DB: f64 = 4.0;
const CHANNELS_ALIKE: f64 = 0.5;
/// Pauses this long or longer are measured as the room.
const PAUSE: f64 = 0.6;
/// FFmpeg's own floor for loudness with nothing to measure (LUFS).
const SILENCE_LUFS: f64 = -120.7;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct Loudness {
    pub integrated: Option<f64>,
    /// Momentary loudness every 0.1 s.
    pub momentary: Vec<f64>,
    #[serde(default)]
    pub true_peak: Option<f64>,
    /// Two channels: (left dB, right dB, how alike, -1 to 1).
    #[serde(default)]
    pub channels: Option<(f64, f64, f64)>,
}

pub(crate) fn measure(tools: &Tools, file: &Path, cache: &Path, stereo: bool) -> Result<Loudness> {
    if let Some(found) = fs::read(cache)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
    {
        return Ok(found);
    }
    // Each channel's level, and the level of their difference, which says
    // how alike they are.
    let graph = if stereo {
        "[0:a:0]asplit=2[m][c];[m]ebur128=peak=true:framelog=info[o];\
         [c]pan=3c|c0=c0|c1=c1|c2=c0-c1,astats=measure_overall=none:measure_perchannel=RMS_level,anullsink"
    } else {
        "[0:a:0]ebur128=peak=true:framelog=info[o]"
    };
    let mut cmd = command(tools.ffmpeg()?);
    cmd.args(["-hide_banner", "-nostats", "-nostdin", "-i"])
        .arg(file)
        .args(["-filter_complex", graph, "-map", "[o]", "-f", "null", "-"]);
    let out = crate::util::run(&mut cmd, "ffmpeg (sound)")?;
    let found = parse_loudness(&String::from_utf8_lossy(&out.stderr));
    if let Some(dir) = cache.parent() {
        fs::create_dir_all(dir)?;
    }
    write_json(cache, &found)?;
    Ok(found)
}

pub(crate) fn parse_loudness(log: &str) -> Loudness {
    use crate::check::number_after;
    let mut momentary = Vec::new();
    let mut rms = Vec::new();
    for line in log.lines() {
        if line.contains("Parsed_ebur128") && line.contains(" t: ") {
            if let (Some(t), Some(m)) = (number_after(line, " t:"), number_after(line, " M:")) {
                // FFmpeg 9 prints digital silence as nan.
                let m = if m.is_finite() { m } else { SILENCE_LUFS };
                // momentary[i] is at i/10 s: a slot FFmpeg skipped takes the value before.
                let slot = (t * 10.0).round() as usize;
                while momentary.len() < slot {
                    momentary.push(*momentary.last().unwrap_or(&m));
                }
                if momentary.len() == slot {
                    momentary.push(m);
                }
            }
        } else if line.contains("Parsed_astats") && line.contains("RMS level dB:") {
            if let Some(db) = number_after(line, "RMS level dB:") {
                rms.push(db.max(-120.0));
            }
        }
    }
    let facts = crate::check::parse_log(log);
    let channels = match rms[..] {
        [l, r, d] => {
            let p = |db: f64| 10f64.powf(db / 10.0);
            let (pl, pr, pd) = (p(l), p(r), p(d));
            let alike = if pl * pr > 0.0 {
                ((pl + pr - pd) / (2.0 * (pl * pr).sqrt())).clamp(-1.0, 1.0)
            } else {
                0.0
            };
            Some((round3(l), round3(r), round3(alike)))
        }
        _ => None,
    };
    Loudness {
        integrated: facts.lufs,
        momentary,
        true_peak: facts.peak,
        channels,
    }
}

/// Typical loudness while words play and in pauses of `PAUSE` or more
/// (medians of momentary loudness, LUFS); none without words.
pub(crate) fn speech_and_pauses(loud: &Loudness, words: &[Word]) -> (Option<f64>, Option<f64>) {
    if words.len() < 2 {
        return (None, None);
    }
    let at = |t: f64| loud.momentary.get((t * 10.0).round() as usize).copied();
    let median = |mut v: Vec<f64>| {
        v.sort_by(f64::total_cmp);
        (!v.is_empty()).then(|| round3(v[v.len() / 2]))
    };
    let speaking = words
        .iter()
        .filter_map(|w| at((w.start + w.end) / 2.0))
        .collect();
    let quiet = words
        .windows(2)
        .filter(|w| w[1].start - w[0].end >= PAUSE)
        .filter_map(|w| at((w[0].end + w[1].start) / 2.0))
        .collect();
    (median(speaking), median(quiet))
}

#[derive(Debug, Clone, Serialize)]
pub struct Measured {
    /// Typical loudness while words play, and in pauses of 0.6 s or more
    /// (momentary LUFS); null without a transcript.
    pub speech_lufs: Option<f64>,
    pub room_lufs: Option<f64>,
    /// How far the voice stands above the room (dB).
    pub voice_over_room_db: Option<f64>,
    /// Integrated loudness of the whole clip (LUFS).
    pub loudness_lufs: Option<f64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Channels {
    /// Average level of each (dBFS).
    pub left_db: f64,
    pub right_db: f64,
    /// How alike they are: 1 the same sound, near 0 unrelated sounds.
    pub alike: f64,
    /// They're likely two different mics (or one is silent): choosing one
    /// may sound better than both.
    pub differ: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ClipSound {
    pub media: String,
    pub path: String,
    #[serde(flatten)]
    pub recorded: Measured,
    pub true_peak_dbtp: Option<f64>,
    /// Its true peak is at or above -0.5 dBTP: words may be clipped.
    pub may_clip: bool,
    pub channels: Option<u32>,
    /// Null for one channel.
    pub stereo: Option<Channels>,
    /// Its cleanup, and what the cleaned sound measures (null until it's
    /// made, by `voice` or a render).
    pub voice: Option<VoiceClean>,
    pub cleaned: Option<Measured>,
}

fn measured(loud: &Loudness, words: &[Word]) -> Measured {
    let (speech, room) = speech_and_pauses(loud, words);
    Measured {
        speech_lufs: speech,
        room_lufs: room,
        voice_over_room_db: speech.zip(room).map(|(s, r)| round3(s - r)),
        loudness_lufs: loud.integrated.map(round3),
    }
}

pub fn report(
    tools: &Tools,
    project: &Project,
    only: Option<&str>,
    say: &dyn Fn(&str),
) -> Result<Vec<ClipSound>> {
    let edit = project.edit()?;
    let ids: Vec<String> = match only {
        Some(id) => vec![project.media(id)?.id.clone()],
        None => project.file.media.iter().map(|m| m.id.clone()).collect(),
    };
    let cache = project.dir.join("cache").join("sound");
    let mut out = Vec::new();
    for id in ids {
        let item = project.media(&id)?;
        if item.kind == MediaKind::Image || !item.info.has_audio {
            if only.is_some() {
                return Err(crate::error::invalid(format!(
                    "{id} has no sound to measure"
                )));
            }
            continue;
        }
        let stamp: String = item
            .fingerprint
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .take(12)
            .collect();
        let stereo = item.info.channels.unwrap_or(1) >= 2;
        say(&format!("Measuring the sound of {} ...", item.path));
        let loud = measure(
            tools,
            &project.media_path(item),
            &cache.join(format!("{id}-{stamp}-v{VERSION}.json")),
            stereo,
        )?;
        let words = project
            .transcript(&id)?
            .map(|t| t.words)
            .unwrap_or_default();
        let voice = crate::voice::clean_of(&edit, &id).cloned();
        let cleaned = match crate::voice::treatment(&edit, &id).filter(|t| t.clean.is_some()) {
            Some(t) => {
                let file = crate::voice::clean_path(project, item, &t);
                if file.is_file() {
                    let name = file
                        .file_stem()
                        .map(|s| s.to_string_lossy().to_string())
                        .unwrap_or_default();
                    let loud = measure(
                        tools,
                        &file,
                        &cache.join(format!("{name}-v{VERSION}.json")),
                        false,
                    )?;
                    Some(measured(&loud, &words))
                } else {
                    None
                }
            }
            None => None,
        };
        out.push(ClipSound {
            media: id.clone(),
            path: item.path.clone(),
            recorded: measured(&loud, &words),
            true_peak_dbtp: loud.true_peak.map(round3),
            may_clip: loud.true_peak.is_some_and(|p| p >= CLIP_DBTP),
            channels: item.info.channels,
            stereo: loud.channels.map(|(l, r, alike)| Channels {
                left_db: l,
                right_db: r,
                alike,
                differ: (l - r).abs() > CHANNELS_APART_DB || alike < CHANNELS_ALIKE,
            }),
            voice,
            cleaned,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(start: f64, end: f64) -> Word {
        Word {
            id: "m1.w0".into(),
            start,
            end,
            text: "w".into(),
        }
    }

    #[test]
    fn reads_loudness_peak_and_how_alike_two_channels_are() {
        let log = "[Parsed_ebur128_1 @ 0x1] t: 0.1 TARGET:-23 LUFS M: -20.0 S:-120.7 I: -20.0 LUFS LRA: 0.0 LU\n\
[Parsed_ebur128_1 @ 0x1] t: 0.2 TARGET:-23 LUFS M: -38.0 S:-120.7 I: -20.0 LUFS LRA: 0.0 LU\n\
[Parsed_astats_3 @ 0x2] Channel: 1\n\
[Parsed_astats_3 @ 0x2] RMS level dB: -20.000000\n\
[Parsed_astats_3 @ 0x2] Channel: 2\n\
[Parsed_astats_3 @ 0x2] RMS level dB: -20.000000\n\
[Parsed_astats_3 @ 0x2] Channel: 3\n\
[Parsed_astats_3 @ 0x2] RMS level dB: -inf\n\
[Parsed_ebur128_1 @ 0x1] Summary:\n\n  Integrated loudness:\n    I:         -16.5 LUFS\n\n  True peak:\n    Peak:        -0.2 dBFS\n";
        let loud = parse_loudness(log);
        assert_eq!(loud.integrated, Some(-16.5));
        assert_eq!(loud.true_peak, Some(-0.2));
        assert_eq!(loud.momentary, vec![-20.0, -20.0, -38.0]);
        // No difference between them: the same sound on both.
        assert_eq!(loud.channels, Some((-20.0, -20.0, 1.0)));
        // A difference as loud as each: unrelated sounds.
        let apart = parse_loudness(&log.replace("-inf", "-16.989700"));
        assert_eq!(apart.channels.map(|c| c.2), Some(0.0));
    }

    #[test]
    fn digital_silence_is_the_quietest_room_not_a_missing_one() {
        let log = "[Parsed_ebur128_0 @ 0x1] t: 0.1 TARGET:-23 LUFS M: -20.0 S:-120.7 I: -20.0 LUFS LRA: 0.0 LU\n\
[Parsed_ebur128_0 @ 0x1] t: 0.2 TARGET:-23 LUFS M:   nan S:-120.7 I: -20.0 LUFS LRA: 0.0 LU\n\
[Parsed_ebur128_0 @ 0x1] t: 0.3 TARGET:-23 LUFS M:  -inf S:-120.7 I: -20.0 LUFS LRA: 0.0 LU\n";
        let loud = parse_loudness(log);
        assert_eq!(
            loud.momentary,
            vec![-20.0, -20.0, SILENCE_LUFS, SILENCE_LUFS]
        );
    }

    #[test]
    fn the_voice_and_the_room_are_measured_apart() {
        let loud = Loudness {
            integrated: Some(-18.0),
            momentary: [vec![-20.0; 3], vec![-50.0; 7], vec![-20.0; 3]].concat(),
            ..Loudness::default()
        };
        let m = measured(&loud, &[word(0.0, 0.2), word(1.0, 1.2)]);
        assert_eq!((m.speech_lufs, m.room_lufs), (Some(-20.0), Some(-50.0)));
        assert_eq!(m.voice_over_room_db, Some(30.0));
        assert_eq!(measured(&loud, &[]).voice_over_room_db, None);
    }
}

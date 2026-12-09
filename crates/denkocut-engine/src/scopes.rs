// SPDX-License-Identifier: AGPL-3.0-only
//! Scopes: a waveform, an RGB parade and a vectorscope of one frame, as
//! pictures FFmpeg draws, and the numbers behind them, measured here from a
//! small RGB copy of the same frame, so agents can grade from numbers.
//!
//! Pictures and numbers are cached in `.denkocut/cache/scopes/`, named by
//! the frame (its file's fingerprint and moment), its grade, the kind and
//! the width, so asking again costs nothing.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::error::{failed, invalid, not_found, Result};
use crate::model::{Edit, Side};
use crate::piece::{piece_effects, source_at_offset};
use crate::project::Project;
use crate::render;
use crate::timeline_ops::piece_at;
use crate::tools::Tools;
use crate::util::{clock, command, run, temp_beside, write_json};

/// The share of pixels that must look like skin before a skin hue is given.
const SKIN_MIN_SHARE: f64 = 0.01;

/// The small copy measured for the numbers. Its shape doesn't matter: every
/// number is a share or a mean over pixels.
const SAMPLE: (u32, u32) = (256, 144);

/// Changes when the pictures or numbers are drawn differently, so old
/// cached ones aren't reused.
const RECIPE: &str = "scopes-3";

/// A scope picture.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, clap::ValueEnum, Deserialize, JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
#[schemars(inline)]
pub enum ScopeKind {
    Waveform,
    Parade,
    Vectorscope,
}

impl ScopeKind {
    pub const ALL: [ScopeKind; 3] = [
        ScopeKind::Waveform,
        ScopeKind::Parade,
        ScopeKind::Vectorscope,
    ];

    fn name(self) -> &'static str {
        match self {
            ScopeKind::Waveform => "waveform",
            ScopeKind::Parade => "parade",
            ScopeKind::Vectorscope => "vectorscope",
        }
    }
}

/// One frame to look at: a moment of a clip's footage, and the FFmpeg
/// filters that grade it (None: as shot).
#[derive(Debug, Clone)]
pub struct Shot {
    pub media_id: String,
    pub file: PathBuf,
    pub fingerprint: String,
    /// Seconds into the file.
    pub time: f64,
    pub still: bool,
    pub grade: Option<String>,
    /// The `scale` filter that reads the file's picture as stored and
    /// gives Rec. 709 video range (`MediaInfo::to_rec709`), as the export
    /// reads it.
    pub to709: String,
    /// The main face there, as fractions of the picture, when `faces` has
    /// looked at this clip: skin and the face's numbers come from it.
    pub face: Option<crate::faces::Face>,
}

/// From a frame as read (`Shot::to709`) and graded, to RGB as Rec. 709.
const TO_RGB: &str = "scale=in_color_matrix=bt709:in_range=tv,format=rgb24";

#[derive(Debug, Clone, Serialize)]
pub struct ScopesReport {
    /// The frame measured: its clip and the moment of its footage.
    pub media_id: String,
    pub time: f64,
    pub images: BTreeMap<&'static str, String>,
    pub stats: Stats,
}

pub fn scopes(
    tools: &Tools,
    project: &Project,
    shot: &Shot,
    kinds: &[ScopeKind],
    width: u32,
) -> Result<ScopesReport> {
    if !(128..=2048).contains(&width) {
        return Err(invalid("--width must be from 128 to 2048 pixels"));
    }
    let dir = project.dir.join("cache").join("scopes");
    let key = cache_key(shot);
    let image = |k: ScopeKind| dir.join(format!("{key}-{}-{width}.png", k.name()));
    let stats_path = dir.join(format!("{key}.json"));
    let mut kinds = kinds.to_vec();
    kinds.sort();
    kinds.dedup();
    let missing: Vec<ScopeKind> = kinds
        .iter()
        .copied()
        .filter(|&k| !image(k).is_file())
        .collect();
    let cached: Option<Stats> = fs::read_to_string(&stats_path)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok());
    let stats = match cached {
        Some(stats) if missing.is_empty() => stats,
        _ => {
            fs::create_dir_all(&dir)?;
            let outputs: Vec<(ScopeKind, PathBuf)> =
                missing.iter().map(|&k| (k, image(k))).collect();
            let rgb = draw(tools, shot, &outputs, width)?;
            let stats = measure(&rgb, SAMPLE.0 as usize, &[shot.face])
                .ok_or_else(|| failed("FFmpeg gave no picture to measure"))?
                .stats();
            write_json(&stats_path, &stats)?;
            stats
        }
    };
    Ok(ScopesReport {
        media_id: shot.media_id.clone(),
        time: shot.time,
        images: kinds
            .iter()
            .map(|&k| (k.name(), image(k).display().to_string()))
            .collect(),
        stats,
    })
}

/// The main video's frame at a moment of the finished video: the footage
/// of the piece playing there (a freeze shows its held frame, a reversed
/// piece its footage backwards), with the piece's grade when `graded`.
pub fn shot_at(project: &Project, edit: &Edit, at: f64, graded: bool) -> Result<Shot> {
    let segs = render::segments(project, edit);
    let s = &segs[piece_at(&segs, at)?];
    let time = if s.freeze {
        s.src_start
    } else {
        let reverse = piece_effects(edit, s).playback.reverse;
        source_at_offset(s, at - s.out_start, reverse)
    };
    let blanked = crate::edit::sides_off(edit, Side::Picture, &s.media_id)
        .iter()
        .any(|&(a, b)| time >= a && time < b);
    if blanked {
        return Err(not_found(format!(
            "the picture is blanked at {}",
            clock(at)
        )));
    }
    shot_of(project, edit, &s.media_id, time, graded)
}

pub fn shot_of(
    project: &Project,
    edit: &Edit,
    media_id: &str,
    time: f64,
    graded: bool,
) -> Result<Shot> {
    let item = project.media(media_id)?;
    if !item.info.has_video {
        return Err(invalid(format!("{media_id} has no picture")));
    }
    let still = item.info.is_still_image;
    if !still && !(0.0..=item.info.duration).contains(&time) {
        return Err(invalid(format!(
            "--time must be within {media_id}'s footage (0 to {:.3} s)",
            item.info.duration
        )));
    }
    let file = project.media_path(item);
    if !file.is_file() {
        return Err(not_found(format!(
            "{media_id}'s file is missing: {}",
            file.display()
        )));
    }
    // The last frame starts a frame before the end.
    let frame = 1.0 / item.info.fps.filter(|f| *f > 0.0).unwrap_or(30.0);
    Ok(Shot {
        media_id: media_id.to_string(),
        file,
        fingerprint: item.fingerprint.clone(),
        time: if still {
            0.0
        } else {
            time.min((item.info.duration - frame).max(0.0))
        },
        still,
        grade: if graded {
            crate::lut::frame_filters(project, edit, media_id, time)?
        } else {
            None
        },
        to709: item.info.to_rec709(),
        face: crate::faces::cached(project, media_id)
            .and_then(|f| f.main_face(time - 0.5, time + 0.5)),
    })
}

pub(crate) fn measure_shots(tools: &Tools, shots: &[Shot]) -> Result<Measure> {
    let faces: Vec<_> = shots.iter().map(|s| s.face).collect();
    measure(
        &sample_shots(tools, shots)?,
        SAMPLE.0 as usize * shots.len().max(1),
        &faces,
    )
    .ok_or_else(|| failed("FFmpeg gave no picture to measure"))
}

/// Small copies of several frames, graded, side by side in one picture of
/// packed 8-bit RGB (one FFmpeg run, nothing written).
pub(crate) fn sample_shots(tools: &Tools, shots: &[Shot]) -> Result<Vec<u8>> {
    let ffmpeg = tools.ffmpeg()?;
    let (sw, sh) = SAMPLE;
    let mut cmd = command(ffmpeg);
    cmd.args(["-hide_banner", "-loglevel", "error", "-nostdin"]);
    let mut graph = String::new();
    for (i, shot) in shots.iter().enumerate() {
        if !shot.still {
            cmd.args(["-ss", &format!("{:.3}", shot.time)]);
        }
        cmd.arg("-i").arg(&shot.file);
        // Each frame's vignette gets its own pad labels (lut.rs `grade_filters`).
        let grade = shot
            .grade
            .as_deref()
            .map(|g| format!("{},", g.replace("[vg", &format!("[vg{i}_"))))
            .unwrap_or_default();
        graph.push_str(&format!(
            "[{i}:v]{},{grade}{TO_RGB},scale={sw}:{sh}:flags=area,format=rgb24[f{i}];",
            shot.to709
        ));
    }
    let n = shots.len();
    let labels: String = (0..n).map(|i| format!("[f{i}]")).collect();
    if n > 1 {
        graph.push_str(&format!("{labels}hstack=inputs={n}[all]"));
    } else {
        graph.push_str(&format!("{labels}null[all]"));
    }
    cmd.args(["-filter_complex", &graph]).args([
        "-map",
        "[all]",
        "-frames:v",
        "1",
        "-f",
        "rawvideo",
        "pipe:1",
    ]);
    let out = run(&mut cmd, "ffmpeg (measure)")?;
    if n == 0 || out.stdout.len() != (sw * sh * 3) as usize * n {
        return Err(failed("FFmpeg found no frames to measure"));
    }
    Ok(out.stdout)
}

/// A check before export: clips left as Rec. 709 that look like log
/// footage (no black, no white, little colour), which play grey and flat
/// until their colour space is set. Each is measured once, as shot, in the
/// middle of its first piece (the numbers are cached like `scopes`').
pub fn log_check(
    tools: &Tools,
    project: &Project,
    edit: &Edit,
    segs: &[crate::model::TimelineSegment],
) -> crate::check::CheckItem {
    let mut flat: Vec<String> = Vec::new();
    let mut seen: Vec<&str> = Vec::new();
    for s in segs.iter().filter(|s| !s.freeze) {
        if seen.contains(&s.media_id.as_str()) {
            continue;
        }
        seen.push(&s.media_id);
        let Ok(item) = project.media(&s.media_id) else {
            continue;
        };
        if !item.info.has_video || item.info.is_still_image || item.info.hdr().is_some() {
            continue;
        }
        let mid = (s.src_start + s.src_end) / 2.0;
        let g = crate::grade::grade_at(edit, &s.media_id, mid);
        if g.color_space != "rec709" || (g.lut.is_some() && g.lut_input == "camera") {
            continue;
        }
        let measured = shot_of(project, edit, &s.media_id, mid, false)
            .and_then(|shot| scopes(tools, project, &shot, &[], 256));
        if let Ok(r) = measured {
            let st = &r.stats;
            if st.luma.p1 >= 4.0 && st.luma.p99 <= 78.0 && st.saturation.mean < 10.0 {
                flat.push(format!(
                    "{} (darkest {:.0}, brightest {:.0})",
                    item.path, st.luma.p1, st.luma.p99
                ));
            }
        }
    }
    crate::check::CheckItem {
        name: "color_space".into(),
        passed: flat.is_empty(),
        severity: "warning".into(),
        detail: if flat.is_empty() {
            "no clip looks like log footage left as recorded".into()
        } else {
            format!(
                "Grey and flat, like log footage left as recorded: {}. If a camera recorded it in log, set its colour space (grade --media <id> --color-space ...).",
                flat.join(", ")
            )
        },
    }
}

fn cache_key(shot: &Shot) -> String {
    let mut h = Sha256::new();
    h.update(format!(
        "{RECIPE}\n{}\n{:.3}\n{}\n{}\n{:?}",
        shot.fingerprint,
        if shot.still { 0.0 } else { shot.time },
        shot.grade.as_deref().unwrap_or(""),
        shot.to709,
        shot.face.map(|f| [f.x, f.y, f.w, f.h])
    ));
    h.finalize()
        .iter()
        .take(8)
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn scope_filter(kind: ScopeKind, width: u32) -> String {
    // Luma and chroma are read as Rec. 709, as HD footage is.
    let yuv = "out_color_matrix=bt709,format=yuv444p";
    match kind {
        ScopeKind::Waveform => format!(
            "scale={width}:-2:{yuv},waveform=graticule=green:scale=ire:flags=numbers:intensity=0.1"
        ),
        // Three channels side by side, each a third of the width. The
        // graticule is drawn for video levels (16 to 235), so the channels
        // are put there first: full red sits on 100, none on 0.
        ScopeKind::Parade => format!(
            "scale={}:-2,format=gbrp,lutrgb=r=16+val*219/255:g=16+val*219/255:b=16+val*219/255,\
             waveform=display=parade:components=7:graticule=green:scale=ire:flags=numbers:intensity=0.1",
            (width / 3).max(2)
        ),
        ScopeKind::Vectorscope => {
            // FFmpeg's vectorscope has no skin line: draw it from the
            // centre of its 256 × 256 plane outwards, in a skin colour.
            let t = skin_line().to_radians();
            let (s, c) = (t.sin(), t.cos());
            let on = format!(
                "lt(abs((X-127.5)*{s:.6}+(Y-127.5)*{c:.6}),0.7)*gt((X-127.5)*{c:.6}-(Y-127.5)*{s:.6},6)"
            );
            format!(
                "scale=512:-2:{yuv},vectorscope=mode=color3:graticule=green:intensity=0.05:flags=name,format=rgb24,\
                 geq=r='if({on},255,r(X,Y))':g='if({on},170,g(X,Y))':b='if({on},110,b(X,Y))',\
                 scale={width}:{width}"
            )
        }
    }
}

/// Run FFmpeg once on the frame: write each picture in `outputs` (through a
/// temporary name, so a half-written one is never reused) and return the
/// small RGB copy.
fn draw(
    tools: &Tools,
    shot: &Shot,
    outputs: &[(ScopeKind, PathBuf)],
    width: u32,
) -> Result<Vec<u8>> {
    let ffmpeg = tools.ffmpeg()?;
    let (sw, sh) = SAMPLE;
    let grade = shot
        .grade
        .as_deref()
        .map(|g| format!("{g},"))
        .unwrap_or_default();
    let mut graph =
        format!(
        "[0:v]{},{grade}{TO_RGB},split={}[s]{};[s]scale={sw}:{sh}:flags=area,format=rgb24[stats]",
        shot.to709,
        outputs.len() + 1,
        (0..outputs.len()).map(|i| format!("[i{i}]")).collect::<String>()
    );
    for (i, (kind, _)) in outputs.iter().enumerate() {
        graph.push_str(&format!(
            ";[i{i}]{},format=rgb24[o{i}]",
            scope_filter(*kind, width)
        ));
    }
    let temps: Vec<PathBuf> = outputs
        .iter()
        .map(|(_, p)| temp_beside(p, "part"))
        .collect();
    let mut cmd = command(ffmpeg);
    cmd.args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y"]);
    if !shot.still {
        cmd.args(["-ss", &format!("{:.3}", shot.time)]);
    }
    cmd.arg("-i")
        .arg(&shot.file)
        .args(["-filter_complex", &graph]);
    for (i, temp) in temps.iter().enumerate() {
        cmd.args(["-map", &format!("[o{i}]"), "-frames:v", "1"])
            .args(["-f", "image2", "-c:v", "png", "-update", "1"])
            .arg(temp);
    }
    cmd.args([
        "-map",
        "[stats]",
        "-frames:v",
        "1",
        "-f",
        "rawvideo",
        "pipe:1",
    ]);
    let result = run(&mut cmd, "ffmpeg (scopes)");
    let out = match result {
        Ok(out) => out,
        Err(e) => {
            remove_all(&temps);
            return Err(e);
        }
    };
    if out.stdout.len() != (sw * sh * 3) as usize {
        remove_all(&temps);
        return Err(failed(format!(
            "FFmpeg found no frame at {:.3} s of {}",
            shot.time, shot.media_id
        )));
    }
    for ((_, path), temp) in outputs.iter().zip(&temps) {
        if let Err(e) = fs::rename(temp, path) {
            remove_all(&temps);
            return Err(e.into());
        }
    }
    Ok(out.stdout)
}

fn remove_all(paths: &[PathBuf]) {
    for p in paths {
        let _ = fs::remove_file(p);
    }
}

/// Everything measured on one frame. `stats()` is the public part; `match`
/// also uses the spread, colourfulness, the near-neutral balance and the face.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Measure {
    /// Luma (Rec. 709 weights), 0 to 100.
    pub luma_min: f64,
    pub luma_max: f64,
    pub luma_mean: f64,
    /// Standard deviation of luma: how contrasty the frame is.
    pub luma_sd: f64,
    /// Luma at the 1st, 5th, 50th, 95th and 99th percentiles.
    pub luma_pct: [f64; 5],
    /// Mean of each channel, 0 to 100.
    pub r: f64,
    pub g: f64,
    pub b: f64,
    /// Share of pixels crushed to black (every channel at 2 or less of 255)
    /// and blown (any channel at 253 or more), in percent.
    pub shadows_pct: f64,
    pub highlights_pct: f64,
    /// Share of pixels with each channel (red, green, blue) at 2 or less,
    /// and at 253 or more.
    pub channel_low: [f64; 3],
    pub channel_high: [f64; 3],
    /// Share of pixels within half a percent of the brightest luma: a big
    /// share is a flat, clipped area, even after it was darkened.
    pub flat_top_pct: f64,
    /// How spread out the colours are on the vectorscope around the
    /// frame's own mean colour (so a colour cast doesn't count), 0 to about
    /// 60: the standard deviation of U and V together.
    pub colourfulness: f64,
    /// Saturation (the strongest channel minus the weakest, 0 to 100): mean
    /// and 90th percentile.
    pub chroma_mean: f64,
    pub chroma_p90: f64,
    /// Share of colourful pixels by hue, in 30° slices from red (0°).
    pub hue_pct: [f64; 12],
    /// The mean colour of near-neutral pixels (the things that should be
    /// grey: walls, shirts, paper) in the shadows, midtones and highlights,
    /// and over all of them; None where too few.
    pub neutral: [Option<[f64; 3]>; 3],
    pub neutral_all: Option<[f64; 3]>,
    /// Skin: from the face when one is known, else from the whole frame.
    pub skin: Option<Skin>,
    pub face: Option<FaceMeasure>,
}

impl Measure {
    pub fn skin_deg(&self) -> Option<f64> {
        self.skin.map(|s| s.deg)
    }
}

/// Skin's hue on the Rec. 709 vectorscope.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Skin {
    /// Circular mean, and the middle half (25th and 75th percentiles).
    pub deg: f64,
    pub p25: f64,
    pub p75: f64,
    /// Share of the pixels looked at (the face's, or the frame's).
    pub share: f64,
    pub from_face: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct FaceMeasure {
    /// Luma at the 10th, 50th and 90th percentiles.
    pub luma: [f64; 3],
    pub chroma: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Stats {
    pub luma: LumaStats,
    pub rgb_balance: RgbBalance,
    pub clipped: Clipped,
    /// The mean hue of skin on the Rec. 709 vectorscope (`skin` has more).
    pub skin_line_deg: Option<f64>,
    pub skin: Option<SkinStats>,
    pub face: Option<FaceStats>,
    pub saturation: Saturation,
    /// Share of colourful pixels by hue, in 30° slices from red (0°):
    /// reds, oranges, yellows, yellow-greens, greens, ... magentas.
    pub hue_pct: [f64; 12],
    /// Balance of near-neutral pixels by tonal band (None where too few):
    /// equal channels mean that band is neutral.
    pub neutral_balance: NeutralBalance,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LumaStats {
    pub min: f64,
    pub max: f64,
    pub mean: f64,
    pub p1: f64,
    pub p5: f64,
    pub p50: f64,
    pub p95: f64,
    pub p99: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RgbBalance {
    pub r: f64,
    pub g: f64,
    pub b: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Clipped {
    pub shadows_pct: f64,
    pub highlights_pct: f64,
    /// Each channel's share at the bottom (2 or less of 255) and the top
    /// (253 or more): one crushed channel shows here before `shadows_pct`.
    pub channels: ChannelClips,
    pub flat_top_pct: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChannelClips {
    pub r: LowHigh,
    pub g: LowHigh,
    pub b: LowHigh,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LowHigh {
    pub low_pct: f64,
    pub high_pct: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SkinStats {
    /// Circular mean of skin's hue, and its middle half.
    pub hue_deg: f64,
    pub p25_deg: f64,
    pub p75_deg: f64,
    /// Where the skin line is on this vectorscope.
    pub line_deg: f64,
    /// Skin's hue minus the line's: positive is yellower, negative redder.
    pub off_line_deg: f64,
    /// Share of the pixels looked at that are skin.
    pub share_pct: f64,
    /// "face" (inside the face `faces` found) or "frame".
    pub from: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FaceStats {
    pub luma_p10: f64,
    pub luma_p50: f64,
    pub luma_p90: f64,
    pub saturation: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Saturation {
    pub mean: f64,
    pub p90: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NeutralBalance {
    pub shadows: Option<RgbBalance>,
    pub midtones: Option<RgbBalance>,
    pub highlights: Option<RgbBalance>,
}

fn round1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0 + 0.0
}

fn balance(c: [f64; 3]) -> RgbBalance {
    RgbBalance {
        r: round1(c[0]),
        g: round1(c[1]),
        b: round1(c[2]),
    }
}

impl Measure {
    /// The reported numbers, to a tenth.
    pub fn stats(&self) -> Stats {
        let lh = |k: usize| LowHigh {
            low_pct: round1(self.channel_low[k]),
            high_pct: round1(self.channel_high[k]),
        };
        let line = skin_line();
        Stats {
            luma: LumaStats {
                min: round1(self.luma_min),
                max: round1(self.luma_max),
                mean: round1(self.luma_mean),
                p1: round1(self.luma_pct[0]),
                p5: round1(self.luma_pct[1]),
                p50: round1(self.luma_pct[2]),
                p95: round1(self.luma_pct[3]),
                p99: round1(self.luma_pct[4]),
            },
            rgb_balance: balance([self.r, self.g, self.b]),
            clipped: Clipped {
                shadows_pct: round1(self.shadows_pct),
                highlights_pct: round1(self.highlights_pct),
                channels: ChannelClips {
                    r: lh(0),
                    g: lh(1),
                    b: lh(2),
                },
                flat_top_pct: round1(self.flat_top_pct),
            },
            skin_line_deg: self.skin_deg().map(round1),
            skin: self.skin.map(|s| SkinStats {
                hue_deg: round1(s.deg),
                p25_deg: round1(s.p25),
                p75_deg: round1(s.p75),
                line_deg: round1(line),
                off_line_deg: round1(turn_between(line, s.deg)),
                share_pct: round1(s.share),
                from: if s.from_face { "face" } else { "frame" }.into(),
            }),
            face: self.face.map(|f| FaceStats {
                luma_p10: round1(f.luma[0]),
                luma_p50: round1(f.luma[1]),
                luma_p90: round1(f.luma[2]),
                saturation: round1(f.chroma),
            }),
            saturation: Saturation {
                mean: round1(self.chroma_mean),
                p90: round1(self.chroma_p90),
            },
            hue_pct: self.hue_pct.map(round1),
            neutral_balance: NeutralBalance {
                shadows: self.neutral[0].map(balance),
                midtones: self.neutral[1].map(balance),
                highlights: self.neutral[2].map(balance),
            },
        }
    }
}

/// From hue `a` to hue `b`, the short way round, in degrees (-180 to 180).
pub(crate) fn turn_between(a: f64, b: f64) -> f64 {
    (b - a + 180.0).rem_euclid(360.0) - 180.0
}

/// A colour's chroma on the Rec. 709 vectorscope: Cb (towards blue, to the
/// right) and Cr (towards red, up), as FFmpeg's vectorscope draws them. RGB
/// in 0..1.
pub(crate) fn cbcr(r: f64, g: f64, b: f64) -> (f64, f64) {
    let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    ((b - y) / 1.8556, (r - y) / 1.5748)
}

/// A hue angle in degrees, counterclockwise from +Cb.
pub(crate) fn hue(cb: f64, cr: f64) -> f64 {
    cr.atan2(cb).to_degrees().rem_euclid(360.0)
}

/// The skin line on the Rec. 709 vectorscope: the NTSC I axis (123° on the
/// old U/V plane), carried over exactly (the luma weights differ, so this
/// isn't only a rescaling of the axes): about 130.5°.
pub(crate) fn skin_line() -> f64 {
    let a = 123f64.to_radians();
    // B-Y and R-Y of a colour on the I axis (Rec. 601), then its G-Y.
    let (by, ry) = (a.cos() / 0.492, a.sin() / 0.877);
    let gy = -(0.299 * ry + 0.114 * by) / 0.587;
    // Rec. 709's luma differs from Rec. 601's by this, for that colour.
    let dy = (0.2126 - 0.299) * ry + (0.7152 - 0.587) * gy + (0.0722 - 0.114) * by;
    hue((by - dy) / 1.8556, (ry - dy) / 1.5748)
}

/// Whether a pixel looks like skin (Kovač, Peer and Solina's daylight rule).
fn skin_like(r: u8, g: u8, b: u8) -> bool {
    let (r, g, b) = (r as i32, g as i32, b as i32);
    let spread = r.max(g).max(b) - r.min(g).min(b);
    r > 95 && g > 40 && b > 20 && spread > 15 && (r - g).abs() > 15 && r > g && r > b
}

/// Skin hue needs this share of the frame's pixels, or of the face's.
const SKIN_MIN_FACE_SHARE: f64 = 0.15;

/// Near-neutral: the strongest channel at most this far above the weakest.
const NEUTRAL_CHROMA: f64 = 0.15;

/// A band of near-neutral pixels needs this share of the frame.
const NEUTRAL_MIN_SHARE: f64 = 0.005;

/// Luma bounds of the shadows, midtones and highlights bands (0 to 100).
const BANDS: [f64; 2] = [25.0, 70.0];

/// The part of a face box measured: its middle, away from hair and
/// background.
fn inner(face: &crate::faces::Face) -> (f64, f64, f64, f64) {
    (
        face.x + 0.2 * face.w,
        face.y + 0.15 * face.h,
        face.x + 0.8 * face.w,
        face.y + 0.85 * face.h,
    )
}

/// The value at quantile `q` (0 to 1) of a 0.1-wide luma histogram.
fn quantile(hist: &[u32], q: f64) -> f64 {
    let total: u64 = hist.iter().map(|&c| c as u64).sum();
    if total == 0 {
        return 0.0;
    }
    let want = (q * total as f64).ceil().max(1.0) as u64;
    let mut seen = 0u64;
    for (k, &c) in hist.iter().enumerate() {
        seen += c as u64;
        if seen >= want {
            return k as f64 / 10.0;
        }
    }
    100.0
}

/// Circular mean and middle half of hues in degrees.
fn hue_spread(hues: &[f64]) -> Option<(f64, f64, f64)> {
    if hues.is_empty() {
        return None;
    }
    let (s, c) = hues.iter().fold((0.0, 0.0), |(s, c), h| {
        let (hs, hc) = h.to_radians().sin_cos();
        (s + hs, c + hc)
    });
    let mean = s.atan2(c).to_degrees().rem_euclid(360.0);
    let mut off: Vec<f64> = hues.iter().map(|&h| turn_between(mean, h)).collect();
    off.sort_by(f64::total_cmp);
    let at = |q: f64| off[((off.len() - 1) as f64 * q).round() as usize];
    Some((
        mean,
        (mean + at(0.25)).rem_euclid(360.0),
        (mean + at(0.75)).rem_euclid(360.0),
    ))
}

/// Measure packed 8-bit RGB pixels: `faces.len()` frames (at least one)
/// side by side, the picture `width` pixels wide, each frame with the face
/// `faces` found in it if any (fractions of the frame). None for no pixels.
pub(crate) fn measure(
    rgb: &[u8],
    width: usize,
    faces: &[Option<crate::faces::Face>],
) -> Option<Measure> {
    let n = rgb.len() / 3;
    if n == 0 || width == 0 {
        return None;
    }
    let height = n.div_ceil(width);
    let frames = faces.len().max(1);
    let fw = (width / frames).max(1);
    let boxes: Vec<Option<(f64, f64, f64, f64)>> =
        faces.iter().map(|f| f.as_ref().map(inner)).collect();
    let any_face = boxes.iter().any(Option::is_some);
    let (mut lmin, mut lmax) = (f64::MAX, f64::MIN);
    let (mut lsum, mut lsq) = (0.0, 0.0);
    let (mut rs, mut gs, mut bs) = (0.0, 0.0, 0.0);
    let (mut crushed, mut blown) = (0usize, 0usize);
    let (mut low, mut high) = ([0usize; 3], [0usize; 3]);
    let (mut us, mut vs, mut uvsq) = (0.0, 0.0, 0.0);
    let mut hist = vec![0u32; 1001];
    let mut chroma_hist = vec![0u32; 1001];
    let mut chroma_sum = 0.0;
    let mut hues = [0usize; 12];
    let mut colourful = 0usize;
    let mut neutral = [([0.0; 3], 0usize); 4];
    let mut skin_hues: Vec<f64> = Vec::new();
    let (mut face_px, mut face_hist, mut face_chroma) = (0usize, vec![0u32; 1001], 0.0);
    let mut lumas: Vec<f64> = Vec::with_capacity(n);
    for (i, &[r8, g8, b8]) in rgb.as_chunks::<3>().0.iter().enumerate() {
        let (r, g, b) = (r8 as f64 / 255.0, g8 as f64 / 255.0, b8 as f64 / 255.0);
        let l = (0.2126 * r + 0.7152 * g + 0.0722 * b) * 100.0;
        lumas.push(l);
        lmin = lmin.min(l);
        lmax = lmax.max(l);
        lsum += l;
        lsq += l * l;
        hist[(l * 10.0).round() as usize] += 1;
        rs += r;
        gs += g;
        bs += b;
        let (mx, mn) = (r8.max(g8).max(b8), r8.min(g8).min(b8));
        if mx <= 2 {
            crushed += 1;
        }
        if mx >= 253 {
            blown += 1;
        }
        for (k, v) in [r8, g8, b8].into_iter().enumerate() {
            low[k] += usize::from(v <= 2);
            high[k] += usize::from(v >= 253);
        }
        let (cb, cr) = cbcr(r, g, b);
        us += cb;
        vs += cr;
        uvsq += cb * cb + cr * cr;
        let chroma = (mx - mn) as f64 / 255.0;
        chroma_sum += chroma;
        chroma_hist[(chroma * 1000.0).round() as usize] += 1;
        if chroma > 0.1 {
            let (h, _) = crate::lut::hue_sat([r, g, b]);
            hues[((h / 30.0) as usize).min(11)] += 1;
            colourful += 1;
        }
        if chroma <= NEUTRAL_CHROMA && (3.0..=97.0).contains(&l) {
            let band = if l < BANDS[0] {
                0
            } else if l < BANDS[1] {
                1
            } else {
                2
            };
            for slot in [band, 3] {
                neutral[slot].0[0] += r;
                neutral[slot].0[1] += g;
                neutral[slot].0[2] += b;
                neutral[slot].1 += 1;
            }
        }
        let (x, y) = (i % width, i / width);
        let k = (x / fw).min(frames - 1);
        let in_face = boxes
            .get(k)
            .copied()
            .flatten()
            .is_some_and(|(x0, y0, x1, y1)| {
                let fx = (x - k * fw) as f64 / fw as f64;
                let fy = y as f64 / height as f64;
                (x0..=x1).contains(&fx) && (y0..=y1).contains(&fy)
            });
        if in_face {
            face_px += 1;
            face_hist[(l * 10.0).round() as usize] += 1;
            face_chroma += chroma;
        }
        if skin_like(r8, g8, b8) && (in_face || !any_face) {
            skin_hues.push(hue(cb, cr));
        }
    }
    let nf = n as f64;
    let mean = lsum / nf;
    let pct = |c: usize| c as f64 / nf * 100.0;
    let skin_base = if any_face { face_px } else { n };
    let skin_share = skin_hues.len() as f64 / skin_base.max(1) as f64;
    let enough_skin = if any_face {
        skin_share >= SKIN_MIN_FACE_SHARE
    } else {
        skin_share >= SKIN_MIN_SHARE
    };
    let neutral_mean = |(sum, count): ([f64; 3], usize)| {
        (count as f64 / nf >= NEUTRAL_MIN_SHARE).then(|| sum.map(|v| v / count as f64 * 100.0))
    };
    Some(Measure {
        luma_min: lmin,
        luma_max: lmax,
        luma_mean: mean,
        luma_sd: (lsq / nf - mean * mean).max(0.0).sqrt(),
        luma_pct: [0.01, 0.05, 0.5, 0.95, 0.99].map(|q| quantile(&hist, q)),
        r: rs / nf * 100.0,
        g: gs / nf * 100.0,
        b: bs / nf * 100.0,
        shadows_pct: pct(crushed),
        highlights_pct: pct(blown),
        channel_low: low.map(pct),
        channel_high: high.map(pct),
        flat_top_pct: pct(lumas.iter().filter(|&&l| l >= lmax - 0.5).count()),
        colourfulness: (uvsq / nf - (us / nf).powi(2) - (vs / nf).powi(2))
            .max(0.0)
            .sqrt()
            * 100.0,
        chroma_mean: chroma_sum / nf * 100.0,
        chroma_p90: quantile(&chroma_hist, 0.9),
        hue_pct: hues.map(|c| c as f64 / colourful.max(1) as f64 * 100.0),
        neutral: [
            neutral_mean(neutral[0]),
            neutral_mean(neutral[1]),
            neutral_mean(neutral[2]),
        ],
        neutral_all: neutral_mean(neutral[3]),
        skin: enough_skin
            .then(|| hue_spread(&skin_hues))
            .flatten()
            .map(|(deg, p25, p75)| Skin {
                deg,
                p25,
                p75,
                share: skin_share * 100.0,
                from_face: any_face,
            }),
        face: (face_px > 0).then(|| FaceMeasure {
            luma: [0.1, 0.5, 0.9].map(|q| quantile(&face_hist, q)),
            chroma: face_chroma / face_px as f64 * 100.0,
        }),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::faces::Face;

    fn frame(rgb: [u8; 3], n: usize) -> Vec<u8> {
        rgb.repeat(n)
    }

    fn row(px: &[u8]) -> Option<Measure> {
        measure(px, px.len() / 3, &[])
    }

    #[test]
    fn a_mid_grey_frame_sits_at_half_with_equal_channels() {
        let s = row(&frame([128, 128, 128], 100)).unwrap().stats();
        assert_eq!(s.luma.mean, 50.2);
        assert_eq!((s.luma.min, s.luma.max), (50.2, 50.2));
        assert_eq!((s.luma.p1, s.luma.p50, s.luma.p99), (50.2, 50.2, 50.2));
        assert_eq!(
            (s.rgb_balance.r, s.rgb_balance.g, s.rgb_balance.b),
            (50.2, 50.2, 50.2)
        );
        assert_eq!(
            (s.clipped.shadows_pct, s.clipped.highlights_pct),
            (0.0, 0.0)
        );
        assert_eq!(s.skin_line_deg, None);
        assert_eq!(s.skin, None);
        let mid = s.neutral_balance.midtones.unwrap();
        assert_eq!((mid.r, mid.g, mid.b), (50.2, 50.2, 50.2));
        assert_eq!(s.neutral_balance.shadows, None);
        assert_eq!(s.saturation.mean, 0.0);
    }

    #[test]
    fn a_red_frame_is_high_in_red_and_blown() {
        let s = row(&frame([255, 0, 0], 10)).unwrap().stats();
        assert_eq!(
            (s.rgb_balance.r, s.rgb_balance.g, s.rgb_balance.b),
            (100.0, 0.0, 0.0)
        );
        // Rec. 709: red carries 21.26% of luma.
        assert_eq!(s.luma.mean, 21.3);
        assert_eq!(s.clipped.highlights_pct, 100.0);
        assert_eq!(s.skin_line_deg, None, "pure red isn't skin");
        assert_eq!(s.hue_pct[0], 100.0);
        assert_eq!(s.saturation.p90, 100.0);
    }

    #[test]
    fn black_and_white_halves_clip_both_ends() {
        let mut px = frame([0, 0, 0], 3);
        px.extend(frame([255, 255, 255], 1));
        let s = row(&px).unwrap().stats();
        assert_eq!((s.luma.min, s.luma.max, s.luma.mean), (0.0, 100.0, 25.0));
        assert_eq!(
            (s.clipped.shadows_pct, s.clipped.highlights_pct),
            (75.0, 25.0)
        );
        assert_eq!((s.luma.p5, s.luma.p95), (0.0, 100.0));
    }

    #[test]
    fn one_crushed_channel_and_a_darkened_clip_show() {
        // A warm push that crushed blue: no pixel is black, but blue is.
        let mut px = frame([60, 40, 0], 20);
        px.extend(frame([120, 100, 80], 80));
        let s = row(&px).unwrap().stats();
        assert_eq!(s.clipped.shadows_pct, 0.0);
        assert_eq!(s.clipped.channels.b.low_pct, 20.0);
        assert_eq!(s.clipped.channels.r.low_pct, 0.0);
        // A blown window darkened to grey: nothing at the top, but a flat band.
        let mut px = frame([200, 200, 200], 30);
        px.extend(frame([90, 80, 70], 70));
        let s = row(&px).unwrap().stats();
        assert_eq!(s.clipped.highlights_pct, 0.0);
        assert_eq!(s.clipped.flat_top_pct, 30.0);
    }

    #[test]
    fn the_skin_line_is_the_i_axis_on_the_rec709_plane() {
        assert!((skin_line() - 130.5).abs() < 0.1, "{}", skin_line());
        let (cb, cr) = cbcr(1.0, 0.0, 0.0);
        assert!((hue(cb, cr) - 102.9).abs() < 0.2, "{}", hue(cb, cr));
    }

    #[test]
    fn skin_lands_near_the_skin_line_and_needs_enough_pixels() {
        let mut px = frame([255, 205, 180], 5);
        px.extend(frame([128, 128, 128], 95));
        let m = row(&px).unwrap();
        let s = m.stats().skin.unwrap();
        let (cb, cr) = cbcr(1.0, 205.0 / 255.0, 180.0 / 255.0);
        assert!((s.hue_deg - hue(cb, cr)).abs() < 0.1, "{s:?}");
        assert_eq!(s.from, "frame");
        assert!((s.off_line_deg - (s.hue_deg - s.line_deg)).abs() < 0.11);
        // One skin pixel in 200 is too few to call.
        let mut few = frame([255, 205, 180], 1);
        few.extend(frame([128, 128, 128], 199));
        assert_eq!(row(&few).unwrap().skin, None);
    }

    #[test]
    fn with_a_face_skin_and_brightness_come_from_it() {
        // 10 x 10: a warm wall on the left half, a face on the right half.
        let wall = [200u8, 150, 100];
        let face = [190u8, 140, 120];
        let mut px = Vec::new();
        for _y in 0..10 {
            for x in 0..10 {
                px.extend(if x < 5 { wall } else { face });
            }
        }
        let found = Face {
            x: 0.5,
            y: 0.0,
            w: 0.5,
            h: 1.0,
            score: 0.9,
        };
        let with = measure(&px, 10, &[Some(found)]).unwrap();
        let without = measure(&px, 10, &[None]).unwrap();
        let (cb, cr) = cbcr(190.0 / 255.0, 140.0 / 255.0, 120.0 / 255.0);
        let s = with.stats().skin.unwrap();
        assert_eq!(s.from, "face");
        assert!((s.hue_deg - hue(cb, cr)).abs() < 0.1, "{s:?}");
        assert!((without.skin.unwrap().deg - hue(cb, cr)).abs() > 3.0);
        let f = with.stats().face.unwrap();
        let y = (0.2126 * 190.0 + 0.7152 * 140.0 + 0.0722 * 120.0) / 255.0 * 100.0;
        assert!((f.luma_p50 - y).abs() < 0.1, "{f:?}");
    }

    #[test]
    fn a_colour_cast_is_not_colourful_but_mixed_colours_are() {
        let cast = row(&frame([90, 92, 120], 10)).unwrap();
        assert!(cast.colourfulness < 0.01, "{cast:?}");
        let mut mixed = frame([200, 60, 60], 5);
        mixed.extend(frame([60, 200, 200], 5));
        assert!(row(&mixed).unwrap().colourfulness > 20.0);
    }

    #[test]
    fn neutral_balance_shows_a_cast_in_one_band() {
        // Blue shadows, neutral highlights.
        let mut px = frame([30, 32, 45], 50);
        px.extend(frame([210, 210, 210], 50));
        let s = row(&px).unwrap().stats();
        let sh = s.neutral_balance.shadows.unwrap();
        assert!(sh.b > sh.r + 4.0, "{sh:?}");
        let hi = s.neutral_balance.highlights.unwrap();
        assert_eq!((hi.r, hi.g, hi.b), (82.4, 82.4, 82.4));
    }

    #[test]
    fn nothing_to_measure_is_none() {
        assert_eq!(row(&[]), None);
    }
}

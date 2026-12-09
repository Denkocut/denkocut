// SPDX-License-Identifier: AGPL-3.0-only
//! `match`: what should match is judged where it matters: brightness on the
//! face when both takes have one (`faces`), else the frame; balance on
//! near-neutral pixels (walls, shirts, paper) when both have enough, so a red
//! shirt filling one shot doesn't read as a warm cast. Saturation is left as
//! it is: two takes' colours differ because their subjects do.
//!
//! The values start from the grade's own laws applied to the averages
//! (`estimate`). Averages over a whole picture don't follow those laws
//! exactly (clipping, the curve between linear light and the signal), so the
//! take is then measured again through the real grade with those values and
//! what's left over is corrected, twice at most; then skin, twice at most.
//! Skin comes second so the two don't chase each other: turning skin moves
//! the picture's balance a little, and the balance of the whole picture
//! moves skin. A cast beyond the grade's range stops at its limits.

use serde::Serialize;

use crate::error::Result;
use crate::grade::{grade_at, Grade, GradeChange, HslSet, HslShift, RANGES};
use crate::model::{Edit, TimelineSegment};
use crate::project::Project;
use crate::render;
use crate::scopes::{measure_shots, shot_of, turn_between, Measure, RgbBalance, Shot};
use crate::tools::Tools;
use crate::util::round3;

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize)]
pub struct Basic {
    /// Stops.
    pub exposure: f64,
    /// -100 to 100 (0 leaves it alone).
    pub contrast: f64,
    pub saturation: f64,
    /// -100 (cooler) to 100 (warmer).
    pub temperature: f64,
    /// -100 (greener) to 100 (more magenta).
    pub tint: f64,
    /// The hue shift of the oranges, -30 to 30 degrees, when the match turns
    /// skin (the reds turn by as much); left out otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skin_hue: Option<f64>,
}

impl Basic {
    /// Add a step, keeping every value in range.
    pub(crate) fn plus(self, d: Basic) -> Basic {
        let pct = |x: f64| x.clamp(-100.0, 100.0);
        Basic {
            exposure: (self.exposure + d.exposure).clamp(-4.0, 4.0),
            contrast: pct(self.contrast + d.contrast),
            saturation: pct(self.saturation + d.saturation),
            temperature: pct(self.temperature + d.temperature),
            tint: pct(self.tint + d.tint),
            skin_hue: self.skin_hue,
        }
    }

    /// Turn skin `d` degrees more, from the oranges' hue `now` the first
    /// time, keeping it in range.
    fn turn_skin(self, now: f64, d: f64) -> Basic {
        let h = self.skin_hue.unwrap_or(now) + d;
        Basic {
            skin_hue: Some(h.clamp(-HUE_LIMIT, HUE_LIMIT)),
            ..self
        }
    }

    /// Rounded for the record: stops to a hundredth, the rest to a whole
    /// (`+ 0.0` turns -0 into 0, so it prints as 0).
    pub(crate) fn rounded(self) -> Basic {
        let whole = |x: f64| x.round() + 0.0;
        Basic {
            exposure: (self.exposure * 100.0).round() / 100.0 + 0.0,
            contrast: whole(self.contrast),
            saturation: whole(self.saturation),
            temperature: whole(self.temperature),
            tint: whole(self.tint),
            skin_hue: self.skin_hue.map(whole),
        }
    }
}

/// The grade's limit on a colour range's hue shift, in degrees.
const HUE_LIMIT: f64 = 30.0;

/// Skin hues closer than this (degrees on the vectorscope) are left alone.
const SKIN_CLOSE: f64 = 1.0;

/// The colour ranges skin sits in (its hues run from about 0 to 40 degrees).
const SKIN_RANGES: [&str; 2] = ["reds", "oranges"];

/// A display-referred percentage as linear light (never quite 0, so ratios
/// stay finite).
fn linear(pct: f64) -> f64 {
    (pct.max(0.5) / 100.0).powf(2.2)
}

/// Below this spread (of luma, or of colours) there's too little to
/// compare: a flat picture's contrast and saturation are left alone.
const MIN_SPREAD: f64 = 1.0;

/// The step that takes `take` towards `reference`, by the grade's own laws
/// (lut.rs): temperature t multiplies red by 2^(0.3t/100) and blue by
/// 2^(-0.3t/100), tint g green by 2^(-0.3g/100), in linear light; contrast c
/// scales the spread of luma by 2^(c/100); saturation s scales colours'
/// distance from grey by 1 + s/100.
pub(crate) fn estimate(reference: &Measure, take: &Measure) -> Basic {
    let ([rr, rg, rb], [tr, tg, tb]) = (
        balance_of(reference, take).map(linear),
        balance_of(take, reference).map(linear),
    );
    // Red over blue moves with temperature only; green over the two moves
    // with tint only.
    let rho = (rr / rb) / (tr / tb);
    let gamma = (rg / (rr * rb).sqrt()) / (tg / (tr * tb).sqrt());
    let spread = |a: f64, b: f64| a >= MIN_SPREAD && b >= MIN_SPREAD;
    Basic {
        exposure: (linear(level(reference, take)) / linear(level(take, reference))).log2(),
        contrast: if spread(reference.luma_sd, take.luma_sd) {
            (reference.luma_sd / take.luma_sd).log2() * 100.0
        } else {
            0.0
        },
        saturation: 0.0,
        temperature: rho.log2() / 0.6 * 100.0,
        tint: -gamma.log2() / 0.3 * 100.0,
        skin_hue: None,
    }
}

/// How bright `m` is, compared with `other`: its face's middle luma when
/// both have a face, else its mean.
fn level(m: &Measure, other: &Measure) -> f64 {
    match (m.face, other.face) {
        (Some(f), Some(_)) => f.luma[1],
        _ => m.luma_mean,
    }
}

/// `m`'s channel balance, compared with `other`: its near-neutral pixels'
/// when both have enough, else the whole frame's.
fn balance_of(m: &Measure, other: &Measure) -> [f64; 3] {
    match (m.neutral_all, other.neutral_all) {
        (Some(n), Some(_)) => n,
        _ => [m.r, m.g, m.b],
    }
}

/// The hue shift that turns the take's skin to the reference's. A hue shift
/// turns colours on the vectorscope by about as many degrees (its plane and
/// the grade's differ a little in scale; measuring again corrects that).
fn skin_step(reference: &Measure, take: &Measure) -> Option<f64> {
    let (r, t) = (reference.skin_deg()?, take.skin_deg()?);
    let d = turn_between(t, r);
    (d.abs() >= SKIN_CLOSE).then_some(d)
}

const FRAMES: usize = 3;

/// Moments of a clip's footage to measure: spread evenly through what the
/// main video keeps of it, or through the whole file when it isn't there.
pub(crate) fn sample_times(segs: &[TimelineSegment], media_id: &str, duration: f64) -> Vec<f64> {
    let kept: Vec<(f64, f64)> = segs
        .iter()
        .filter(|s| s.media_id == media_id && !s.freeze && s.src_end > s.src_start)
        .map(|s| (s.src_start, s.src_end))
        .collect();
    let total: f64 = kept.iter().map(|(a, b)| b - a).sum();
    (0..FRAMES)
        .map(|k| (k as f64 + 0.5) / FRAMES as f64)
        .map(|share| {
            if total <= 0.0 {
                return round3(duration * share);
            }
            let mut along = total * share;
            for &(a, b) in &kept {
                if along <= b - a {
                    return round3(a + along);
                }
                along -= b - a;
            }
            kept.last().map_or(0.0, |&(_, b)| b)
        })
        .collect()
}

/// Whether a take measures like the reference: brightness and each channel
/// within half a percent.
pub(crate) fn close_enough(reference: &Measure, take: &Measure) -> bool {
    let (rb, tb) = (balance_of(reference, take), balance_of(take, reference));
    [
        (level(reference, take), level(take, reference)),
        (rb[0], tb[0]),
        (rb[1], tb[1]),
        (rb[2], tb[2]),
    ]
    .iter()
    .all(|(a, b)| (a - b).abs() < 0.5)
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Look {
    pub luma_mean: f64,
    pub rgb_balance: RgbBalance,
    /// The balance of near-neutral pixels, when there are enough.
    pub neutral_balance: Option<RgbBalance>,
    /// Spread of colours around the picture's mean colour (vectorscope).
    pub saturation: f64,
    /// Spread of luma (its standard deviation).
    pub contrast: f64,
    /// The face's middle luma, when `faces` found one.
    pub face_luma: Option<f64>,
    /// Skin's hue on the Rec. 709 vectorscope.
    pub skin_line_deg: Option<f64>,
}

fn tenth(x: f64) -> f64 {
    (x * 10.0).round() / 10.0 + 0.0
}

impl Look {
    fn of(m: &Measure) -> Look {
        let s = m.stats();
        Look {
            luma_mean: s.luma.mean,
            rgb_balance: s.rgb_balance,
            neutral_balance: m.neutral_all.map(|[r, g, b]| RgbBalance {
                r: tenth(r),
                g: tenth(g),
                b: tenth(b),
            }),
            saturation: tenth(m.colourfulness),
            contrast: tenth(m.luma_sd),
            face_luma: s.face.map(|f| f.luma_p50),
            skin_line_deg: s.skin_line_deg,
        }
    }
}

/// What still differs between a take (after its correction) and the
/// reference, in the places `match` judges: positive means the take has
/// more of it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Gaps {
    /// Brightness, in luma percent: of the face when both have one.
    pub luma: f64,
    /// "face" or "frame".
    pub luma_from: &'static str,
    /// Warm (red over blue) and green (green over red and blue), in percent
    /// of the channels: of near-neutral pixels when both have them.
    pub warm: f64,
    pub green: f64,
    /// "neutral" or "frame".
    pub balance_from: &'static str,
    /// Skin's hue, in degrees (positive is yellower); when both show skin.
    pub skin_deg: Option<f64>,
}

impl Gaps {
    fn between(reference: &Measure, take: &Measure) -> Gaps {
        let (rb, tb) = (balance_of(reference, take), balance_of(take, reference));
        let warm = |c: [f64; 3]| c[0] - c[2];
        let green = |c: [f64; 3]| c[1] - (c[0] + c[2]) / 2.0;
        Gaps {
            luma: tenth(level(take, reference) - level(reference, take)),
            luma_from: if reference.face.is_some() && take.face.is_some() {
                "face"
            } else {
                "frame"
            },
            warm: tenth(warm(tb) - warm(rb)),
            green: tenth(green(tb) - green(rb)),
            balance_from: if reference.neutral_all.is_some() && take.neutral_all.is_some() {
                "neutral"
            } else {
                "frame"
            },
            skin_deg: reference
                .skin_deg()
                .zip(take.skin_deg())
                .map(|(r, t)| tenth(turn_between(r, t))),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Correction {
    pub media_id: String,
    pub values: Basic,
    /// Skin was found in the take and the reference.
    pub skin: bool,
    /// The take as it looks now.
    pub measured: Look,
    /// The take with these values, measured through its grade.
    pub after: Look,
    pub gaps: Gaps,
    #[serde(skip)]
    pub(crate) change: GradeChange,
}

#[derive(Debug, Clone, Serialize)]
pub struct Matched {
    pub reference: Look,
    pub corrections: Vec<Correction>,
}

impl Basic {
    /// The `SetGrade` change that sets these values on a take graded `g`.
    /// Skin's hue turns the reds and oranges by the same amount; they keep
    /// their saturation and luminance.
    pub(crate) fn change(self, g: &Grade) -> GradeChange {
        let hsl = match self.skin_hue {
            None => Vec::new(),
            Some(h) => {
                let turn = h - g.hsl.oranges.h;
                RANGES
                    .iter()
                    .zip(g.hsl.all())
                    .filter(|((name, _), _)| SKIN_RANGES.contains(name))
                    .map(|((name, _), shift)| HslSet {
                        range: name.to_string(),
                        shift: HslShift {
                            h: (shift.h + turn).clamp(-HUE_LIMIT, HUE_LIMIT),
                            ..shift
                        },
                    })
                    .collect()
            }
        };
        GradeChange {
            exposure: Some(self.exposure),
            contrast: Some(self.contrast),
            saturation: Some(self.saturation),
            temperature: Some(self.temperature),
            tint: Some(self.tint),
            hsl,
            ..GradeChange::default()
        }
    }

    /// The values a take has now (its skin not turned yet).
    fn of(g: &Grade) -> Basic {
        Basic {
            exposure: g.exposure,
            contrast: g.contrast,
            saturation: g.saturation,
            temperature: g.temperature,
            tint: g.tint,
            skin_hue: None,
        }
    }
}

pub(crate) fn match_takes(
    tools: &Tools,
    project: &Project,
    edit: &Edit,
    reference: &str,
    takes: &[String],
) -> Result<Matched> {
    let segs = render::segments(project, edit);
    let shots = |id: &str, graded: bool| -> Result<Vec<Shot>> {
        let duration = project.media(id)?.info.duration;
        sample_times(&segs, id, duration)
            .into_iter()
            .map(|t| shot_of(project, edit, id, t, graded))
            .collect()
    };
    let target = measure_shots(tools, &shots(reference, true)?)?;
    let mut corrections = Vec::new();
    for id in takes {
        let now_shots = shots(id, true)?;
        let now = measure_shots(tools, &now_shots)?;
        let aspect = crate::lut::media_aspect(project, id).unwrap_or(9.0 / 16.0);
        let faces = crate::faces::cached(project, id);
        let first = now_shots.first().map_or(0.0, |s| s.time);
        let current = grade_at(edit, id, first);
        let skin = target.skin_deg().is_some() && now.skin_deg().is_some();
        // Protected skin stays as shot, so it isn't turned.
        let turn_skin = skin && !current.skin_protect;
        let mut values = Basic::of(&current).plus(estimate(&target, &now)).rounded();
        let (mut balance_rounds, mut skin_rounds) = (0, 0);
        let after = loop {
            let graded = now_shots
                .iter()
                .map(|s| {
                    let mut g = grade_at(edit, id, s.time);
                    values.change(&current).apply_to(&mut g);
                    Ok(Shot {
                        grade: crate::lut::grade_filters(
                            project,
                            &crate::lut::for_media(project, id, &g),
                            aspect,
                            faces
                                .as_ref()
                                .and_then(|f| f.main_face(s.time - 0.5, s.time + 0.5))
                                .as_ref(),
                        )?,
                        ..s.clone()
                    })
                })
                .collect::<Result<Vec<Shot>>>()?;
            let m = measure_shots(tools, &graded)?;
            if balance_rounds < 2 && !close_enough(&target, &m) {
                balance_rounds += 1;
                values = values.plus(estimate(&target, &m)).rounded();
                continue;
            }
            match skin_step(&target, &m) {
                Some(d) if turn_skin && skin_rounds < 2 => {
                    skin_rounds += 1;
                    balance_rounds = 2;
                    values = values.turn_skin(current.hsl.oranges.h, d).rounded();
                }
                _ => break m,
            }
        };
        corrections.push(Correction {
            media_id: id.clone(),
            values,
            change: values.change(&current),
            skin,
            measured: Look::of(&now),
            gaps: Gaps::between(&target, &after),
            after: Look::of(&after),
        });
    }
    Ok(Matched {
        reference: Look::of(&target),
        corrections,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::scopes::measure;

    fn piece(media_id: &str, src: (f64, f64), out: (f64, f64)) -> TimelineSegment {
        TimelineSegment {
            media_id: media_id.into(),
            src_start: src.0,
            src_end: src.1,
            out_start: out.0,
            out_end: out.1,
            speed: 1.0,
            freeze: false,
        }
    }

    #[test]
    fn frames_spread_through_the_kept_footage() {
        // m1 keeps 0–2 s and 6–7 s: 3 s kept, sampled at 0.5, 1.5 and 2.5 s
        // of it, which is 0.5, 1.5 and 6.5 s of the file.
        let segs = vec![
            piece("m1", (0.0, 2.0), (0.0, 2.0)),
            piece("m2", (0.0, 4.0), (2.0, 6.0)),
            piece("m1", (6.0, 7.0), (6.0, 7.0)),
        ];
        assert_eq!(sample_times(&segs, "m1", 10.0), vec![0.5, 1.5, 6.5]);
        // Not in the main video: spread through the whole file.
        assert_eq!(sample_times(&segs, "m3", 6.0), vec![1.0, 3.0, 5.0]);
    }

    fn frame(rgb: [u8; 3]) -> Measure {
        measure(&rgb.repeat(16), 16, &[]).unwrap()
    }

    #[test]
    fn a_darker_bluer_take_gets_more_exposure_and_warmth() {
        let reference = frame([140, 128, 116]);
        let take = frame([90, 92, 120]);
        let step = estimate(&reference, &take);
        assert!(step.exposure > 0.5, "{step:?}");
        assert!(step.temperature > 20.0, "{step:?}");
    }

    #[test]
    fn the_same_picture_needs_nothing() {
        let a = frame([120, 110, 100]);
        let step = estimate(&a, &a).rounded();
        assert_eq!(step, Basic::default());
    }

    #[test]
    fn a_green_take_gets_magenta_and_saturation_is_left_alone() {
        let reference = frame([150, 120, 100]);
        let green = frame([130, 140, 100]);
        assert!(estimate(&reference, &green).tint > 5.0);
        let two = |a: [u8; 3], b: [u8; 3]| {
            let mut px = a.repeat(8);
            px.extend(b.repeat(8));
            measure(&px, 16, &[]).unwrap()
        };
        let vivid = two([200, 60, 60], [60, 200, 200]);
        let dull = two([150, 110, 110], [110, 150, 150]);
        assert_eq!(estimate(&vivid, &dull).saturation, 0.0);
    }

    #[test]
    fn a_red_shirt_does_not_read_as_a_warm_cast() {
        // The same grey wall in both; one take is half red shirt.
        let wall = [120u8, 120, 120];
        let mut reference = wall.repeat(16);
        reference.extend([130u8, 70, 40].repeat(16));
        let mut take = wall.repeat(16);
        take.extend([200u8, 30, 40].repeat(16));
        let (r, t) = (
            measure(&reference, 32, &[]).unwrap(),
            measure(&take, 32, &[]).unwrap(),
        );
        let step = estimate(&r, &t);
        assert!(
            step.temperature.abs() < 1.0 && step.tint.abs() < 1.0,
            "{step:?}"
        );
        let gaps = Gaps::between(&r, &t);
        assert_eq!((gaps.warm, gaps.balance_from), (0.0, "neutral"));
    }

    #[test]
    fn values_stay_in_range() {
        let big = Basic {
            exposure: 9.0,
            contrast: 300.0,
            saturation: -300.0,
            temperature: 150.0,
            tint: -150.0,
            skin_hue: None,
        };
        let v = Basic::default().plus(big);
        assert_eq!(
            (v.exposure, v.contrast, v.saturation, v.temperature, v.tint),
            (4.0, 100.0, -100.0, 100.0, -100.0)
        );
        let turned = v.turn_skin(10.0, -25.0);
        assert_eq!(turned.skin_hue, Some(-15.0));
        assert_eq!(turned.turn_skin(10.0, -25.0).skin_hue, Some(-30.0));
    }
}

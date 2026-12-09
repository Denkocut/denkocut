// SPDX-License-Identifier: AGPL-3.0-only
//! FFmpeg filters baked into the treated sound (voice.rs), so the preview
//! and the export hear the same.
//!
//! Tone is a speech job, not a free EQ: it cuts only where the voice
//! measures out of the standard speech spectrum. Each band is measured
//! against the 1 kHz one, so how loud it was recorded doesn't matter.
//!
//! voice.rs measures what Even out's chain takes off and puts it back, so
//! the voice keeps its level.

pub const TONES: [&str; 1] = ["auto"];
pub const EVENS: [&str; 2] = ["light", "medium"];

/// The sample rate measured at (voice.rs decodes at it).
const RATE: f64 = 48_000.0;
/// Measured in frames of 50 ms.
const FRAME: usize = 2_400;
/// Frames this far (dB) under the loudest of the voice aren't talk.
const UNDER_LOUDEST: f64 = 20.0;
/// Nor are frames under this (dBFS).
const SILENT: f64 = -60.0;
/// At least this many talking frames (1 s) to judge a voice.
const ENOUGH: usize = 20;

/// The octave bands measured (centre, Hz) and the standard speech
/// spectrum's level in each against 1 kHz, dB (ANSI S3.5-1997, normal vocal
/// effort, octave-band speech spectrum levels widened to each octave).
const BANDS: [(f64, f64); 6] = [
    (250.0, 3.7),
    (500.0, 6.3),
    (1000.0, 0.0),
    (2000.0, -4.7),
    (4000.0, -9.7),
    (8000.0, -14.9),
];
/// A band this far (dB) from the speech spectrum is out of band.
const OUT_OF_BAND: f64 = 3.0;
/// The bands Tone may cut (indexes into `BANDS`): mud, box, harshness.
const CUTTABLE: [usize; 3] = [0, 1, 4];
/// Where Even out listens for mud and for s sounds (Hz, and the band's Q).
const MUD: (f64, f64) = (200.0, 0.7);
const ESS: (f64, f64) = (6_500.0, 1.5);

#[derive(Debug, Clone, PartialEq)]
pub struct Measured {
    /// The RMS (of full scale) of its middle talking frame, and of the one
    /// louder than nine tenths of them.
    pub middle: f64,
    pub loud: f64,
    /// Each octave band's level against the 1 kHz band, dB (`BANDS` order).
    pub bands: [f64; 6],
    /// The middle talking frame's RMS around 200 Hz and around 6.5 kHz.
    pub mud: f64,
    pub ess: f64,
}

/// A band-pass (RBJ's, 0 dB at its centre) run over the samples.
fn band(samples: &[f64], centre: f64, q: f64) -> Vec<f64> {
    let w = std::f64::consts::TAU * centre / RATE;
    let alpha = w.sin() / (2.0 * q);
    let a0 = 1.0 + alpha;
    let (b0, b2) = (alpha / a0, -alpha / a0);
    let (a1, a2) = (-2.0 * w.cos() / a0, (1.0 - alpha) / a0);
    let (mut x1, mut x2, mut y1, mut y2) = (0.0, 0.0, 0.0, 0.0);
    samples
        .iter()
        .map(|&x| {
            let y = b0 * x + b2 * x2 - a1 * y1 - a2 * y2;
            (x2, x1, y2, y1) = (x1, x, y1, y);
            y
        })
        .collect()
}

fn powers(samples: &[f64]) -> Vec<f64> {
    samples
        .as_chunks::<FRAME>()
        .0
        .iter()
        .map(|f| f.iter().map(|s| s * s).sum::<f64>() / FRAME as f64)
        .collect()
}

fn db(power: f64) -> f64 {
    10.0 * power.max(1e-20).log10()
}

/// Samples at 48 kHz, full scale 1. None when it talks for under a second.
pub fn measure(samples: &[f64]) -> Option<Measured> {
    let all = powers(samples);
    let mut sorted: Vec<f64> = all.clone();
    sorted.sort_by(f64::total_cmp);
    let loudest = db(*sorted.get(sorted.len() * 95 / 100)?);
    let talking: Vec<usize> = (0..all.len())
        .filter(|&i| {
            let d = db(all[i]);
            d >= SILENT && d >= loudest - UNDER_LOUDEST
        })
        .collect();
    if talking.len() < ENOUGH {
        return None;
    }
    let mean = |p: &[f64]| talking.iter().map(|&i| p[i]).sum::<f64>() / talking.len() as f64;
    let rank = |p: &[f64], at: usize| {
        let mut v: Vec<f64> = talking.iter().map(|&i| p[i]).collect();
        v.sort_by(f64::total_cmp);
        v[v.len() * at / 100].sqrt()
    };
    // An octave is a Q of about 1.41.
    let levels: Vec<f64> = BANDS
        .iter()
        .map(|&(c, _)| db(mean(&powers(&band(samples, c, std::f64::consts::SQRT_2)))))
        .collect();
    let reference = levels[2];
    Some(Measured {
        middle: rank(&all, 50),
        loud: rank(&all, 90),
        bands: std::array::from_fn(|i| levels[i] - reference),
        mud: rank(&powers(&band(samples, MUD.0, MUD.1)), 50),
        ess: rank(&powers(&band(samples, ESS.0, ESS.1)), 50),
    })
}

/// dB, + is too much.
fn excess(m: &Measured, i: usize) -> f64 {
    m.bands[i] - BANDS[i].1
}

pub fn tone_filters(m: Option<&Measured>) -> Vec<String> {
    let mut out = vec!["highpass=f=80:p=2".to_string()];
    let Some(m) = m else { return out };
    for &i in &CUTTABLE {
        let over = excess(m, i);
        if over > OUT_OF_BAND {
            let cut = (over - 2.0).clamp(2.0, 6.0);
            out.push(format!("equalizer=f={}:t=o:w=1:g=-{cut:.1}", BANDS[i].0));
        }
    }
    let under = -excess(m, 5);
    if under > OUT_OF_BAND {
        out.push(format!(
            "highshelf=f=8000:g={:.1}",
            (under - 2.0).clamp(1.0, 3.0)
        ));
    }
    out
}

/// A dynamic cut of `band` that acts only when it rises 6 dB over its
/// middle level (`level`); `range` is the dynamic equalizer's, which cuts at
/// most about twice it in dB.
fn dynamic_cut((centre, q): (f64, f64), level: f64, range: f64) -> String {
    format!(
        "adynamicequalizer=dfrequency={centre}:dqfactor={q}:tfrequency={centre}:tqfactor={q}:mode=cutabove:ratio=3:range={range}:threshold={:.6}",
        (level * 2.0).clamp(1e-6, 100.0)
    )
}

pub fn even_filters(m: Option<&Measured>, strength: &str) -> Vec<String> {
    let Some(m) = m else { return Vec::new() };
    let medium = strength == "medium";
    // About 3 or 6 dB at most (range is about half the cut in dB).
    let range = if medium { 2.8 } else { 1.3 };
    let (from, ratio) = if medium {
        (m.middle, 3.0)
    } else {
        (m.loud, 2.0)
    };
    let threshold = from.clamp(0.000_977, 1.0);
    vec![
        dynamic_cut(MUD, m.mud, range),
        dynamic_cut(ESS, m.ess, range),
        format!("acompressor=threshold={threshold:.6}:ratio={ratio}:attack=20:release=400"),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A voice-like test signal: tones at the band centres at the given
    /// levels (dB against the 1 kHz one), talking for `seconds`.
    fn voice(levels: [f64; 6], seconds: f64) -> Vec<f64> {
        let n = (seconds * RATE) as usize;
        (0..n)
            .map(|i| {
                let t = i as f64 / RATE;
                BANDS
                    .iter()
                    .zip(levels)
                    .map(|(&(c, _), l)| {
                        0.05 * 10f64.powf(l / 20.0) * (std::f64::consts::TAU * c * t).sin()
                    })
                    .sum()
            })
            .collect()
    }

    #[test]
    fn a_voice_is_measured_band_by_band_against_1khz() {
        // Two octaves apart, so each band hears little of the others.
        let off = f64::NEG_INFINITY;
        let m = measure(&voice([6.0, off, 0.0, off, -10.0, off], 2.0)).expect("talks");
        assert!((m.bands[0] - 6.0).abs() < 1.0, "{:?}", m.bands);
        assert!((m.bands[4] + 10.0).abs() < 1.0, "{:?}", m.bands);
        assert!(m.loud >= m.middle && m.middle > 0.0 && m.mud > 0.0 && m.ess > 0.0);
        assert!(measure(&voice([0.0; 6], 0.5)).is_none());
        assert!(measure(&vec![0.0; 96_000]).is_none());
    }

    #[test]
    fn tone_cuts_only_what_measures_out_of_band() {
        let at = |bands: [f64; 6]| Measured {
            middle: 0.1,
            loud: 0.2,
            bands,
            mud: 0.01,
            ess: 0.01,
        };
        let right = at(BANDS.map(|b| b.1));
        assert_eq!(tone_filters(Some(&right)), ["highpass=f=80:p=2"]);
        assert_eq!(tone_filters(None), ["highpass=f=80:p=2"]);
        // Muddy by 6 dB, harsh by 12, dull by 5: cut 4, cut 6 (the most), lift 3.
        let mut bands = BANDS.map(|b| b.1);
        bands[0] += 6.0;
        bands[4] += 12.0;
        bands[5] -= 5.0;
        assert_eq!(
            tone_filters(Some(&at(bands))),
            [
                "highpass=f=80:p=2",
                "equalizer=f=250:t=o:w=1:g=-4.0",
                "equalizer=f=4000:t=o:w=1:g=-6.0",
                "highshelf=f=8000:g=3.0",
            ]
        );
    }

    #[test]
    fn even_out_listens_from_the_voices_level_and_medium_does_more() {
        let m = Measured {
            middle: 0.05,
            loud: 0.1,
            bands: [0.0; 6],
            mud: 0.02,
            ess: 0.005,
        };
        let light = even_filters(Some(&m), "light");
        assert_eq!(light.len(), 3);
        assert!(light[1].contains("dfrequency=6500") && light[1].contains("threshold=0.010000"));
        assert!(
            light[2].contains("threshold=0.100000:ratio=2"),
            "{}",
            light[2]
        );
        let medium = even_filters(Some(&m), "medium");
        assert!(
            medium[2].contains("threshold=0.050000:ratio=3"),
            "{}",
            medium[2]
        );
        assert!(even_filters(None, "medium").is_empty());
    }
}

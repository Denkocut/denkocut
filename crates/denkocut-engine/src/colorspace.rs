// SPDX-License-Identifier: AGPL-3.0-only
//! Sources (the curves and constants as published by each maker, checked
//! against their reference values in the tests):
//! - Rec. 709 OETF: ITU-R BT.709-6.
//! - Sony S-Log3 and S-Gamut3.Cine: Sony, "Technical Summary for
//!   S-Gamut3.Cine/S-Log3 and S-Gamut3/S-Log3" (18% grey = 420/1023).
//! - Panasonic V-Log and V-Gamut: Panasonic, "V-Log/V-Gamut Reference
//!   Manual" (18% grey = 0.4233).
//! - Canon Log 3 (v1.2) and Cinema Gamut: Canon, "Canon Log Gamma Curves"
//!   white paper and Canon's ACES input transforms (18% grey = 0.3434).
//! - ARRI LogC3 (EI 800) and ARRI Wide Gamut 3: ARRI, "ALEXA Log C Curve,
//!   Usage in VFX" (18% grey = 0.3910).
//! - Fujifilm F-Log and F-Gamut (= BT.2020 primaries): Fujifilm, "F-Log Data
//!   Sheet" (18% grey = 0.4593).
//! - HLG and PQ: ITU-R BT.2100-2 (and SMPTE ST 2084), with BT.2408's
//!   reference white (75% HLG, 203 cd/m² PQ) placed at SDR diffuse white.
//!
//! A curve's signal is the RGB value FFmpeg decodes (0 to 1), as grading
//! tools read video-range footage.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorSpace {
    Rec709,
    SLog3,
    VLog,
    CLog3,
    LogC3,
    FLog,
    Hlg,
    Pq,
}

impl ColorSpace {
    pub const NAMES: [&'static str; 8] = [
        "rec709", "slog3", "vlog", "clog3", "logc3", "flog", "hlg", "pq",
    ];

    pub fn parse(name: &str) -> Option<ColorSpace> {
        Some(match name {
            "rec709" => ColorSpace::Rec709,
            "slog3" => ColorSpace::SLog3,
            "vlog" => ColorSpace::VLog,
            "clog3" => ColorSpace::CLog3,
            "logc3" => ColorSpace::LogC3,
            "flog" => ColorSpace::FLog,
            "hlg" => ColorSpace::Hlg,
            "pq" => ColorSpace::Pq,
            _ => return None,
        })
    }

    /// Its camera gamut's primaries (x, y of red, green, blue), D65 white.
    fn primaries(self) -> [[f64; 2]; 3] {
        match self {
            ColorSpace::Rec709 => REC709,
            ColorSpace::SLog3 => [[0.766, 0.275], [0.225, 0.800], [0.089, -0.087]],
            ColorSpace::VLog => [[0.730, 0.280], [0.165, 0.840], [0.100, -0.030]],
            ColorSpace::CLog3 => [[0.740, 0.270], [0.170, 1.140], [0.080, -0.100]],
            ColorSpace::LogC3 => [[0.6840, 0.3130], [0.2210, 0.8480], [0.0861, -0.1020]],
            ColorSpace::FLog | ColorSpace::Hlg | ColorSpace::Pq => REC2020,
        }
    }
}

const REC709: [[f64; 2]; 3] = [[0.64, 0.33], [0.30, 0.60], [0.15, 0.06]];
const REC2020: [[f64; 2]; 3] = [[0.708, 0.292], [0.170, 0.797], [0.131, 0.046]];
const D65: [f64; 2] = [0.3127, 0.3290];

/// Rec. 709 luma weights.
pub const LUMA: [f64; 3] = [0.2126, 0.7152, 0.0722];

/// The Rec. 709 OETF, extended past 0 and 1 (odd below 0) so values
/// outside the range survive the trip through the working encoding.
pub fn oetf709(l: f64) -> f64 {
    if l < 0.0 {
        -oetf709(-l)
    } else if l < 0.018 {
        4.5 * l
    } else {
        1.099 * l.powf(0.45) - 0.099
    }
}

pub fn inverse_oetf709(v: f64) -> f64 {
    if v < 0.0 {
        -inverse_oetf709(-v)
    } else if v < 0.081 {
        v / 4.5
    } else {
        ((v + 0.099) / 1.099).powf(1.0 / 0.45)
    }
}

/// Sony S-Log3: scene reflectance to signal.
pub fn slog3_encode(x: f64) -> f64 {
    if x >= 0.01125 {
        (420.0 + ((x + 0.01) / (0.18 + 0.01)).log10() * 261.5) / 1023.0
    } else {
        (x * (171.210_294_692_9 - 95.0) / 0.01125 + 95.0) / 1023.0
    }
}

pub fn slog3_decode(y: f64) -> f64 {
    if y >= 171.210_294_692_9 / 1023.0 {
        10f64.powf((y * 1023.0 - 420.0) / 261.5) * (0.18 + 0.01) - 0.01
    } else {
        (y * 1023.0 - 95.0) * 0.01125 / (171.210_294_692_9 - 95.0)
    }
}

const VLOG_B: f64 = 0.00873;
const VLOG_C: f64 = 0.241514;
const VLOG_D: f64 = 0.598206;

pub fn vlog_encode(x: f64) -> f64 {
    if x < 0.01 {
        5.6 * x + 0.125
    } else {
        VLOG_C * (x + VLOG_B).log10() + VLOG_D
    }
}

pub fn vlog_decode(y: f64) -> f64 {
    if y < 0.181 {
        (y - 0.125) / 5.6
    } else {
        10f64.powf((y - VLOG_D) / VLOG_C) - VLOG_B
    }
}

/// Canon Log 3 (v1.2), from scene reflectance (divided by 0.9 first, as
/// Canon specifies).
pub fn clog3_encode(x: f64) -> f64 {
    let x = x / 0.9;
    if x < clog3_linear(0.097465473) {
        -0.36726845 * (-x * 14.98325 + 1.0).log10() + 0.12783901
    } else if x <= clog3_linear(0.15277891) {
        1.9754798 * x + 0.12512219
    } else {
        0.36726845 * (x * 14.98325 + 1.0).log10() + 0.12240537
    }
}

fn clog3_linear(y: f64) -> f64 {
    if y < 0.097465473 {
        -(10f64.powf((0.12783901 - y) / 0.36726845) - 1.0) / 14.98325
    } else if y <= 0.15277891 {
        (y - 0.12512219) / 1.9754798
    } else {
        (10f64.powf((y - 0.12240537) / 0.36726845) - 1.0) / 14.98325
    }
}

pub fn clog3_decode(y: f64) -> f64 {
    clog3_linear(y) * 0.9
}

const LOGC_CUT: f64 = 0.010591;
const LOGC_A: f64 = 5.555556;
const LOGC_B: f64 = 0.052272;
const LOGC_C: f64 = 0.247190;
const LOGC_D: f64 = 0.385537;
const LOGC_E: f64 = 5.367655;
const LOGC_F: f64 = 0.092809;

/// ARRI LogC3 at EI 800 (scene linear exposure).
pub fn logc3_encode(x: f64) -> f64 {
    if x > LOGC_CUT {
        LOGC_C * (LOGC_A * x + LOGC_B).log10() + LOGC_D
    } else {
        LOGC_E * x + LOGC_F
    }
}

pub fn logc3_decode(t: f64) -> f64 {
    if t > LOGC_E * LOGC_CUT + LOGC_F {
        (10f64.powf((t - LOGC_D) / LOGC_C) - LOGC_B) / LOGC_A
    } else {
        (t - LOGC_F) / LOGC_E
    }
}

const FLOG_A: f64 = 0.555556;
const FLOG_B: f64 = 0.009468;
const FLOG_C: f64 = 0.344676;
const FLOG_D: f64 = 0.790453;
const FLOG_E: f64 = 8.735631;
const FLOG_F: f64 = 0.092864;

pub fn flog_encode(x: f64) -> f64 {
    if x < 0.00089 {
        FLOG_E * x + FLOG_F
    } else {
        FLOG_C * (FLOG_A * x + FLOG_B).log10() + FLOG_D
    }
}

pub fn flog_decode(y: f64) -> f64 {
    if y < 0.100_537_775_223_865 {
        (y - FLOG_F) / FLOG_E
    } else {
        10f64.powf((y - FLOG_D) / FLOG_C) / FLOG_A - FLOG_B / FLOG_A
    }
}

const HLG_A: f64 = 0.178_832_77;
const HLG_B: f64 = 0.284_668_92;
const HLG_C: f64 = 0.559_910_73;

/// The BT.2100 HLG OETF: scene light (0 to 1) to signal.
pub fn hlg_oetf(e: f64) -> f64 {
    let e = e.max(0.0);
    if e <= 1.0 / 12.0 {
        (3.0 * e).sqrt()
    } else {
        HLG_A * (12.0 * e - HLG_B).ln() + HLG_C
    }
}

pub fn hlg_inverse_oetf(v: f64) -> f64 {
    let v = v.max(0.0);
    if v <= 0.5 {
        v * v / 3.0
    } else {
        (((v - HLG_C) / HLG_A).exp() + HLG_B) / 12.0
    }
}

const PQ_M1: f64 = 2610.0 / 16384.0;
const PQ_M2: f64 = 2523.0 / 4096.0 * 128.0;
const PQ_C1: f64 = 3424.0 / 4096.0;
const PQ_C2: f64 = 2413.0 / 4096.0 * 32.0;
const PQ_C3: f64 = 2392.0 / 4096.0 * 32.0;

/// The PQ EOTF (SMPTE ST 2084): signal to display light in cd/m².
pub fn pq_eotf(v: f64) -> f64 {
    let p = v.clamp(0.0, 1.0).powf(1.0 / PQ_M2);
    let num = (p - PQ_C1).max(0.0);
    let den = PQ_C2 - PQ_C3 * p;
    10000.0 * (num / den).powf(1.0 / PQ_M1)
}

pub fn pq_inverse_eotf(nits: f64) -> f64 {
    let y = (nits / 10000.0).clamp(0.0, 1.0).powf(PQ_M1);
    ((PQ_C1 + PQ_C2 * y) / (1.0 + PQ_C3 * y)).powf(PQ_M2)
}

/// HLG scene light at reference white (75% signal, BT.2408).
fn hlg_reference_white() -> f64 {
    hlg_inverse_oetf(0.75)
}

/// SDR diffuse white, in linear light, that HDR reference white lands on.
const SDR_WHITE: f64 = 0.9;

/// PQ reference white in cd/m² (BT.2408).
const PQ_REFERENCE_WHITE: f64 = 203.0;

/// RGB to XYZ for primaries with a D65 white.
fn rgb_to_xyz(p: [[f64; 2]; 3]) -> [[f64; 3]; 3] {
    let xyz = |[x, y]: [f64; 2]| [x / y, 1.0, (1.0 - x - y) / y];
    let (r, g, b) = (xyz(p[0]), xyz(p[1]), xyz(p[2]));
    let m = [[r[0], g[0], b[0]], [r[1], g[1], b[1]], [r[2], g[2], b[2]]];
    let s = mul_vec(&invert(&m), xyz(D65));
    let mut out = m;
    for row in out.iter_mut() {
        for (k, v) in row.iter_mut().enumerate() {
            *v *= s[k];
        }
    }
    out
}

fn invert(m: &[[f64; 3]; 3]) -> [[f64; 3]; 3] {
    let [[a, b, c], [d, e, f], [g, h, i]] = *m;
    let det = a * (e * i - f * h) - b * (d * i - f * g) + c * (d * h - e * g);
    let k = if det.abs() < 1e-12 { 0.0 } else { 1.0 / det };
    [
        [
            (e * i - f * h) * k,
            (c * h - b * i) * k,
            (b * f - c * e) * k,
        ],
        [
            (f * g - d * i) * k,
            (a * i - c * g) * k,
            (c * d - a * f) * k,
        ],
        [
            (d * h - e * g) * k,
            (b * g - a * h) * k,
            (a * e - b * d) * k,
        ],
    ]
}

fn mul(a: &[[f64; 3]; 3], b: &[[f64; 3]; 3]) -> [[f64; 3]; 3] {
    let mut out = [[0.0; 3]; 3];
    for (r, row) in out.iter_mut().enumerate() {
        for (c, v) in row.iter_mut().enumerate() {
            *v = (0..3).map(|k| a[r][k] * b[k][c]).sum();
        }
    }
    out
}

pub fn mul_vec(m: &[[f64; 3]; 3], v: [f64; 3]) -> [f64; 3] {
    [
        m[0][0] * v[0] + m[0][1] * v[1] + m[0][2] * v[2],
        m[1][0] * v[0] + m[1][1] * v[1] + m[1][2] * v[2],
        m[2][0] * v[0] + m[2][1] * v[1] + m[2][2] * v[2],
    ]
}

pub fn to_rec709_matrix(space: ColorSpace) -> [[f64; 3]; 3] {
    mul(&invert(&rgb_to_xyz(REC709)), &rgb_to_xyz(space.primaries()))
}

/// A highlight roll-off for scene light brighter than SDR can show: linear
/// up to a knee, then easing towards 1 (smooth at the knee).
fn shoulder(x: f64) -> f64 {
    const KNEE: f64 = 0.8;
    if x <= KNEE {
        x
    } else {
        KNEE + (1.0 - KNEE) * ((x - KNEE) / (1.0 - KNEE)).tanh()
    }
}

#[derive(Debug, Clone)]
pub struct InputTransform {
    space: ColorSpace,
    matrix: [[f64; 3]; 3],
}

impl InputTransform {
    pub fn new(space: ColorSpace) -> Self {
        Self {
            space,
            matrix: to_rec709_matrix(space),
        }
    }

    pub fn is_rec709(&self) -> bool {
        self.space == ColorSpace::Rec709
    }

    /// A decoded RGB value of the footage as linear light in its camera's
    /// own gamut (Rec. 709 footage: its signal undone by the Rec. 709
    /// curve). Exposure and white balance work here, before anything
    /// rolls highlights off.
    pub fn decode(&self, rgb: [f64; 3]) -> [f64; 3] {
        rgb.map(|v| match self.space {
            ColorSpace::Rec709 => inverse_oetf709(v),
            ColorSpace::SLog3 => slog3_decode(v),
            ColorSpace::VLog => vlog_decode(v),
            ColorSpace::CLog3 => clog3_decode(v),
            ColorSpace::LogC3 => logc3_decode(v),
            ColorSpace::FLog => flog_decode(v),
            ColorSpace::Hlg => hlg_inverse_oetf(v) * SDR_WHITE / hlg_reference_white(),
            ColorSpace::Pq => pq_eotf(v) * SDR_WHITE / PQ_REFERENCE_WHITE,
        })
    }

    /// Linear light from [`decode`](Self::decode) as a Rec. 709 signal: log
    /// and HDR light moved into Rec. 709's gamut and its highlights rolled
    /// off; Rec. 709 light encoded again, unchanged (`peak`, the brightest
    /// a value can now be, above 1 when exposure brightened it, eases into
    /// white instead of clipping).
    pub fn encode(&self, linear: [f64; 3], peak: f64) -> [f64; 3] {
        if self.space == ColorSpace::Rec709 {
            return linear.map(|l| oetf709(ease_to_white(l, peak)));
        }
        mul_vec(&self.matrix, linear).map(|l| oetf709(shoulder(l.max(0.0))))
    }

    /// Linear light from [`decode`](Self::decode) back in the footage's
    /// own curve, as a camera maker's LUT expects it.
    pub fn reencode(&self, linear: [f64; 3]) -> [f64; 3] {
        linear.map(|l| match self.space {
            ColorSpace::Rec709 => oetf709(l),
            ColorSpace::SLog3 => slog3_encode(l),
            ColorSpace::VLog => vlog_encode(l),
            ColorSpace::CLog3 => clog3_encode(l),
            ColorSpace::LogC3 => logc3_encode(l),
            ColorSpace::FLog => flog_encode(l),
            ColorSpace::Hlg => hlg_oetf(l * hlg_reference_white() / SDR_WHITE),
            ColorSpace::Pq => pq_inverse_eotf(l * PQ_REFERENCE_WHITE / SDR_WHITE),
        })
    }

    pub fn apply(&self, rgb: [f64; 3]) -> [f64; 3] {
        if self.space == ColorSpace::Rec709 {
            return rgb;
        }
        self.encode(self.decode(rgb), 1.0)
    }
}

/// Linear light up to `peak` brought within 1: unchanged when `peak` is 1
/// or less; otherwise unchanged up to a knee, then eased (as `t / (1 + b t)`,
/// smooth at the knee and never flat) so `peak` lands exactly on white
/// instead of clipping.
pub fn ease_to_white(l: f64, peak: f64) -> f64 {
    const KNEE: f64 = 0.8;
    let span = 1.0 - KNEE;
    let top = (peak - KNEE) / span;
    if top <= 1.0 || l <= KNEE {
        return l;
    }
    let b = (top - 1.0) / top;
    let t = ((l - KNEE) / span).min(top);
    KNEE + span * t / (1.0 + b * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    type Curve = fn(f64) -> f64;

    fn near(a: f64, b: f64, tolerance: f64) -> bool {
        (a - b).abs() <= tolerance
    }

    #[test]
    fn each_log_curve_puts_18_percent_grey_where_its_maker_says() {
        // The makers' published grey points (colour-science agrees).
        let cases: [(&str, Curve, f64); 5] = [
            ("S-Log3", slog3_encode, 0.410_557_184_750_733),
            ("V-Log", vlog_encode, 0.423_311_448_760_136),
            ("Canon Log 3", clog3_encode, 0.343_389_370_373_935),
            ("LogC3", logc3_encode, 0.391_006_832_034_084),
            ("F-Log", flog_encode, 0.459_318_458_661_621),
        ];
        for (name, encode, grey) in cases {
            assert!(near(encode(0.18), grey, 1e-6), "{name}: {}", encode(0.18));
        }
        assert!(near(slog3_encode(0.0), 95.0 / 1023.0, 1e-9));
    }

    #[test]
    fn each_log_curve_round_trips() {
        let pairs: [(Curve, Curve); 5] = [
            (slog3_encode, slog3_decode),
            (vlog_encode, vlog_decode),
            (clog3_encode, clog3_decode),
            (logc3_encode, logc3_decode),
            (flog_encode, flog_decode),
        ];
        for (k, (encode, decode)) in pairs.iter().enumerate() {
            for x in [0.0, 0.0005, 0.005, 0.02, 0.18, 0.9, 4.0, 16.0] {
                let back = decode(encode(x));
                assert!(near(back, x, 1e-6 * (1.0 + x)), "curve {k} at {x}: {back}");
            }
        }
    }

    #[test]
    fn hlg_and_pq_meet_their_reference_points() {
        // BT.2100: the HLG curve's two halves meet at 1/12, signal 0.5.
        assert!(near(hlg_oetf(1.0 / 12.0), 0.5, 1e-9));
        assert!(near(hlg_oetf(1.0), 1.0, 1e-6));
        assert!(near(hlg_inverse_oetf(hlg_oetf(0.3)), 0.3, 1e-9));
        // BT.2408: 75% HLG is reference white, about 26.5% scene light.
        assert!(near(hlg_inverse_oetf(0.75), 0.2650, 5e-4));
        // ST 2084: 1.0 is 10 000 cd/m²; 100 cd/m² is about 0.508; 203 cd/m² about 0.58.
        assert!(near(pq_eotf(1.0), 10000.0, 1e-6));
        assert!(near(pq_inverse_eotf(100.0), 0.5081, 1e-3));
        assert!(near(pq_inverse_eotf(203.0), 0.5806, 1e-3));
        assert!(near(pq_eotf(pq_inverse_eotf(400.0)), 400.0, 1e-6));
    }

    #[test]
    fn the_709_oetf_round_trips_and_extends_past_the_range() {
        for l in [-0.5, 0.0, 0.01, 0.018, 0.18, 1.0, 2.0] {
            assert!(near(inverse_oetf709(oetf709(l)), l, 1e-12), "{l}");
        }
        assert!(near(oetf709(1.0), 1.0, 1e-12));
        assert!(near(oetf709(0.18), 0.409, 1e-3));
    }

    #[test]
    fn gamut_matrices_come_from_the_primaries() {
        let id = to_rec709_matrix(ColorSpace::Rec709);
        for (r, row) in id.iter().enumerate() {
            for (c, v) in row.iter().enumerate() {
                assert!(near(*v, if r == c { 1.0 } else { 0.0 }, 1e-9));
            }
        }
        // BT.2087's BT.2020-to-BT.709 matrix.
        let m = to_rec709_matrix(ColorSpace::Hlg);
        let expected = [
            [1.6605, -0.5876, -0.0728],
            [-0.1246, 1.1329, -0.0083],
            [-0.0182, -0.1006, 1.1187],
        ];
        for r in 0..3 {
            for c in 0..3 {
                assert!(near(m[r][c], expected[r][c], 2e-4), "{r},{c}: {}", m[r][c]);
            }
        }
        for name in ColorSpace::NAMES {
            let Some(space) = ColorSpace::parse(name) else {
                panic!("{name}");
            };
            let w = mul_vec(&to_rec709_matrix(space), [1.0, 1.0, 1.0]);
            assert!(w.iter().all(|v| near(*v, 1.0, 1e-9)), "{name}: {w:?}");
        }
    }

    #[test]
    fn log_grey_lands_on_rec709_grey() {
        for (space, grey) in [
            (ColorSpace::SLog3, slog3_encode(0.18)),
            (ColorSpace::LogC3, logc3_encode(0.18)),
            (ColorSpace::VLog, vlog_encode(0.18)),
        ] {
            let out = InputTransform::new(space).apply([grey; 3]);
            assert!(out.iter().all(|v| near(*v, oetf709(0.18), 1e-6)), "{out:?}");
        }
        let out = InputTransform::new(ColorSpace::Hlg).apply([0.75; 3]);
        assert!(out
            .iter()
            .all(|v| near(*v, oetf709(0.8 + 0.2 * (0.1f64 / 0.2).tanh()), 1e-6)));
        let rec = InputTransform::new(ColorSpace::Rec709).apply([0.3, 0.5, 0.7]);
        assert_eq!(rec, [0.3, 0.5, 0.7]);
    }
}

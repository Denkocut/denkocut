//! Components only ever ask a look for a role, so every graphic in a video
//! shares one system.

use std::fmt;
use std::path::PathBuf;

use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// An sRGB colour with straight alpha, written "#rrggbb" or "#rrggbbaa"
/// ("#rgb" and "#rgba" are read too).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, JsonSchema)]
#[schemars(with = "String")]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Color {
        Color { r, g, b, a }
    }

    pub fn parse(text: &str) -> Option<Color> {
        let hex = text.trim().strip_prefix('#')?;
        if !hex.chars().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        let digit = |i: usize| u8::from_str_radix(&hex[i..i + 1], 16).ok();
        let pair = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
        match hex.len() {
            3 | 4 => {
                let d = |i: usize| digit(i).map(|v| v * 17);
                let a = if hex.len() == 4 { d(3)? } else { 255 };
                Some(Color::rgba(d(0)?, d(1)?, d(2)?, a))
            }
            6 | 8 => {
                let a = if hex.len() == 8 { pair(6)? } else { 255 };
                Some(Color::rgba(pair(0)?, pair(2)?, pair(4)?, a))
            }
            _ => None,
        }
    }

    pub fn fade(self, opacity: f64) -> Color {
        let a = (self.a as f64 * opacity.clamp(0.0, 1.0)).round() as u8;
        Color { a, ..self }
    }

    pub(crate) fn opacity(self) -> f64 {
        self.a as f64 / 255.0
    }

    /// `t` of the way to `other`, alpha included.
    pub(crate) fn mix(self, other: Color, t: f64) -> Color {
        let t = t.clamp(0.0, 1.0);
        let c = |a: u8, b: u8| (a as f64 + (b as f64 - a as f64) * t).round() as u8;
        Color::rgba(
            c(self.r, other.r),
            c(self.g, other.g),
            c(self.b, other.b),
            c(self.a, other.a),
        )
    }

    pub(crate) fn opaque(self) -> Color {
        Color { a: 255, ..self }
    }

    /// Relative luminance, 0 to 1, ignoring alpha.
    pub(crate) fn luminance(self) -> f64 {
        let lin = |v: u8| {
            let v = v as f64 / 255.0;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * lin(self.r) + 0.7152 * lin(self.g) + 0.0722 * lin(self.b)
    }
}

impl fmt::Display for Color {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{:02x}{:02x}{:02x}", self.r, self.g, self.b)?;
        if self.a != 255 {
            write!(f, "{:02x}", self.a)?;
        }
        Ok(())
    }
}

impl Serialize for Color {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for Color {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Color, D::Error> {
        let text = String::deserialize(d)?;
        Color::parse(&text).ok_or_else(|| {
            serde::de::Error::custom(format!(
                "{text:?} isn't a colour: write #rrggbb or #rrggbbaa"
            ))
        })
    }
}

/// One type role.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Type {
    /// A bundled family ("Geist", "Geist Mono", "Instrument Serif"), a
    /// font installed on this computer, or the family in `file`.
    pub family: String,
    /// A .ttf or .otf file the family comes from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<PathBuf>,
    /// 100 to 900.
    pub weight: f64,
    /// Letter spacing, in em.
    #[serde(default)]
    pub tracking: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
#[serde(rename_all = "snake_case")]
pub enum Ground {
    /// One solid colour.
    #[default]
    Flat,
    /// Soft fields of the accent drifting slowly, with film grain.
    Gradient,
    /// Paper: a faint mottle and grain, still.
    Paper,
    /// Thin contour lines, as on a map, slowly shifting.
    Contour,
    /// Light from above the frame, slow rays turning through it, with grain:
    /// on a dark backdrop.
    Rays,
}

impl Ground {
    pub const ALL: [Ground; 5] = [
        Ground::Flat,
        Ground::Gradient,
        Ground::Paper,
        Ground::Contour,
        Ground::Rays,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Ground::Flat => "flat",
            Ground::Gradient => "gradient",
            Ground::Paper => "paper",
            Ground::Contour => "contour",
            Ground::Rays => "rays",
        }
    }

    pub fn parse(id: &str) -> Option<Ground> {
        Ground::ALL.into_iter().find(|g| g.id() == id)
    }

    pub fn is_flat(&self) -> bool {
        *self == Ground::Flat
    }
}

/// A look: what every graphic in a video is drawn with.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Look {
    /// Titles, numbers, names and quotes.
    pub display: Type,
    /// Kickers, labels and small lines.
    pub text: Type,
    /// Quotes in the display family's italic.
    #[serde(default)]
    pub italic_quotes: bool,
    /// The text colour.
    pub ink: Color,
    /// The one accent: numbers, rules, bars and quote marks.
    pub accent: Color,
    /// The plate behind the text.
    pub surface: Color,
    /// Corner radius, in pixels at 1080 lines.
    pub radius: f64,
    /// How entrances move: a CSS cubic-bezier, [x1, y1, x2, y2]. A y above 1
    /// overshoots and settles back.
    pub ease: [f64; 4],
    /// The pace: 1 is standard, higher is sooner and quicker (0.5 to 2).
    pub speed: f64,
    #[serde(default, skip_serializing_if = "Ground::is_flat")]
    pub ground: Ground,
}

pub const LOOKS: [&str; 3] = ["editorial", "punchy", "clean"];

const fn hex(r: u8, g: u8, b: u8, a: u8) -> Color {
    Color::rgba(r, g, b, a)
}

fn face(family: &str, weight: f64, tracking: f64) -> Type {
    Type {
        family: family.into(),
        file: None,
        weight,
        tracking,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pairing {
    Serif,
    Bold,
    Sans,
    Mono,
}

impl Pairing {
    pub const ALL: [Pairing; 4] = [Pairing::Serif, Pairing::Bold, Pairing::Sans, Pairing::Mono];

    pub fn id(self) -> &'static str {
        match self {
            Pairing::Serif => "serif",
            Pairing::Bold => "bold",
            Pairing::Sans => "sans",
            Pairing::Mono => "mono",
        }
    }

    pub fn parse(id: &str) -> Option<Pairing> {
        Pairing::ALL.into_iter().find(|p| p.id() == id)
    }

    fn roles(self) -> (Type, Type, bool, f64) {
        match self {
            Pairing::Serif => (
                face("Instrument Serif", 400.0, -0.005),
                face("Geist", 500.0, 0.0),
                true,
                3.0,
            ),
            Pairing::Bold => (
                face("Geist", 800.0, -0.035),
                face("Geist", 600.0, -0.005),
                false,
                14.0,
            ),
            Pairing::Sans => (
                face("Geist", 640.0, -0.025),
                face("Geist", 500.0, 0.0),
                false,
                10.0,
            ),
            Pairing::Mono => (
                face("Geist Mono", 560.0, -0.03),
                face("Geist", 500.0, 0.0),
                false,
                4.0,
            ),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motion {
    Calm,
    Snappy,
    Smooth,
}

impl Motion {
    pub const ALL: [Motion; 3] = [Motion::Calm, Motion::Snappy, Motion::Smooth];

    pub fn id(self) -> &'static str {
        match self {
            Motion::Calm => "calm",
            Motion::Snappy => "snappy",
            Motion::Smooth => "smooth",
        }
    }

    pub fn parse(id: &str) -> Option<Motion> {
        Motion::ALL.into_iter().find(|m| m.id() == id)
    }

    fn moves(self) -> ([f64; 4], f64) {
        match self {
            Motion::Calm => ([0.22, 1.0, 0.36, 1.0], 0.85),
            Motion::Snappy => ([0.34, 1.4, 0.64, 1.0], 1.35),
            Motion::Smooth => ([0.2, 0.0, 0.0, 1.0], 1.0),
        }
    }
}

impl Default for Look {
    fn default() -> Look {
        Look::from_parts(
            Pairing::Serif,
            Motion::Calm,
            hex(0xf5, 0xf1, 0xe8, 0xff),
            hex(0xe3, 0xb5, 0x5b, 0xff),
            hex(0x14, 0x11, 0x0f, 0xd6),
        )
    }
}

impl Look {
    pub fn from_parts(
        pairing: Pairing,
        motion: Motion,
        ink: Color,
        accent: Color,
        surface: Color,
    ) -> Look {
        let (display, text, italic_quotes, radius) = pairing.roles();
        let (ease, speed) = motion.moves();
        Look {
            display,
            text,
            italic_quotes,
            ink,
            accent,
            surface,
            radius,
            ease,
            speed,
            ground: Ground::Flat,
        }
    }

    pub fn built_in(id: &str) -> Option<Look> {
        Some(match id {
            "editorial" => Look {
                ground: Ground::Paper,
                ..Look::default()
            },
            "punchy" => Look {
                ground: Ground::Gradient,
                ..Look::from_parts(
                    Pairing::Bold,
                    Motion::Snappy,
                    hex(0xff, 0xff, 0xff, 0xff),
                    hex(0xff, 0xd6, 0x0a, 0xff),
                    hex(0x0a, 0x0a, 0x0a, 0xe6),
                )
            },
            "clean" => Look {
                ground: Ground::Contour,
                ..Look::from_parts(
                    Pairing::Sans,
                    Motion::Smooth,
                    hex(0x11, 0x11, 0x11, 0xff),
                    hex(0x25, 0x63, 0xeb, 0xff),
                    hex(0xff, 0xff, 0xff, 0xf2),
                )
            },
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_read_and_write_as_hex() {
        assert_eq!(
            Color::parse("#ffd60a"),
            Some(Color::rgba(255, 214, 10, 255))
        );
        assert_eq!(Color::parse("#000000e6"), Some(Color::rgba(0, 0, 0, 230)));
        assert_eq!(Color::parse(" #fa0 "), Some(Color::rgba(255, 170, 0, 255)));
        assert_eq!(Color::parse("#fa08"), Some(Color::rgba(255, 170, 0, 136)));
        for bad in ["ffd60a", "#ffd60", "#ggg", "red", "#ffd60a0", ""] {
            assert_eq!(Color::parse(bad), None, "{bad}");
        }
        assert_eq!(Color::rgba(20, 17, 15, 214).to_string(), "#14110fd6");
        assert_eq!(Color::rgba(255, 255, 255, 255).to_string(), "#ffffff");
        let json = serde_json::to_string(&Color::rgba(1, 2, 3, 4)).unwrap();
        assert_eq!(json, "\"#01020304\"");
        assert!(serde_json::from_str::<Color>("\"blue\"").is_err());
    }

    #[test]
    fn parts_are_known_by_their_ids() {
        for p in Pairing::ALL {
            assert_eq!(Pairing::parse(p.id()), Some(p));
        }
        for m in Motion::ALL {
            assert_eq!(Motion::parse(m.id()), Some(m));
        }
        assert_eq!(Pairing::parse("comic"), None);
        assert_eq!(Motion::parse("bouncy"), None);
    }

    #[test]
    fn every_built_in_look_reads_back_from_its_json() {
        for id in LOOKS {
            let look = Look::built_in(id).unwrap();
            let json = serde_json::to_value(&look).unwrap();
            assert_eq!(serde_json::from_value::<Look>(json).unwrap(), look, "{id}");
        }
        assert!(Look::built_in("brand").is_none());
    }
}

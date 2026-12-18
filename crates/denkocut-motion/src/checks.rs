//! The checks read the frames' display lists, so they see exactly what's
//! drawn.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use vello_cpu::kurbo::Rect;

use crate::apps;
use crate::draw::Seen;
use crate::look::Color;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Check {
    pub name: String,
    pub passed: bool,
    pub detail: String,
}

pub(crate) struct Sampled {
    pub t: f64,
    pub seen: Vec<Seen>,
    pub signature: u64,
}

/// The picture under a graphic isn't known: text with nothing behind it is
/// checked against mid-grey.
const PICTURE: Color = Color::rgba(128, 128, 128, 255);
/// Title-safe area: 5% in from each edge.
const SAFE: f64 = 0.05;
/// The smallest text that reads on a phone, as a share of the frame's
/// height: 26 pixels in 1920x1080, 46 in 1080x1920.
const SMALLEST: f64 = 0.024;

/// 9:16 only. A warning: the video still plays right elsewhere.
pub const CLEAR_OF_APPS: &str = "Text clear of app buttons";

fn check(name: &str, passed: bool, detail: String) -> Check {
    Check {
        name: name.into(),
        passed,
        detail,
    }
}

fn quoted(s: &Seen) -> String {
    format!("\"{}\"", s.word.text)
}

fn shown(s: &Seen) -> Option<Rect> {
    let r = s.clip.map_or(s.rect, |c| s.rect.intersect(c));
    (r.width() > 0.5 && r.height() > 0.5).then_some(r)
}

fn channel(c: u8) -> f64 {
    let s = c as f64 / 255.0;
    if s <= 0.04045 {
        s / 12.92
    } else {
        ((s + 0.055) / 1.055).powf(2.4)
    }
}

fn luminance(c: [f64; 3]) -> f64 {
    let ch = |v: f64| channel(v.round().clamp(0.0, 255.0) as u8);
    0.2126 * ch(c[0]) + 0.7152 * ch(c[1]) + 0.0722 * ch(c[2])
}

fn over(top: Color, alpha: f64, bottom: [f64; 3]) -> [f64; 3] {
    let a = alpha.clamp(0.0, 1.0);
    [
        top.r as f64 * a + bottom[0] * (1.0 - a),
        top.g as f64 * a + bottom[1] * (1.0 - a),
        top.b as f64 * a + bottom[2] * (1.0 - a),
    ]
}

/// WCAG contrast of text on what's behind it.
fn contrast_of(s: &Seen) -> f64 {
    let picture = [PICTURE.r as f64, PICTURE.g as f64, PICTURE.b as f64];
    let back = match s.backing {
        Some(b) => over(b, b.opacity(), picture),
        None => picture,
    };
    let fore = over(s.color, s.opacity, back);
    let (a, b) = (luminance(fore), luminance(back));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

pub(crate) fn run(frames: &[Sampled], (w, h): (f64, f64), seconds: f64, step: f64) -> Vec<Check> {
    // Layout checks look at frames where the graphic has entered and not yet left.
    let held: Vec<&Sampled> = frames
        .iter()
        .filter(|f| f.t >= seconds * 0.3 && f.t <= seconds * 0.85)
        .collect();
    let held = if held.is_empty() {
        frames.iter().collect()
    } else {
        held
    };

    let safe = Rect::new(
        w * SAFE - 1.0,
        h * SAFE - 1.0,
        w * (1.0 - SAFE) + 1.0,
        h * (1.0 - SAFE) + 1.0,
    );
    let outside = held.iter().find_map(|f| {
        f.seen.iter().find_map(|s| {
            let r = shown(s).filter(|_| s.opacity >= 0.5)?;
            (r.x0 < safe.x0 || r.y0 < safe.y0 || r.x1 > safe.x1 || r.y1 > safe.y1)
                .then_some((s, f.t))
        })
    });
    let inside = match outside {
        Some((s, t)) => check(
            "Text inside the frame",
            false,
            format!("{} goes past the safe area at {t:.1} s.", quoted(s)),
        ),
        None => check(
            "Text inside the frame",
            true,
            "All text stays inside the safe area, 5% in from each edge.".into(),
        ),
    };

    let covered = held.iter().find_map(|f| {
        f.seen.iter().find_map(|s| {
            let r = shown(s).filter(|_| s.opacity >= 0.5)?;
            let place = if r.y0 < h * apps::TOP - 1.0 {
                "near the top"
            } else if r.y1 > h * apps::BOTTOM + 1.0 {
                "near the bottom"
            } else if r.x1 > w * apps::RAIL + 1.0 && r.y1 > h * apps::RAIL_TOP + 1.0 {
                "at the right"
            } else {
                return None;
            };
            Some((s, place, f.t))
        })
    });
    let clear_of_apps = match covered {
        Some((s, place, t)) => check(
            CLEAR_OF_APPS,
            false,
            format!(
                "{} sits {place} at {t:.1} s, where TikTok, Reels and Shorts put their own text and buttons.",
                quoted(s)
            ),
        ),
        None => check(
            CLEAR_OF_APPS,
            true,
            "No text where phone apps put their own text and buttons.".into(),
        ),
    };

    let least = SMALLEST * h;
    let smallest = held
        .iter()
        .flat_map(|f| f.seen.iter())
        .filter(|s| s.opacity >= 0.5 && shown(s).is_some())
        .min_by(|a, b| a.size.total_cmp(&b.size));
    let big_enough = match smallest {
        Some(s) if s.size < least - 0.5 => check(
            "Text big enough",
            false,
            format!(
                "{} is {:.0} px, under {least:.0} px (2.4% of the frame's height): too small to read on a phone. Use fewer words.",
                quoted(s),
                s.size
            ),
        ),
        _ => check(
            "Text big enough",
            true,
            format!("All text is at least {least:.0} px, 2.4% of the frame's height."),
        ),
    };

    let mut worst: Option<(&Seen, f64, f64)> = None;
    for f in &held {
        for s in f
            .seen
            .iter()
            .filter(|s| s.opacity >= 0.9 && shown(s).is_some())
        {
            let ratio = contrast_of(s);
            let large = s.size >= 40.0 * h.min(w) / 1080.0
                || (s.weight >= 600.0 && s.size >= 32.0 * h.min(w) / 1080.0);
            let needed = if large { 3.0 } else { 4.5 };
            if worst.is_none_or(|(_, r, n)| ratio / needed < r / n) {
                worst = Some((s, ratio, needed));
            }
        }
    }
    let contrast = match worst {
        None => check("Contrast", true, "No text to check.".into()),
        Some((s, ratio, needed)) => {
            let r = (ratio * 10.0).floor() / 10.0;
            if ratio < needed {
                check(
                    "Contrast",
                    false,
                    format!(
                        "{} is {r}:1 against what's behind it; it needs {needed}:1.",
                        quoted(s)
                    ),
                )
            } else {
                check(
                    "Contrast",
                    true,
                    format!("Lowest is {r}:1, above the {needed}:1 it needs."),
                )
            }
        }
    };

    // Only the middle 75% of a line's height counts: tight lines touch.
    let core = |s: &Seen| {
        let r = shown(s)?;
        let hh = r.height().min(s.size * 0.75);
        let c = r.center();
        Some(Rect::from_center_size(c, (r.width(), hh)))
    };
    let mut overlap = None;
    'frames: for f in frames {
        let texts: Vec<(&Seen, Rect)> = f
            .seen
            .iter()
            .filter(|s| s.opacity >= 0.5)
            .filter_map(|s| core(s).map(|r| (s, r)))
            .collect();
        for (i, (a, ra)) in texts.iter().enumerate() {
            for (b, rb) in &texts[i + 1..] {
                let area = ra.intersect(*rb).area();
                if area > ra.area().min(rb.area()) * 0.04 {
                    overlap = Some(format!(
                        "{} overlaps {} at {:.1} s.",
                        quoted(a),
                        quoted(b),
                        f.t
                    ));
                    break 'frames;
                }
            }
        }
    }
    let overlaps = match overlap {
        Some(d) => check("No accidental overlaps", false, d),
        None => check(
            "No accidental overlaps",
            true,
            "No text runs into other text.".into(),
        ),
    };

    let (mut best, mut from, mut run_start) = (0.0, 0.0, 0);
    for i in 1..=frames.len() {
        if i == frames.len() || frames[i].signature != frames[run_start].signature {
            let still = (i - 1 - run_start) as f64 * step;
            if still > best {
                best = still;
                from = run_start as f64 * step;
            }
            run_start = i;
        }
    }
    // A graphic with no words (a mark on a picture) holds still on what's
    // under it.
    let words = frames.iter().any(|f| !f.seen.is_empty());
    let moving = if !words {
        check(
            "Something always moving",
            true,
            "No words: it holds still on the picture under it.".into(),
        )
    } else if best > 1.0 + 1e-6 {
        check(
            "Something always moving",
            false,
            format!("Nothing moves from {from:.1} s to {:.1} s.", from + best),
        )
    } else {
        check(
            "Something always moving",
            true,
            "Something moves in every second.".into(),
        )
    };
    let mut checks = vec![inside, big_enough, contrast, overlaps, moving];
    if apps::cover(w, h) {
        checks.push(clear_of_apps);
    }
    checks
}

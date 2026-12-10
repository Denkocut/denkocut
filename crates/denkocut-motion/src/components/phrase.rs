use vello_cpu::kurbo::{Point, Rect, Vec2};

use super::{Kit, Reveal};
use crate::draw::Item;
use crate::look::Color;
use crate::text::{Align, Block, Fonts};
use crate::Place;

/// How long a word takes to come up, at pace 1.
const RISE: f64 = 0.38;

pub(crate) struct Phrase {
    kit: Kit,
    block: Block,
    at: Point,
    beats: Vec<f64>,
    bars: Vec<Bar>,
    /// A word under a bar is drawn with it, not with the rest.
    marked: Vec<bool>,
    /// A soft shade behind each line, so it reads on the shot.
    shade: bool,
    pub(super) plate: Rect,
}

struct Bar {
    /// In the frame.
    rect: Rect,
    words: Vec<usize>,
    /// When it starts to sweep: once its last word is up.
    start: f64,
}

/// A word as it's matched: lower case, without the punctuation around it.
pub(crate) fn plain(word: &str) -> String {
    word.trim_matches(|c: char| !c.is_alphanumeric())
        .to_lowercase()
}

/// Which of a phrase's `words` the highlighter marks: each comma-separated
/// group in `marked` names its first run of matching words (case and the
/// punctuation around a word aside). Groups that aren't in the phrase mark
/// nothing.
pub fn marked_words(words: &[String], marked: &str) -> Vec<bool> {
    let words: Vec<String> = words.iter().map(|w| plain(w)).collect();
    let mut out = vec![false; words.len()];
    for group in marked.split(',') {
        let want: Vec<String> = group.split_whitespace().map(plain).collect();
        if want.is_empty() || want.len() > words.len() {
            continue;
        }
        if let Some(i) =
            (0..=words.len() - want.len()).find(|&i| words[i..i + want.len()] == want[..])
        {
            out[i..i + want.len()].iter_mut().for_each(|m| *m = true);
        }
    }
    out
}

impl Phrase {
    pub fn new(
        kit: Kit,
        phrase: &str,
        marked: &str,
        beats: &[f64],
        place: Place,
        fonts: &mut Fonts,
    ) -> Phrase {
        let u = kit.u;
        let room = if kit.portrait() {
            kit.width * 0.84
        } else {
            (kit.width * 0.74).min(1500.0 * u)
        };
        let mut style = kit.display(if kit.portrait() { 84.0 } else { 92.0 });
        style.leading = 1.12;
        let block = kit.fit(fonts, phrase.trim(), &style, room, Align::Center, true);
        // Just above where captions sit (higher up on a phone's frame), or
        // in the middle over a backdrop that fills the frame.
        let bottom = match place {
            Place::Full => (kit.height + block.height) / 2.0,
            _ if kit.portrait() => kit.height * 0.625,
            _ => kit.height * 0.75,
        };
        let at = Point::new((kit.width - block.width) / 2.0, bottom - block.height);
        Phrase::set(kit, block, at, marked, beats, 0.12, true)
    }

    /// `block` with its top left at `at`; its first word comes up `first`
    /// seconds in, at pace 1, when the voice gives no beat.
    pub fn set(
        kit: Kit,
        block: Block,
        at: Point,
        marked: &str,
        beats: &[f64],
        first: f64,
        shade: bool,
    ) -> Phrase {
        let beats = kit.beats(block.words.len(), beats, first, 0.09, RISE + 0.35);
        let texts: Vec<String> = block.words.iter().map(|w| w.text.clone()).collect();
        let marked = marked_words(&texts, marked);
        let size = block.size;
        let mut bars: Vec<Bar> = Vec::new();
        for (n, word) in block.words.iter().enumerate() {
            if !marked[n] {
                continue;
            }
            let baseline = word
                .runs
                .first()
                .and_then(|r| r.glyphs.first())
                .map_or(word.rect.y1 - 0.25 * size, |g| g.y as f64);
            let rect = Rect::new(
                word.rect.x0 - 0.05 * size,
                baseline - 0.8 * size,
                word.rect.x1 + 0.05 * size,
                // Below the descenders: no letter hangs out of it.
                baseline + 0.26 * size,
            ) + at.to_vec2();
            // A run of marked words on one line shares one bar.
            match bars.last_mut() {
                Some(bar)
                    if bar.words.last() == Some(&(n - 1))
                        && block.words[n - 1].line == word.line =>
                {
                    bar.rect = bar.rect.union(rect);
                    bar.words.push(n);
                }
                _ => bars.push(Bar {
                    rect,
                    words: vec![n],
                    start: 0.0,
                }),
            }
        }
        for bar in &mut bars {
            let last = bar.words.last().copied().unwrap_or(0);
            bar.start = beats[last] + kit.k(RISE * 0.8);
        }
        let pad = 0.45 * size;
        let plate = Rect::new(
            at.x - pad,
            at.y - pad * 0.5,
            at.x + block.width + pad,
            at.y + block.height + pad * 0.5,
        );
        Phrase {
            kit,
            block,
            at,
            beats,
            bars,
            marked,
            shade,
            plate,
        }
    }

    pub fn draw(&self, t: f64) -> Vec<Item> {
        let kit = &self.kit;
        let size = self.block.size;
        let mut items = vec![kit.group(t, self.plate.center(), Vec2::ZERO, 0.03)];
        // A soft shade of the surface behind each line, in with its first
        // word: the words read on a bright shot and on a dark one.
        let shade = Color {
            a: (kit.look.surface.a as f64 * 0.6).round() as u8,
            ..kit.look.surface
        };
        for (i, line) in self.block.lines.iter().enumerate() {
            let Some((first, _)) = self.block.line_words(i).next().filter(|_| self.shade) else {
                continue;
            };
            let p = kit.arrive(t, self.beats[first], 0.5).clamp(0.0, 1.0);
            if p > 0.0 {
                items.push(Item::Shadow {
                    rect: Rect::new(line.left, line.top, line.right, line.bottom)
                        .inflate(0.3 * size, 0.05 * size)
                        + self.at.to_vec2(),
                    radius: 0.5 * size,
                    blur: 0.32 * size,
                    color: shade.fade(p),
                });
            }
        }
        // The text checks read words against the shade at half its
        // strength: it's soft at its edges.
        let backing = Some(shade.fade(0.5));
        Reveal {
            block: &self.block,
            origin: self.at,
            color: kit.look.ink,
            backing,
        }
        .masked(&mut items, |i| {
            if self.marked[i] {
                0.0
            } else {
                kit.arrive(t, self.beats[i], RISE)
            }
        });
        let dark = Color {
            a: 255,
            ..kit.look.surface
        };
        for bar in &self.bars {
            let swept = kit.arrive(t, bar.start, 0.32).clamp(0.0, 1.0);
            let edge = bar.rect.x0 + bar.rect.width() * swept;
            if swept > 0.0 {
                items.push(Item::Plate {
                    rect: Rect::new(bar.rect.x0, bar.rect.y0, edge, bar.rect.y1),
                    radius: (kit.look.radius * kit.u).min(bar.rect.height() * 0.2),
                    color: kit.look.accent,
                });
            }
            for &n in &bar.words {
                let p = kit.arrive(t, self.beats[n], RISE);
                if p <= 0.0 {
                    continue;
                }
                let word = &self.block.words[n];
                let line = &self.block.lines[word.line];
                // The same mask as the other words: it rises from behind
                // its line's edge.
                let mask = Rect::new(
                    line.left - 0.15 * size,
                    line.top - 0.35 * size,
                    line.right + 0.15 * size,
                    line.bottom + 0.06 * size,
                ) + self.at.to_vec2();
                let offset =
                    self.at.to_vec2() + Vec2::new(0.0, (1.0 - p) * (line.bottom - line.top) * 1.1);
                // Ink where the bar hasn't reached, the surface where it has.
                let parts = [
                    (
                        Rect::new(edge, mask.y0, mask.x1, mask.y1),
                        kit.look.ink,
                        backing,
                    ),
                    (
                        Rect::new(mask.x0, mask.y0, edge, mask.y1),
                        dark,
                        Some(kit.look.accent),
                    ),
                ];
                for (clip, color, backing) in parts {
                    if clip.width() <= 0.0 {
                        continue;
                    }
                    items.push(Item::Clip(mask.intersect(clip)));
                    items.push(Item::Word {
                        word: word.clone(),
                        offset,
                        color,
                        backing,
                        size,
                        weight: self.block.weight,
                        decor: false,
                    });
                    items.push(Item::Pop);
                }
            }
        }
        items.push(Item::Pop);
        items
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(text: &str) -> Vec<String> {
        text.split_whitespace().map(String::from).collect()
    }

    #[test]
    fn marked_words_are_found_as_runs_in_order() {
        let phrase = words("Stop guessing. Start knowing what works");
        assert_eq!(
            marked_words(&phrase, "guessing"),
            [false, true, false, false, false, false]
        );
        assert_eq!(
            marked_words(&phrase, "what works, STOP"),
            [true, false, false, false, true, true]
        );
        // A group that isn't a run of the phrase marks nothing.
        assert_eq!(marked_words(&phrase, "works what"), [false; 6]);
        assert_eq!(marked_words(&phrase, ""), [false; 6]);
    }
}

//! Each word has its own glyphs, so a component can move every word on its
//! own. Fonts are drawn as outlines by Vello, never by the operating system's
//! text renderer, so frames match everywhere.

use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use parley::fontique::Blob;
use parley::{
    Alignment, AlignmentOptions, FontContext, FontFamily, FontFeatures, FontStyle, FontWeight,
    Layout, LayoutContext, LineHeight, PositionedLayoutItem, StyleProperty,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use vello_cpu::kurbo::Rect;
use vello_cpu::peniko::FontData;
use vello_cpu::Glyph;

use crate::look::{Color, Type};
use crate::Error;

const BUNDLED: [&[u8]; 5] = [
    include_bytes!("../fonts/Geist.ttf"),
    include_bytes!("../fonts/GeistMono.ttf"),
    include_bytes!("../fonts/InstrumentSerif-Regular.ttf"),
    include_bytes!("../fonts/InstrumentSerif-Italic.ttf"),
    include_bytes!("../fonts/Oswald.ttf"),
];

#[derive(Clone, Debug)]
pub(crate) struct Style {
    pub family: String,
    /// Pixels.
    pub size: f64,
    pub weight: f64,
    /// Letter spacing, in em.
    pub tracking: f64,
    /// Line height as a multiple of the size.
    pub leading: f64,
    pub italic: bool,
    /// Tabular figures, so counting numbers don't jitter.
    pub tabular: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct Run {
    pub font: FontData,
    pub size: f32,
    pub coords: Arc<[i16]>,
    pub glyphs: Arc<[Glyph]>,
    /// In place of its word's colour.
    pub ink: Option<Color>,
    /// Degrees, leaning right: a face with no italic of its own is slanted.
    pub slant: f32,
}

#[derive(Clone, Debug)]
pub(crate) struct Word {
    pub text: String,
    pub runs: Vec<Run>,
    /// Its box: the pen's span across, its line's ascent to descent down.
    pub rect: Rect,
    pub line: usize,
}

/// One line's box: its full height, for masks that reveal a line.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Line {
    pub top: f64,
    pub bottom: f64,
    pub left: f64,
    pub right: f64,
}

/// In the block's own coordinates (0, 0 at its top left).
#[derive(Clone, Debug, Default)]
pub(crate) struct Block {
    pub words: Vec<Arc<Word>>,
    pub lines: Vec<Line>,
    pub width: f64,
    pub height: f64,
    pub size: f64,
    pub weight: f64,
}

impl Block {
    pub fn line_words(&self, i: usize) -> impl Iterator<Item = (usize, &Arc<Word>)> {
        self.words
            .iter()
            .enumerate()
            .filter(move |(_, w)| w.line == i)
    }
}

/// Which edge of a block of text a point is: where it starts, its centre
/// or where it ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum Align {
    Start,
    Center,
    End,
}

/// The family name inside a .ttf or .otf font file, as other programs
/// (libass for captions) ask for it.
pub fn font_family(file: &Path) -> Result<String, Error> {
    Fonts::new().register(file)
}

pub(crate) struct Fonts {
    cx: FontContext,
    /// Each range's brush is its colour's place in a palette, 1 up; 0 is
    /// the word's own colour.
    layout: LayoutContext<u8>,
    files: HashMap<PathBuf, String>,
}

impl Fonts {
    pub fn new() -> Fonts {
        let mut cx = FontContext::new();
        for bytes in BUNDLED {
            cx.collection
                .register_fonts(Blob::new(Arc::new(bytes)), None);
        }
        Fonts {
            cx,
            layout: LayoutContext::new(),
            files: HashMap::new(),
        }
    }

    pub fn family(&mut self, t: &Type) -> Result<String, Error> {
        let Some(file) = &t.file else {
            return Ok(t.family.clone());
        };
        if let Some(name) = self.files.get(file) {
            return Ok(name.clone());
        }
        let name = self.register(file)?;
        self.files.insert(file.clone(), name.clone());
        Ok(name)
    }

    fn register(&mut self, file: &Path) -> Result<String, Error> {
        let ext = file
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        if ext != "ttf" && ext != "otf" {
            return Err(Error::Invalid(format!(
                "{} isn't a .ttf or .otf font file",
                file.display()
            )));
        }
        let bytes = std::fs::read(file).map_err(|source| Error::Font {
            path: file.to_path_buf(),
            source,
        })?;
        let families = self
            .cx
            .collection
            .register_fonts(Blob::new(Arc::new(bytes)), None);
        let id = families
            .first()
            .map(|(id, _)| *id)
            .ok_or_else(|| Error::Invalid(format!("{} has no fonts in it", file.display())))?;
        self.cx
            .collection
            .family_name(id)
            .map(String::from)
            .ok_or_else(|| Error::Invalid(format!("{} has no family name", file.display())))
    }

    pub fn lay_out(&mut self, text: &str, style: &Style, wrap: Option<f64>, align: Align) -> Block {
        self.lay_out_inked(text, style, wrap, align, &[])
    }

    /// As `lay_out`, each of `inks` (byte ranges of `text`) in its colour.
    pub fn lay_out_inked(
        &mut self,
        text: &str,
        style: &Style,
        wrap: Option<f64>,
        align: Align,
        inks: &[(Range<usize>, Color)],
    ) -> Block {
        self.lay_out_justified(text, style, wrap, align, inks, false)
    }

    pub fn lay_out_justified(
        &mut self,
        text: &str,
        style: &Style,
        wrap: Option<f64>,
        align: Align,
        inks: &[(Range<usize>, Color)],
        justify: bool,
    ) -> Block {
        let mut builder = self.layout.ranged_builder(&mut self.cx, text, 1.0, false);
        for (i, (range, _)) in inks.iter().enumerate().take(u8::MAX as usize) {
            builder.push(StyleProperty::Brush(i as u8 + 1), range.clone());
        }
        builder.push_default(StyleProperty::FontFamily(FontFamily::named(&style.family)));
        builder.push_default(StyleProperty::FontSize(style.size as f32));
        builder.push_default(StyleProperty::FontWeight(FontWeight::new(
            style.weight as f32,
        )));
        builder.push_default(StyleProperty::LetterSpacing(
            (style.tracking * style.size) as f32,
        ));
        builder.push_default(StyleProperty::LineHeight(LineHeight::FontSizeRelative(
            style.leading as f32,
        )));
        if style.italic {
            builder.push_default(StyleProperty::FontStyle(FontStyle::Italic));
        }
        if style.tabular {
            builder.push_default(StyleProperty::FontFeatures(FontFeatures::from(
                "\"tnum\" 1",
            )));
        }
        let mut layout: Layout<u8> = builder.build(text);
        let alignment = match align {
            _ if justify => Alignment::Justify,
            Align::Start => Alignment::Start,
            Align::Center => Alignment::Center,
            Align::End => Alignment::End,
        };
        layout.set_alignment(alignment, AlignmentOptions::default());
        layout.break_all_lines(wrap.map(|w| w as f32));
        let palette: Vec<Color> = inks.iter().map(|(_, c)| *c).collect();
        words(&layout, text, style, &palette)
    }

    /// As even in length as they can be in as few lines as `wrap` allows (a
    /// title never leaves one word alone on its last line).
    pub fn balanced(&mut self, text: &str, style: &Style, wrap: f64, align: Align) -> Block {
        let widest = self.lay_out(text, style, Some(wrap), align);
        let lines = widest.lines.len();
        if lines < 2 {
            return widest;
        }
        // Never narrower than the longest word: a word wider than the wrap
        // overflows its line, which then isn't centred with the others.
        let longest = widest
            .words
            .iter()
            .map(|w| w.rect.width())
            .fold(0.0, f64::max);
        let (mut lo, mut hi) = ((wrap / lines as f64).max(longest).min(wrap), wrap);
        let mut best = widest;
        for _ in 0..10 {
            let mid = (lo + hi) / 2.0;
            let tried = self.lay_out(text, style, Some(mid), align);
            if tried.lines.len() <= lines {
                hi = mid;
                best = tried;
            } else {
                lo = mid;
            }
        }
        best
    }
}

/// Walk a layout into words: every cluster that isn't a space joins the
/// word it touches.
fn words(layout: &Layout<u8>, text: &str, style: &Style, palette: &[Color]) -> Block {
    // Lines are aligned within the width text wraps at; a block is only as
    // wide as its longest line, so that line starts at 0.
    let shift = layout
        .lines()
        .map(|l| l.metrics().offset)
        .fold(f32::MAX, f32::min);
    let shift = if shift.is_finite() { shift } else { 0.0 };
    let mut block = Block {
        width: layout.width() as f64,
        height: layout.height() as f64,
        size: style.size,
        weight: style.weight,
        ..Block::default()
    };
    for (index, line) in layout.lines().enumerate() {
        let m = line.metrics();
        let top = m.content_block_min_coord.min(m.baseline) as f64;
        let bottom = m.content_block_max_coord.max(m.baseline) as f64;
        let first = block.words.len();
        let mut current: Option<Word> = None;
        // A run is split into a glyph run per colour, each walking the
        // run's clusters: count glyphs to take each cluster once.
        let mut last_run: Option<Range<usize>> = None;
        let mut taken = 0;
        for item in line.items() {
            let PositionedLayoutItem::GlyphRun(glyph_run) = item else {
                continue;
            };
            let run = glyph_run.run();
            if last_run.as_ref() != Some(&run.text_range()) {
                last_run = Some(run.text_range());
                taken = 0;
            }
            let (from, to) = (taken, taken + glyph_run.glyphs().count());
            taken = to;
            let mut counted = 0;
            let baseline = glyph_run.baseline();
            let mut x = glyph_run.offset() - shift;
            let coords: Arc<[i16]> = run
                .normalized_coords()
                .iter()
                .map(|c| c.to_bits())
                .collect();
            let ink = (glyph_run.style().brush as usize)
                .checked_sub(1)
                .and_then(|i| palette.get(i).copied());
            let piece = |glyphs: Vec<Glyph>| Run {
                font: run.font().clone(),
                size: run.font_size(),
                coords: coords.clone(),
                glyphs: glyphs.into(),
                ink,
                slant: run.synthesis().skew().unwrap_or(0.0),
            };
            let mut glyphs: Vec<Glyph> = Vec::new();
            for cluster in run.visual_clusters() {
                let at = counted;
                counted += cluster.glyphs().count();
                if at < from || at >= to {
                    continue;
                }
                let part = text.get(cluster.text_range()).unwrap_or_default();
                if cluster.is_space_or_nbsp() || part.chars().all(char::is_whitespace) {
                    if let Some(mut word) = current.take() {
                        if !glyphs.is_empty() {
                            word.runs.push(piece(std::mem::take(&mut glyphs)));
                        }
                        block.words.push(Arc::new(word));
                    }
                    x += cluster.glyphs().map(|g| g.advance).sum::<f32>();
                    continue;
                }
                let word = current.get_or_insert_with(|| Word {
                    text: String::new(),
                    runs: Vec::new(),
                    rect: Rect::new(x as f64, top, x as f64, bottom),
                    line: index,
                });
                word.text.push_str(part);
                for g in cluster.glyphs() {
                    glyphs.push(Glyph {
                        id: g.id,
                        x: x + g.x,
                        y: baseline + g.y,
                    });
                    x += g.advance;
                }
                word.rect.x1 = x as f64;
            }
            // A word can go on in the next run (another font, say).
            if let Some(word) = current.as_mut() {
                if !glyphs.is_empty() {
                    word.runs.push(piece(glyphs));
                }
            }
        }
        if let Some(word) = current.take() {
            block.words.push(Arc::new(word));
        }
        let on_line = &block.words[first..];
        let left = on_line.iter().map(|w| w.rect.x0).fold(f64::MAX, f64::min);
        let right = on_line.iter().map(|w| w.rect.x1).fold(f64::MIN, f64::max);
        block.lines.push(Line {
            top: (m.block_min_coord as f64).min(top),
            bottom: (m.block_max_coord as f64).max(bottom),
            left: if on_line.is_empty() { 0.0 } else { left },
            right: if on_line.is_empty() { 0.0 } else { right },
        });
    }
    block
}

#[cfg(test)]
mod tests {
    use super::*;

    fn style(family: &str, size: f64) -> Style {
        Style {
            family: family.into(),
            size,
            weight: 400.0,
            tracking: 0.0,
            leading: 1.1,
            italic: false,
            tabular: false,
        }
    }

    #[test]
    fn text_is_set_in_the_bundled_fonts_word_by_word() {
        let mut fonts = Fonts::new();
        // Each bundled file, known by its size: the family asked for, never a fallback.
        for (family, bytes) in [
            ("Geist", 169_056),
            ("Geist Mono", 171_948),
            ("Instrument Serif", 70_012),
        ] {
            let block = fonts.lay_out("Ship it today", &style(family, 100.0), None, Align::Start);
            let texts: Vec<&str> = block.words.iter().map(|w| w.text.as_str()).collect();
            assert_eq!(texts, ["Ship", "it", "today"], "{family}");
            assert_eq!(block.lines.len(), 1);
            for pair in block.words.windows(2) {
                assert!(
                    pair[1].rect.x0 > pair[0].rect.x1 + 10.0,
                    "{family}: {pair:?}"
                );
            }
            assert!(
                block
                    .words
                    .iter()
                    .all(|w| w.runs.iter().all(|r| r.font.data.len() == bytes)),
                "{family}"
            );
            assert!(
                block.width > 300.0 && block.width < 900.0,
                "{family}: {}",
                block.width
            );
        }
    }

    #[test]
    fn text_coloured_in_places_keeps_each_word_once_in_order() {
        let mut fonts = Fonts::new();
        let ink = Color::rgba(255, 0, 0, 255);
        let text = "$ npm run build";
        let b = fonts.lay_out_inked(
            text,
            &style("Geist Mono", 40.0),
            None,
            Align::Start,
            &[(0..1, ink), (6..9, ink)],
        );
        let said: Vec<_> = b.words.iter().map(|w| w.text.as_str()).collect();
        assert_eq!(said, ["$", "npm", "run", "build"]);
        assert!(
            b.words.windows(2).all(|w| w[0].rect.x1 < w[1].rect.x0),
            "left to right, apart"
        );
        let inks: Vec<_> = b.words.iter().map(|w| w.runs[0].ink).collect();
        assert_eq!(inks, [Some(ink), None, Some(ink), None]);
    }

    #[test]
    fn centred_text_is_centred_on_its_own_width() {
        let mut fonts = Fonts::new();
        let block = fonts.lay_out(
            "One line",
            &style("Geist", 60.0),
            Some(1600.0),
            Align::Center,
        );
        let line = block.lines[0];
        assert!(
            line.left.abs() < 1.0,
            "starts at the block's left: {}",
            line.left
        );
        assert!(
            (line.right - block.width).abs() < 1.0,
            "{} vs {}",
            line.right,
            block.width
        );
        let two = fonts.lay_out(
            "A much longer first line and a short one",
            &style("Geist", 60.0),
            Some(900.0),
            Align::Center,
        );
        let (a, b) = (two.lines[0], two.lines[1]);
        let mid = |l: Line| (l.left + l.right) / 2.0;
        assert!(
            (mid(a) - mid(b)).abs() < 1.0,
            "both lines share a centre: {} {}",
            mid(a),
            mid(b)
        );
        assert!((mid(a) - two.width / 2.0).abs() < 1.0);
        let three = fonts.balanced(
            "Collect testimonials that sell",
            &style("Instrument Serif", 100.0),
            560.0,
            Align::Center,
        );
        assert_eq!(three.lines.len(), 3);
        for l in &three.lines {
            assert!(
                (mid(*l) - three.width / 2.0).abs() < 1.0,
                "{:?} in {}",
                three.lines,
                three.width
            );
        }
    }

    #[test]
    fn wrapped_text_breaks_into_lines_and_balancing_evens_them() {
        let mut fonts = Fonts::new();
        let s = style("Geist", 80.0);
        let text = "Editing is the selling point of the whole app";
        let wide = fonts.lay_out(text, &s, Some(1400.0), Align::Center);
        assert_eq!(wide.lines.len(), 2);
        let balanced = fonts.balanced(text, &s, 1400.0, Align::Center);
        assert_eq!(balanced.lines.len(), 2);
        let spread = |b: &Block| {
            let w: Vec<f64> = b.lines.iter().map(|l| l.right - l.left).collect();
            (w[0] - w[1]).abs()
        };
        assert!(
            spread(&balanced) < spread(&wide),
            "{} vs {}",
            spread(&balanced),
            spread(&wide)
        );
        // The second line sits one line height (1.1 x 80 px) below the first.
        let advance = balanced.lines[1].top - balanced.lines[0].top;
        assert!((advance - 88.0).abs() < 1.0, "{advance}");
    }
}

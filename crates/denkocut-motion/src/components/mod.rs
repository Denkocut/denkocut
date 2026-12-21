//! Every component shares one motion language: a plate settles in, words rise into place from behind their line's edge one
//! after another, the whole graphic drifts very slightly while it holds,
//! and it leaves quicker than it came.

mod arrange;
mod art;
mod chart;
mod compare;
mod drawing;
mod flow;
mod icon;
mod list;
mod lower;
mod mark;
mod phrase;
mod quote;
mod stage;
mod stat;
mod title;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use vello_cpu::kurbo::{Affine, Point, Rect, Vec2};

use crate::draw::Item;
use crate::ease::{progress, Ease};
use crate::look::{Color, Ground, Look, Type};
use crate::text::{Align, Block, Fonts, Style};
use crate::{Error, Graphic, Place};
pub use art::art_names;
use chart::Chart;
pub use chart::{chart_value, Bar};
pub use drawing::{
    Bend, Clip, Drawing, Enter, Font, Glow, Gradient, NodeShape, Part as DrawingPart, Repeat, Side,
    Step,
};
pub use icon::icon_names;
use list::List;
use lower::Lower;
pub use phrase::marked_words;
use stat::Stat;

/// What a graphic shows. Text is at most a few words: graphics land on
/// what the speaker says, they don't repeat it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "component", rename_all = "snake_case")]
pub enum Scene {
    /// A number that counts up to its value ("40%", "$1.2M", "10,000
    /// users"), with a label under it and a bar that fills to it.
    Stat {
        value: String,
        #[serde(default)]
        label: String,
    },
    /// A title on a centred card, with an optional kicker above it and an
    /// optional icon above that.
    Title {
        title: String,
        #[serde(default)]
        kicker: String,
        /// An icon's name (`icon_names`), or none.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        icon: String,
    },
    /// A lower third: a name and a role, bottom left.
    Lower {
        name: String,
        #[serde(default)]
        role: String,
    },
    /// A quote, word by word as if spoken, with who said it.
    Quote {
        quote: String,
        #[serde(default)]
        who: String,
    },
    /// A key phrase on the picture, with no plate: its words come up as
    /// they're said, and the words to mark get the highlighter.
    Phrase {
        phrase: String,
        /// The words to mark, as written in the phrase; comma-separated
        /// runs ("guessing, what works").
        #[serde(default)]
        marked: String,
        /// When each word comes up, in seconds from the start (the engine
        /// times them to the voice); none: one after another.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        beats: Vec<f64>,
    },
    /// Points that come up one by one, numbered (or each with its icon),
    /// under an optional title.
    List {
        items: Vec<String>,
        #[serde(default)]
        title: String,
        /// An icon for each point, or one for all; none: numbered.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        icons: Vec<String>,
        /// When each point comes up, in seconds from the start (the engine
        /// times them to the voice); none: one after another.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        beats: Vec<f64>,
    },
    /// The highlighter over part of the picture under it.
    Mark {
        /// The box to mark: x, y, width and height as fractions of the
        /// frame.
        area: [f64; 4],
    },
    /// How something works: 2 to 4 steps joined by arrows, each an icon (or
    /// its number) and a few words, coming up as they're said.
    Flow {
        steps: Vec<String>,
        /// An icon for each step, or one for all; none: numbered.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        icons: Vec<String>,
        #[serde(default)]
        title: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        beats: Vec<f64>,
    },
    /// A before and an after, an arrow between them; the after lands as
    /// it's said.
    Compare {
        before: String,
        after: String,
        /// Their labels ("Before" and "After" when left empty).
        #[serde(default)]
        labels: [String; 2],
        /// An icon for each side, or one for both; none: no icons.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        icons: Vec<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        beats: Vec<f64>,
    },
    /// 2 to 6 bars on one scale from zero, each growing as it's said; the
    /// last is the answer.
    Chart {
        bars: Vec<Bar>,
        #[serde(default)]
        title: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        beats: Vec<f64>,
    },
    /// A set that fills the frame for the speaker to stand in front of (the
    /// engine cuts them out of the shot): a headline, its words to mark
    /// with the highlighter, and an illustration, on the side away from
    /// the speaker, with a disc of the accent where they stand.
    Stage {
        headline: String,
        /// As a key phrase's.
        #[serde(default)]
        marked: String,
        /// An illustration's name (`art_names`).
        art: String,
        /// When each word of the headline comes up, in seconds from the
        /// start; none: one after another.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        beats: Vec<f64>,
    },
    /// A picture drawn part by part, for what no other component shows: a
    /// diagram, a callout, a build of shapes and words.
    Drawing(Drawing),
}

/// Its text is laid out once, so each frame only places things.
pub(crate) struct Component {
    part: Part,
    place: Place,
    kit: Kit,
}

enum Part {
    Stat(stat::Stat),
    Title(title::Title),
    Lower(lower::Lower),
    Quote(quote::Quote),
    Phrase(phrase::Phrase),
    List(list::List),
    Mark(mark::Mark),
    Flow(flow::Flow),
    Compare(compare::Compare),
    Chart(chart::Chart),
    Stage(stage::Stage),
    Drawing(drawing::Drawn),
}

impl Component {
    pub fn new(g: &Graphic, fonts: &mut Fonts) -> Result<Component, Error> {
        let kit = Kit::new(g, fonts)?;
        let part = match &g.scene {
            Scene::Stat { value, label } => {
                Part::Stat(stat::Stat::new(kit.clone(), value, label, fonts))
            }
            Scene::Title {
                title,
                kicker,
                icon,
            } => {
                let icon = icon::icons(std::slice::from_ref(icon), 1)?.remove(0);
                Part::Title(title::Title::new(kit.clone(), title, kicker, icon, fonts))
            }
            Scene::Lower { name, role } => {
                Part::Lower(lower::Lower::new(kit.clone(), name, role, fonts))
            }
            Scene::Quote { quote, who } => {
                Part::Quote(quote::Quote::new(kit.clone(), quote, who, fonts))
            }
            Scene::Phrase {
                phrase,
                marked,
                beats,
            } => Part::Phrase(phrase::Phrase::new(
                kit.clone(),
                phrase,
                marked,
                beats,
                g.place,
                fonts,
            )),
            Scene::List {
                items,
                title,
                icons,
                beats,
            } => {
                let icons = icon::icons(icons, items.len())?;
                Part::List(list::List::new(
                    kit.clone(),
                    items,
                    title,
                    icons,
                    beats,
                    fonts,
                ))
            }
            Scene::Mark { area } => Part::Mark(mark::Mark::new(kit.clone(), *area)),
            Scene::Flow {
                steps,
                icons,
                title,
                beats,
            } => Part::Flow(flow::Flow::new(
                kit.clone(),
                steps,
                icons,
                title,
                beats,
                fonts,
            )?),
            Scene::Compare {
                before,
                after,
                labels,
                icons,
                beats,
            } => Part::Compare(compare::Compare::new(
                kit.clone(),
                before,
                after,
                [&labels[0], &labels[1]],
                icons,
                beats,
                fonts,
            )?),
            Scene::Chart { bars, title, beats } => {
                Part::Chart(chart::Chart::new(kit.clone(), bars, title, beats, fonts)?)
            }
            Scene::Stage {
                headline,
                marked,
                art,
                beats,
            } => Part::Stage(stage::Stage::new(
                kit.clone(),
                headline,
                marked,
                art,
                beats,
                g.place,
                fonts,
            )?),
            Scene::Drawing(d) => {
                Part::Drawing(drawing::Drawn::new(kit.clone(), d, g.place, fonts)?)
            }
        };
        Ok(Component {
            part,
            place: g.place,
            kit,
        })
    }

    pub fn plate(&self) -> Rect {
        match &self.part {
            Part::Stat(c) => c.plate,
            Part::Title(c) => c.plate,
            Part::Lower(c) => c.plate,
            Part::Quote(c) => c.plate,
            Part::Phrase(c) => c.plate,
            Part::List(c) => c.plate,
            Part::Mark(c) => c.plate,
            Part::Flow(c) => c.plate,
            Part::Compare(c) => c.plate,
            Part::Chart(c) => c.plate,
            Part::Stage(c) => c.plate,
            Part::Drawing(c) => c.plate,
        }
    }

    pub fn draw(&self, t: f64, fonts: &mut Fonts) -> Vec<Item> {
        let items = match &self.part {
            Part::Stat(c) => c.draw(t, fonts),
            Part::Title(c) => c.draw(t),
            Part::Lower(c) => c.draw(t),
            Part::Quote(c) => c.draw(t),
            Part::Phrase(c) => c.draw(t),
            Part::List(c) => c.draw(t),
            Part::Mark(c) => c.draw(t),
            Part::Flow(c) => c.draw(t),
            Part::Compare(c) => c.draw(t),
            Part::Chart(c) => c.draw(t, fonts),
            Part::Stage(c) => c.draw(t),
            Part::Drawing(c) => c.draw(t, fonts),
        };
        let kit = &self.kit;
        match (self.place, &self.part) {
            // Mirrored across the frame: the plate's left edge goes where
            // its right edge was. Inside, it reads as before.
            (Place::Right, Part::Stat(Stat { plate, .. }))
            | (Place::Right, Part::Lower(Lower { plate, .. }))
            | (Place::Right, Part::List(List { plate, .. }))
            | (Place::Right, Part::Chart(Chart { plate, .. })) => {
                let dx = kit.width - plate.x1 - plate.x0;
                let mut out = vec![Item::Group {
                    transform: Affine::translate(Vec2::new(dx, 0.0)),
                    opacity: 1.0,
                }];
                out.extend(items);
                out.push(Item::Pop);
                out
            }
            (Place::Moved { dx, dy }, _) => {
                let shift = Vec2::new(
                    dx as f64 / 1000.0 * kit.width,
                    dy as f64 / 1000.0 * kit.height,
                );
                let mut out = vec![Item::Group {
                    transform: Affine::translate(shift),
                    opacity: 1.0,
                }];
                out.extend(items);
                out.push(Item::Pop);
                out
            }
            (Place::Full, _) => {
                // The look's surface, made solid, fills the frame: in with
                // the plate, out with the exit.
                let shown = kit.enter(t, 0.0, 0.3).clamp(0.0, 1.0) * (1.0 - kit.exit(t));
                let solid = Color {
                    a: 255,
                    ..kit.look.surface
                };
                let frame = Rect::new(0.0, 0.0, kit.width, kit.height);
                let mut out = vec![
                    Item::Plate {
                        rect: frame,
                        radius: 0.0,
                        color: solid.fade(shown),
                    },
                    kit.ground(kit.look.ground, solid, frame, t, shown),
                ];
                out.extend(items);
                out
            }
            (Place::Behind { .. }, _) => {
                // Dimmed, the room keeps the words readable even over a bright window.
                let shown = kit.enter(t, 0.0, 0.5).clamp(0.0, 1.0) * (1.0 - kit.exit(t));
                let dim = Color {
                    a: 255,
                    ..kit.look.surface
                };
                let (w, h) = (kit.width, kit.height);
                let mut out = vec![Item::Plate {
                    rect: Rect::new(0.0, 0.0, w, h),
                    radius: 0.0,
                    color: dim.fade(ROOM_DIM * shown),
                }];
                // A lens-like falloff at the edges draws the eye to the speaker and the words.
                let reach = 0.22 * w.max(h);
                for edge in [
                    Rect::new(-reach, -reach, 0.0, h + reach),
                    Rect::new(w, -reach, w + reach, h + reach),
                    Rect::new(-reach, -reach, w + reach, 0.0),
                    Rect::new(-reach, h, w + reach, h + reach),
                ] {
                    out.push(Item::Shadow {
                        rect: edge,
                        radius: 0.0,
                        blur: reach * 0.5,
                        color: Color {
                            r: 0,
                            g: 0,
                            b: 0,
                            a: 255,
                        }
                        .fade(0.55 * shown),
                    });
                }
                out.extend(items);
                out
            }
            _ => items,
        }
    }
}

pub(crate) const ROOM_DIM: f64 = 0.62;

/// How long a graphic takes to leave at a look's pace: about half as long
/// as an entrance, and never more than a quarter of the graphic.
pub(crate) fn exit_length(speed: f64, seconds: f64) -> f64 {
    (0.34 / speed.clamp(0.5, 2.0)).min(seconds / 4.0)
}

#[derive(Clone, Debug)]
pub(crate) struct Kit {
    pub look: Look,
    pub width: f64,
    pub height: f64,
    /// One unit: a pixel at 1080 lines, so a graphic scales to any frame
    /// (more on a tall frame). Small text is never under 30 units.
    pub u: f64,
    pub seconds: f64,
    pub fps: f64,
    pub display: String,
    pub text: String,
    ease: Ease,
}

impl Kit {
    pub(crate) fn new(g: &Graphic, fonts: &mut Fonts) -> Result<Kit, Error> {
        let (width, height) = (g.width as f64, g.height as f64);
        Ok(Kit {
            display: fonts.family(&g.look.display)?,
            text: fonts.family(&g.look.text)?,
            look: g.look.clone(),
            width,
            height,
            // A tall frame is watched on a phone held upright, where its
            // height sets how big text looks: everything is drawn larger
            // there (1.58 times in 9:16, 1.2 in 4:5), by less than the
            // height's share so the widest words still fit across.
            u: width.min(height) / 1080.0 * (height / width).max(1.0).powf(0.8),
            seconds: g.seconds,
            fps: g.fps.max(1) as f64,
            ease: Ease::new(g.look.ease),
        })
    }

    /// The time of the frame `t` falls in: what changes once a frame (a
    /// count) holds still across a frame's motion blur.
    pub fn on_frame(&self, t: f64) -> f64 {
        (t * self.fps).round() / self.fps
    }

    pub fn portrait(&self) -> bool {
        self.height > self.width
    }

    /// Seconds at the look's pace (`k(0.4)` is 0.4 s at pace 1).
    pub fn k(&self, seconds: f64) -> f64 {
        seconds / self.look.speed.clamp(0.5, 2.0)
    }

    /// `start` and `length` are at pace 1. Can pass 1 for a moment with a
    /// look that overshoots.
    pub fn enter(&self, t: f64, start: f64, length: f64) -> f64 {
        self.ease.at(progress(t, self.k(start), self.k(length)))
    }

    /// An entrance that starts at `at` seconds exactly (a beat of the voice,
    /// which the look's pace doesn't move) and takes `length` at its pace.
    pub fn arrive(&self, t: f64, at: f64, length: f64) -> f64 {
        self.ease.at(progress(t, at, self.k(length)))
    }

    pub fn eased(&self, p: f64) -> f64 {
        self.ease.at(p)
    }

    /// When each of `n` things arrives: on its beat of the voice when the
    /// engine gave one, else one after another `step` seconds apart (at the
    /// look's pace) from `first`, or from the beat before. Never before the
    /// start or after `rise` seconds before the graphic leaves, and never
    /// before the one before.
    pub fn beats(&self, n: usize, given: &[f64], first: f64, step: f64, rise: f64) -> Vec<f64> {
        let latest =
            (self.seconds - exit_length(self.look.speed, self.seconds) - self.k(rise)).max(0.0);
        let mut out: Vec<f64> = Vec::with_capacity(n);
        for i in 0..n {
            let at = match (given.get(i), out.last()) {
                (Some(b), _) if b.is_finite() => *b,
                (_, Some(before)) => before + self.k(step),
                (_, None) => self.k(first),
            };
            let floor = out.last().copied().unwrap_or(0.0);
            out.push(at.clamp(floor, latest.max(floor)));
        }
        out
    }

    /// 0 until the exit starts, then 0..1. Exits accelerate away.
    pub fn exit(&self, t: f64) -> f64 {
        let length = exit_length(self.look.speed, self.seconds);
        Ease::IN.at(progress(t, self.seconds - length, length))
    }

    /// 0..1 across the whole graphic, for slow drifts while it holds.
    pub fn hold(&self, t: f64) -> f64 {
        (t / self.seconds).clamp(0.0, 1.0)
    }

    pub fn display(&self, size: f64) -> Style {
        self.style(&self.look.display, &self.display, size)
    }

    pub fn body(&self, size: f64) -> Style {
        self.style(&self.look.text, &self.text, size)
    }

    pub fn mono(&self, size: f64) -> Style {
        Style {
            family: "Geist Mono".into(),
            tracking: 0.0,
            leading: 1.3,
            ..self.style(&self.look.text, "", size)
        }
    }

    fn style(&self, role: &Type, family: &str, size: f64) -> Style {
        Style {
            family: family.to_string(),
            size: size * self.u,
            weight: role.weight.clamp(100.0, 900.0),
            tracking: role.tracking.clamp(-0.1, 0.3),
            leading: 1.15,
            italic: false,
            tabular: false,
        }
    }

    /// Made smaller if one word alone is wider than `wrap`, so a long name
    /// never runs off the frame.
    pub fn fit(
        &self,
        fonts: &mut Fonts,
        text: &str,
        style: &Style,
        wrap: f64,
        align: Align,
        balanced: bool,
    ) -> Block {
        let set = |fonts: &mut Fonts, style: &Style| {
            if balanced {
                fonts.balanced(text, style, wrap, align)
            } else {
                fonts.lay_out(text, style, Some(wrap), align)
            }
        };
        let mut block = set(fonts, style);
        let widest = block
            .words
            .iter()
            .map(|w| w.rect.width())
            .fold(0.0, f64::max);
        if widest > wrap && widest > 0.0 {
            let smaller = Style {
                size: style.size * wrap / widest * 0.98,
                ..style.clone()
            };
            block = set(fonts, &smaller);
        }
        block
    }

    pub fn plate(&self, items: &mut Vec<Item>, rect: Rect, opacity: f64) {
        let radius = (self.look.radius * self.u).min(rect.height() / 2.0);
        items.push(Item::Shadow {
            rect: rect + Vec2::new(0.0, 18.0 * self.u),
            radius: radius + 8.0 * self.u,
            blur: 30.0 * self.u,
            color: Color::rgba(0, 0, 0, 72).fade(opacity),
        });
        items.push(Item::Plate {
            rect,
            radius,
            color: self.look.surface.fade(opacity),
        });
    }

    pub fn ground(&self, kind: Ground, base: Color, area: Rect, t: f64, opacity: f64) -> Item {
        Item::Ground(std::sync::Arc::new(crate::ground::Spec {
            kind,
            base,
            accent: self.look.accent,
            ink: self.look.ink,
            area,
            t,
            frame: (t * self.fps).round().max(0.0) as u64,
            opacity,
        }))
    }

    /// Close it with `Item::Pop`.
    pub fn group(&self, t: f64, centre: Point, drift: Vec2, grow: f64) -> Item {
        let hold = self.hold(t);
        let e = self.exit(t);
        let scale = 1.0 + grow * hold;
        let transform = Affine::translate(drift * hold + Vec2::new(0.0, -16.0 * self.u * e))
            * Affine::scale_about(scale, centre);
        Item::Group {
            transform,
            opacity: 1.0 - e,
        }
    }
}

/// Text as it's revealed: each line masked to its own box, each word
/// rising into place from below its line's edge as its progress goes
/// from 0 to 1 (`at` gives a word's progress from its index).
pub(crate) struct Reveal<'a> {
    pub block: &'a Block,
    pub origin: Point,
    pub color: Color,
    pub backing: Option<Color>,
}

impl Reveal<'_> {
    pub fn masked(&self, items: &mut Vec<Item>, at: impl Fn(usize) -> f64) {
        let size = self.block.size;
        for (i, line) in self.block.lines.iter().enumerate() {
            let height = line.bottom - line.top;
            // Room above for a look that overshoots, and to the sides for
            // letters that reach past their advance.
            let mask = Rect::new(
                line.left - 0.15 * size,
                line.top - 0.35 * size,
                line.right + 0.15 * size,
                line.bottom + 0.06 * size,
            ) + self.origin.to_vec2();
            let words: Vec<_> = self
                .block
                .line_words(i)
                .filter(|(n, _)| at(*n) > 0.0)
                .collect();
            if words.is_empty() {
                continue;
            }
            items.push(Item::Clip(mask));
            for (n, word) in words {
                let p = at(n);
                items.push(Item::Word {
                    word: word.clone(),
                    offset: self.origin.to_vec2() + Vec2::new(0.0, (1.0 - p) * height * 1.1),
                    color: self.color,
                    backing: self.backing,
                    size,
                    weight: self.block.weight,
                    decor: false,
                });
            }
            items.push(Item::Pop);
        }
    }

    /// Words fading up into place without a mask (softer: a quote being
    /// spoken), `rise` units below their place at the start.
    pub fn soft(&self, items: &mut Vec<Item>, rise: f64, at: impl Fn(usize) -> f64) {
        for (n, word) in self.block.words.iter().enumerate() {
            let p = at(n);
            if p <= 0.0 {
                continue;
            }
            items.push(Item::Word {
                word: word.clone(),
                offset: self.origin.to_vec2() + Vec2::new(0.0, (1.0 - p) * rise),
                color: self.color.fade(p.min(1.0)),
                backing: self.backing,
                size: self.block.size,
                weight: self.block.weight,
                decor: false,
            });
        }
    }
}

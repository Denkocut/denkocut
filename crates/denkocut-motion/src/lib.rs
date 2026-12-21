//! Every frame is a pure function of its time, so the preview, the export
//! and the checks all see the same pixels. This crate never touches a project.

pub mod apps;
mod checks;
mod code;
mod components;
mod draw;
mod ease;
mod ground;
mod icons;
mod look;
mod picture;
mod text;
mod vector;

use std::collections::BTreeMap;
use std::io;
use std::path::PathBuf;
use std::sync::{mpsc, Condvar, Mutex};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use vello_cpu::peniko::ImageAlphaType;
use vello_cpu::{Pixmap, RenderContext, Resources};

pub use checks::{Check, CLEAR_OF_APPS};
pub use components::{
    art_names, chart_value, icon_names, marked_words, Bar, Bend, Clip, Drawing, DrawingPart, Enter,
    Font, Glow, Gradient, NodeShape, Repeat, Scene, Side, Step,
};
pub use look::{Color, Ground, Look, Motion, Pairing, Type, LOOKS};
pub use text::{font_family, Align};

/// Bump it when the same [`Graphic`] would draw differently, so frames
/// cached by an older version are drawn again.
pub const RENDERER: u32 = 10;

use components::Component;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Invalid(String),
    #[error("couldn't read the font {}: {source}", path.display())]
    Font { path: PathBuf, source: io::Error },
    #[error("couldn't write a frame: {0}")]
    Write(#[from] io::Error),
}

/// Everything that decides a graphic's frames.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Graphic {
    pub scene: Scene,
    pub look: Look,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub seconds: f64,
    /// Where it sits: the engine moves it off the speaker's face.
    #[serde(default, skip_serializing_if = "Place::is_usual")]
    pub place: Place,
    /// For a graphic behind the speaker: where the speaker is in each of
    /// its frames, as the engine works it out (the engine cuts them out of
    /// the drawn frames). The renderer doesn't read it; it's here so a
    /// render made for other footage or framing is never reused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cut: Option<String>,
}

/// Where a graphic sits in the frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    /// Where its component puts it: a stat, a list or a lower third on the
    /// left, a title or a quote on a centred card, a key phrase across the
    /// lower middle, a mark on its box, a stage's headline on the left.
    #[default]
    Usual,
    /// A stat, a list or a lower third on the right instead; a stage's
    /// headline and illustration on the right, the speaker on the left.
    Right,
    /// Over a backdrop that fills the frame, so nothing behind it shows.
    /// The engine no longer chooses it: it hides the speaker.
    Full,
    /// Moved from where its component puts it by `dx` and `dy`, in
    /// thousandths of the frame's width and height: off the speaker's face
    /// and the captions, at its own size.
    Moved { dx: i32, dy: i32 },
    /// In the room behind the speaker, who is cut out to stand in front: the
    /// room dims and a key phrase is set across it, as large as it fits,
    /// keeping off their head and shoulders where it can. `x`, `y`, `w`
    /// and `h` are their face, in thousandths of the frame.
    Behind { x: i32, y: i32, w: i32, h: i32 },
    /// A drawing in one part of the frame, the speaker in the rest: it
    /// slides in from the frame's edge as the shot moves aside. `x`, `y`,
    /// `w` and `h` are that part, in thousandths of the frame.
    Beside { x: i32, y: i32, w: i32, h: i32 },
}

impl Place {
    pub fn is_usual(&self) -> bool {
        *self == Place::Usual
    }
}

impl Graphic {
    pub fn frames(&self) -> u64 {
        (self.seconds * self.fps as f64).round().max(1.0) as u64
    }

    pub fn size_at(&self, scale: f64) -> (u32, u32) {
        let scale = scale.clamp(0.05, 1.0);
        let side = |n: u32| ((n as f64 * scale).round() as u32).max(1);
        (side(self.width), side(self.height))
    }

    /// The frame where everything is on screen: the last one before it
    /// starts to leave.
    pub fn shown(&self) -> u64 {
        let leaves = self.seconds - components::exit_length(self.look.speed, self.seconds);
        let frame = (leaves * self.fps as f64).floor() as u64;
        frame.saturating_sub(1).min(self.frames() - 1)
    }

    fn validate(&self) -> Result<(), Error> {
        let bad = |what: &str| Err(Error::Invalid(what.into()));
        if !(16..=8192).contains(&self.width) || !(16..=8192).contains(&self.height) {
            return bad("a graphic is 16 to 8192 pixels wide and high");
        }
        if !(1..=120).contains(&self.fps) {
            return bad("a graphic plays at 1 to 120 frames a second");
        }
        if !self.seconds.is_finite() || !(0.5..=60.0).contains(&self.seconds) {
            return bad("a graphic lasts 0.5 to 60 seconds");
        }
        Ok(())
    }
}

/// One frame: RGBA, straight (not premultiplied) alpha, row by row.
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Frame {
    pub fn png(&self) -> io::Result<Vec<u8>> {
        let mut out = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut out, self.width, self.height);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            encoder.set_compression(png::Compression::Fast);
            let mut writer = encoder.write_header().map_err(io::Error::other)?;
            writer
                .write_image_data(&self.rgba)
                .map_err(io::Error::other)?;
            writer.finish().map_err(io::Error::other)?;
        }
        Ok(out)
    }

    pub fn tiled(frames: &[Frame], columns: usize, gap: u32, background: [u8; 3]) -> Frame {
        let columns = columns.clamp(1, frames.len().max(1));
        let rows = frames.len().div_ceil(columns).max(1);
        let tw = frames.iter().map(|f| f.width).max().unwrap_or(1);
        let th = frames.iter().map(|f| f.height).max().unwrap_or(1);
        let width = columns as u32 * tw + (columns as u32 + 1) * gap;
        let height = rows as u32 * th + (rows as u32 + 1) * gap;
        let mut rgba: Vec<u8> =
            [background[0], background[1], background[2], 255].repeat((width * height) as usize);
        for (i, f) in frames.iter().enumerate() {
            let x0 = gap + (i % columns) as u32 * (tw + gap);
            let y0 = gap + (i / columns) as u32 * (th + gap);
            for y in 0..f.height {
                for x in 0..f.width {
                    let from = ((y * f.width + x) * 4) as usize;
                    let to = (((y0 + y) * width + x0 + x) * 4) as usize;
                    let a = f.rgba[from + 3] as u32;
                    for c in 0..3 {
                        let over = f.rgba[from + c] as u32 * a + rgba[to + c] as u32 * (255 - a);
                        rgba[to + c] = (over / 255) as u8;
                    }
                }
            }
        }
        Frame {
            width,
            height,
            rgba,
        }
    }
}

#[derive(Default)]
struct Queue {
    next: u64,
    written: u64,
    stopped: bool,
}

/// Draws graphics. Keep one and reuse it: it holds the fonts.
pub struct Renderer {
    fonts: text::Fonts,
    resources: Resources,
    shadows: draw::Shadows,
    /// Kept between frames of the same size.
    ctx: Option<RenderContext>,
    ready: Option<(Graphic, Component)>,
}

impl Default for Renderer {
    fn default() -> Self {
        Renderer::new()
    }
}

impl Renderer {
    pub fn new() -> Renderer {
        Renderer {
            fonts: text::Fonts::new(),
            resources: Resources::new(),
            shadows: draw::Shadows::default(),
            ctx: None,
            ready: None,
        }
    }

    fn take(&mut self, g: &Graphic) -> Result<Component, Error> {
        match self.ready.take() {
            Some((same, c)) if same == *g => Ok(c),
            _ => {
                g.validate()?;
                Component::new(g, &mut self.fonts)
            }
        }
    }

    /// As fractions of its frame: (left, top, right, bottom).
    pub fn plate(&mut self, g: &Graphic) -> Result<(f64, f64, f64, f64), Error> {
        let c = self.take(g)?;
        let r = c.plate();
        self.ready = Some((g.clone(), c));
        let (w, h) = (g.width as f64, g.height as f64);
        Ok((r.x0 / w, r.y0 / h, r.x1 / w, r.y1 / h))
    }

    /// A preview draws at a smaller `scale`; the layout doesn't change.
    pub fn frame(&mut self, g: &Graphic, t: f64, scale: f64) -> Result<Frame, Error> {
        let c = self.take(g)?;
        let frame = self.shot(&c, g, t, scale.clamp(0.05, 1.0)).0;
        self.ready = Some((g.clone(), c));
        Ok(frame)
    }

    /// The checks are of the graphic at its own size. Frames are drawn on
    /// several threads and handed over in order, a few at a time.
    pub fn render(
        &mut self,
        g: &Graphic,
        scale: f64,
        mut out: impl FnMut(&Frame) -> io::Result<()>,
    ) -> Result<Vec<Check>, Error> {
        g.validate()?;
        let scale = scale.clamp(0.05, 1.0);
        let frames = g.frames();
        let step = 1.0 / g.fps as f64;
        let workers = std::thread::available_parallelism()
            .map_or(1, |n| n.get())
            .clamp(1, 8);
        // Frames drawn but not yet handed over stay this few.
        let window = workers as u64 * 2;
        let queue = Mutex::new(Queue::default());
        let turn = Condvar::new();
        let mut sampled = Vec::with_capacity(frames as usize);
        std::thread::scope(|scope| -> Result<(), Error> {
            let (tx, rx) = mpsc::channel::<(u64, Result<(Frame, checks::Sampled), Error>)>();
            for _ in 0..workers {
                let (tx, queue, turn) = (tx.clone(), &queue, &turn);
                scope.spawn(move || {
                    let mut r = Renderer::new();
                    let c = match Component::new(g, &mut r.fonts) {
                        Ok(c) => c,
                        Err(e) => {
                            let _ = tx.send((0, Err(e)));
                            return;
                        }
                    };
                    loop {
                        let i = {
                            let mut q = queue.lock().unwrap_or_else(|e| e.into_inner());
                            while !q.stopped && q.next < frames && q.next >= q.written + window {
                                q = turn.wait(q).unwrap_or_else(|e| e.into_inner());
                            }
                            if q.stopped || q.next >= frames {
                                return;
                            }
                            q.next += 1;
                            q.next - 1
                        };
                        let t = i as f64 * step;
                        let (frame, items) = r.shot(&c, g, t, scale);
                        let seen = checks::Sampled {
                            t,
                            seen: draw::seen(&items),
                            signature: draw::signature(&items),
                        };
                        if tx.send((i, Ok((frame, seen)))).is_err() {
                            return;
                        }
                    }
                });
            }
            drop(tx);
            let stop = || {
                queue.lock().unwrap_or_else(|e| e.into_inner()).stopped = true;
                turn.notify_all();
            };
            let mut waiting = BTreeMap::new();
            let mut next = 0;
            for (i, drawn) in rx {
                let drawn = match drawn {
                    Ok(d) => d,
                    Err(e) => {
                        stop();
                        return Err(e);
                    }
                };
                waiting.insert(i, drawn);
                while let Some((frame, seen)) = waiting.remove(&next) {
                    if let Err(e) = out(&frame) {
                        stop();
                        return Err(e.into());
                    }
                    sampled.push(seen);
                    next += 1;
                    queue.lock().unwrap_or_else(|e| e.into_inner()).written = next;
                    turn.notify_all();
                }
            }
            Ok(())
        })?;
        if sampled.len() as u64 != frames {
            return Err(Error::Invalid("a frame couldn't be drawn".into()));
        }
        Ok(checks::run(
            &sampled,
            (g.width as f64, g.height as f64),
            g.seconds,
            step,
        ))
    }

    /// Motion blur: a half-frame shutter centred on `t`, sampled as often as
    /// the fastest thing in it moves (once when nothing does).
    fn shot(&mut self, c: &Component, g: &Graphic, t: f64, scale: f64) -> (Frame, Vec<draw::Item>) {
        // Graphics are at most 8192 pixels a side (`validate`).
        let (w, h) = g.size_at(scale);
        let (w, h) = (w as u16, h as u16);
        let half = 0.25 / g.fps as f64;
        let items = c.draw(t, &mut self.fonts);
        let moved = draw::movement(
            &c.draw(t - half, &mut self.fonts),
            &c.draw(t + half, &mut self.fonts),
        ) * scale;
        // A sample every 2.5 pixels of movement: closer steps don't show.
        let samples = if moved < 0.75 {
            1
        } else {
            ((moved / 2.5).ceil() as usize).clamp(2, 12)
        };
        let rgba = if samples == 1 {
            self.paint(&items, w, h, scale)
                .take_rgba8(ImageAlphaType::Alpha)
        } else {
            let mut sum = vec![0u32; w as usize * h as usize * 4];
            for i in 0..samples {
                let at = t - half + 2.0 * half * (i as f64 + 0.5) / samples as f64;
                let list = c.draw(at, &mut self.fonts);
                let pixmap = self.paint(&list, w, h, scale);
                for (s, v) in sum.iter_mut().zip(pixmap.data_as_u8_slice()) {
                    *s += *v as u32;
                }
            }
            let n = samples as u32;
            let mut out = vec![0u8; sum.len()];
            for (px, acc) in out
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(sum.as_chunks::<4>().0)
            {
                let a = (acc[3] + n / 2) / n;
                if a == 0 {
                    continue;
                }
                // Average premultiplied, then back to straight alpha.
                for k in 0..3 {
                    let c = (acc[k] + n / 2) / n;
                    px[k] = ((c * 255 + a / 2) / a).min(255) as u8;
                }
                px[3] = a as u8;
            }
            out
        };
        (
            Frame {
                width: w as u32,
                height: h as u32,
                rgba,
            },
            items,
        )
    }

    fn paint(&mut self, items: &[draw::Item], w: u16, h: u16, scale: f64) -> Pixmap {
        let mut ctx = match self.ctx.take() {
            Some(mut ctx) if ctx.width() == w && ctx.height() == h => {
                ctx.reset();
                ctx
            }
            _ => RenderContext::new(w, h),
        };
        draw::paint(
            &mut ctx,
            &mut self.resources,
            &mut self.shadows,
            items,
            scale,
        );
        ctx.flush();
        let mut pixmap = Pixmap::new(w, h);
        ctx.render(&mut pixmap, &mut self.resources);
        self.ctx = Some(ctx);
        pixmap
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn frames_are_tiled_in_rows_over_their_background() {
        let red = || Frame {
            width: 2,
            height: 1,
            rgba: vec![255, 0, 0, 255, 0, 0, 0, 0],
        };
        let sheet = Frame::tiled(&[red(), red(), red()], 2, 1, [9, 9, 9]);
        assert_eq!((sheet.width, sheet.height), (7, 5));
        let px = |x: u32, y: u32| sheet.rgba[((y * 7 + x) * 4) as usize..][..4].to_vec();
        assert_eq!(px(1, 1), [255, 0, 0, 255]);
        assert_eq!(px(2, 1), [9, 9, 9, 255], "clear shows the background");
        assert_eq!(px(4, 1), [255, 0, 0, 255], "the second beside the first");
        assert_eq!(px(1, 3), [255, 0, 0, 255], "the third on the next row");
        assert_eq!(px(4, 3), [9, 9, 9, 255]);
    }

    use super::*;

    fn stat(look: &str, (width, height): (u32, u32)) -> Graphic {
        Graphic {
            scene: Scene::Stat {
                value: "40%".into(),
                label: "growth in a year".into(),
            },
            look: Look::built_in(look).unwrap(),
            width,
            height,
            fps: 30,
            place: Place::Usual,
            seconds: 3.0,
            cut: None,
        }
    }

    fn ink(f: &Frame) -> Option<(u32, u32, u32, u32)> {
        let mut b: Option<(u32, u32, u32, u32)> = None;
        for (i, px) in f.rgba.as_chunks::<4>().0.iter().enumerate() {
            if px[3] > 8 {
                let (x, y) = (i as u32 % f.width, i as u32 / f.width);
                b = Some(b.map_or((x, y, x, y), |(x0, y0, x1, y1)| {
                    (x0.min(x), y0.min(y), x1.max(x), y1.max(y))
                }));
            }
        }
        b
    }

    #[test]
    fn a_graphic_starts_clear_and_holds_inside_the_safe_area() {
        let mut r = Renderer::new();
        for size in [(1920, 1080), (1080, 1920)] {
            for look in LOOKS {
                let g = stat(look, size);
                assert_eq!(
                    ink(&r.frame(&g, 0.0, 1.0).unwrap()),
                    None,
                    "{look} {size:?} starts clear"
                );
                let (x0, y0, x1, y1) =
                    ink(&r.frame(&g, 1.8, 1.0).unwrap()).expect("visible while it holds");
                let (w, h) = (size.0 as f64, size.1 as f64);
                assert!(
                    x0 as f64 >= w * 0.05 - 40.0 && (x1 as f64) <= w * 0.95 + 40.0,
                    "{look} {size:?}: {x0}..{x1}"
                );
                assert!(
                    y0 as f64 >= h * 0.05 - 40.0 && (y1 as f64) <= h * 0.95 + 40.0,
                    "{look} {size:?}: {y0}..{y1}"
                );
            }
        }
    }

    #[test]
    fn a_graphic_moves_to_the_right_or_fills_the_frame_when_placed_so() {
        let mut r = Renderer::new();
        let (w, h) = (960u32, 540u32);
        let left = ink(&r.frame(&stat("editorial", (w, h)), 1.8, 1.0).unwrap()).unwrap();
        let mut g = stat("editorial", (w, h));
        g.place = Place::Right;
        let right = ink(&r.frame(&g, 1.8, 1.0).unwrap()).unwrap();
        // Mirrored: as far in from the right edge as it was from the left.
        assert!(right.0 > w / 2 && left.2 < w / 2, "{left:?} {right:?}");
        // (Within the drift while it holds, which goes right on both sides.)
        assert!(
            (left.0 as i64 - (w - 1 - right.2) as i64).abs() <= 8,
            "{left:?} {right:?}"
        );
        g.place = Place::Full;
        let full = r.frame(&g, 1.8, 1.0).unwrap();
        let alpha = |x: u32, y: u32| full.rgba[((y * w + x) * 4 + 3) as usize];
        assert_eq!((alpha(0, 0), alpha(w - 1, h - 1)), (255, 255));
        let first = r.frame(&g, 0.0, 1.0).unwrap();
        assert!(first.rgba[3] < 40, "fades in: {}", first.rgba[3]);
    }

    #[test]
    fn a_stage_fills_the_frame_and_keeps_to_the_side_away_from_the_speaker() {
        let mut r = Renderer::new();
        let (w, h) = (960u32, 540u32);
        let mut g = stat("editorial", (w, h));
        g.scene = Scene::Stage {
            headline: "Reviews sell while you sleep".into(),
            marked: "sell".into(),
            art: "growth".into(),
            beats: Vec::new(),
        };
        assert_eq!(ink(&r.frame(&g, 0.0, 1.0).unwrap()), None, "starts clear");
        let full = r.frame(&g, 1.8, 1.0).unwrap();
        assert!(full.rgba.as_chunks::<4>().0.iter().all(|p| p[3] == 255));
        // Its headline's light ink: where it is, the speaker isn't.
        let light_x = |f: &Frame| {
            let lit: Vec<u32> = f
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .enumerate()
                .filter(|(i, p)| (*i as u32 / w) < h / 5 && p[0] > 200 && p[1] > 200)
                .map(|(i, _)| i as u32 % w)
                .collect();
            lit.iter().sum::<u32>() as f64 / lit.len().max(1) as f64
        };
        assert!(light_x(&full) < w as f64 / 2.0);
        g.place = Place::Right;
        assert!(light_x(&r.frame(&g, 1.8, 1.0).unwrap()) > w as f64 / 2.0);
        g.scene = Scene::Stage {
            headline: "Hi".into(),
            marked: String::new(),
            art: "person".into(),
            beats: Vec::new(),
        };
        assert!(r.frame(&g, 1.0, 1.0).is_err(), "no such illustration");
    }

    /// Drawn small: the checks read the display lists at the graphic's own
    /// size.
    fn checked(r: &mut Renderer, g: &Graphic) -> Vec<Check> {
        r.render(g, 0.2, |_| Ok(())).unwrap()
    }

    #[test]
    fn every_pairing_draws_every_component_in_both_shapes_and_passes_the_checks() {
        let scenes = [
            Scene::Stat {
                value: "3 weeks".into(),
                label: "to learn JavaScript in 2020".into(),
            },
            Scene::Title {
                title: "Ship it before it's perfect".into(),
                kicker: "Rule one".into(),
                icon: String::new(),
            },
            Scene::Lower {
                name: "Ada Lovelace".into(),
                role: "Founder, Analytical Engines".into(),
            },
            Scene::Quote {
                quote: "All that matters is having the right idea.".into(),
                who: "Ada".into(),
            },
            Scene::Phrase {
                phrase: "Stop guessing what works".into(),
                marked: "guessing".into(),
                beats: vec![0.1, 0.4, 0.7, 0.9],
            },
            Scene::List {
                items: vec![
                    "Write the brief".into(),
                    "Review the cut once".into(),
                    "Approve".into(),
                ],
                title: "Three steps".into(),
                icons: Vec::new(),
                beats: vec![0.2, 0.8, 1.3],
            },
            Scene::List {
                items: vec!["Record one take".into(), "Approve the cut".into()],
                title: String::new(),
                icons: vec!["video".into(), "check".into()],
                beats: Vec::new(),
            },
            Scene::Title {
                title: "Your footage stays on your laptop".into(),
                kicker: "Private by default".into(),
                icon: "lock".into(),
            },
            Scene::Flow {
                steps: vec![
                    "Your clips".into(),
                    "A transcript you can edit".into(),
                    "Captions".into(),
                    "Finished video".into(),
                ],
                icons: vec![
                    "folder".into(),
                    "text".into(),
                    "captions".into(),
                    "film".into(),
                ],
                title: "How it works".into(),
                beats: vec![0.2, 0.9, 1.5, 2.0],
            },
            Scene::Flow {
                steps: vec!["Upload".into(), "Review once".into()],
                icons: Vec::new(),
                title: String::new(),
                beats: Vec::new(),
            },
            Scene::Compare {
                before: "Three days in the editor".into(),
                after: "Ten minutes".into(),
                labels: [String::new(), String::new()],
                icons: vec!["hourglass".into(), "lightning".into()],
                beats: vec![0.3, 1.4],
            },
            Scene::Compare {
                before: "Guessing".into(),
                after: "Knowing what works".into(),
                labels: ["Then".into(), "Now".into()],
                icons: Vec::new(),
                beats: Vec::new(),
            },
            Scene::Chart {
                bars: vec![
                    Bar {
                        label: "2023".into(),
                        value: "12k".into(),
                    },
                    Bar {
                        label: "2024".into(),
                        value: "31k".into(),
                    },
                    Bar {
                        label: "This year, so far".into(),
                        value: "$1,250,000".into(),
                    },
                ],
                title: "Monthly viewers".into(),
                beats: vec![0.3, 0.9, 1.6],
            },
            Scene::Stage {
                headline: "Video is the biggest social proof".into(),
                marked: "social proof".into(),
                art: "video".into(),
                beats: vec![0.2, 0.4, 0.6, 0.8, 1.0, 1.2],
            },
            Scene::Stage {
                headline: "Reviews sell while you sleep".into(),
                marked: String::new(),
                art: "reviews".into(),
                beats: Vec::new(),
            },
        ];
        let mut r = Renderer::new();
        let ink = Color::rgba(0xf5, 0xf1, 0xe8, 255);
        let accent = Color::rgba(0xe3, 0xb5, 0x5b, 255);
        let surface = Color::rgba(0x14, 0x11, 0x0f, 0xd6);
        let graphic = |scene: &Scene, look: Look, (width, height): (u32, u32)| Graphic {
            scene: scene.clone(),
            look,
            width,
            height,
            fps: 30,
            seconds: 3.0,
            place: Place::Usual,
            cut: None,
        };
        for pairing in Pairing::ALL {
            let look = Look::from_parts(pairing, Motion::Smooth, ink, accent, surface);
            for size in [(1920, 1080), (1080, 1920)] {
                for scene in &scenes {
                    for c in checked(&mut r, &graphic(scene, look.clone(), size)) {
                        assert!(
                            c.passed,
                            "{pairing:?} {size:?} {scene:?}: {}: {}",
                            c.name, c.detail
                        );
                    }
                }
            }
        }
        for motion in Motion::ALL {
            let look = Look::from_parts(Pairing::Serif, motion, ink, accent, surface);
            for c in checked(&mut r, &graphic(&scenes[3], look, (1080, 1920))) {
                assert!(c.passed, "{motion:?}: {}: {}", c.name, c.detail);
            }
        }
    }

    fn inked(f: &Frame, ink: Color) -> (usize, u32, u32) {
        let (mut n, mut x0, mut x1) = (0, u32::MAX, 0);
        for (i, px) in f.rgba.as_chunks::<4>().0.iter().enumerate() {
            let near = |a: u8, b: u8| a.abs_diff(b) < 24;
            if px[3] > 200 && near(px[0], ink.r) && near(px[1], ink.g) && near(px[2], ink.b) {
                let x = i as u32 % f.width;
                (n, x0, x1) = (n + 1, x0.min(x), x1.max(x));
            }
        }
        (n, x0, x1)
    }

    #[test]
    fn a_phrase_comes_up_word_by_word_on_its_beats_and_marks_its_word() {
        let mut r = Renderer::new();
        let look = Look::built_in("clean").unwrap();
        let mut g = stat("clean", (1920, 1080));
        g.seconds = 4.0;
        g.scene = Scene::Phrase {
            phrase: "Stop guessing what works".into(),
            marked: "guessing".into(),
            beats: vec![0.3, 1.0, 1.6, 2.0],
        };
        let mut at = |t: f64| r.frame(&g, t, 0.5).unwrap();
        // Only the first word is up before the second is said: its ink is
        // all on the left of the line.
        let (first, _, first_right) = inked(&at(0.9), look.ink);
        let (all, all_left, all_right) = inked(&at(3.0), look.ink);
        assert!(first > 0 && all > first * 2, "{first} then {all}");
        assert!(
            first_right < all_left + (all_right - all_left) / 3,
            "{first_right}"
        );
        assert_eq!(inked(&at(1.05), look.accent).0, 0, "not yet");
        assert!(inked(&at(3.0), look.accent).0 > 500, "swept");
    }

    #[test]
    fn a_phrase_behind_the_speaker_stays_inside_the_safe_area() {
        let mut r = Renderer::new();
        for look in LOOKS {
            let mut g = stat(look, (1920, 1080));
            g.seconds = 3.0;
            g.scene = Scene::Phrase {
                phrase: "All this progress".into(),
                marked: "progress".into(),
                beats: vec![0.3, 0.6, 1.2],
            };
            g.place = Place::Behind {
                x: 515,
                y: 224,
                w: 132,
                h: 307,
            };
            let checks = r.render(&g, 0.2, |_| Ok(())).unwrap();
            let inside = checks
                .iter()
                .find(|c| c.name == "Text inside the frame")
                .unwrap();
            assert!(inside.passed, "{look}: {}", inside.detail);
        }
    }

    #[test]
    fn a_phrase_behind_the_speaker_dims_the_room_and_keeps_its_marked_word_off_them() {
        let mut r = Renderer::new();
        let look = Look::built_in("punchy").unwrap();
        let (w, h) = (960u32, 540u32);
        let mut g = stat("punchy", (w, h));
        g.seconds = 4.0;
        g.scene = Scene::Phrase {
            phrase: "Easy to start. Hard to finish.".into(),
            marked: "finish".into(),
            beats: vec![0.2, 0.4, 0.6, 1.0, 1.2, 1.4],
        };
        let face = (509.0, 208.0, 135.0, 320.0);
        g.place = Place::Behind {
            x: face.0 as i32,
            y: face.1 as i32,
            w: face.2 as i32,
            h: face.3 as i32,
        };
        let f = r.frame(&g, 3.0, 1.0).unwrap();
        let at = |x: f64, y: f64| {
            let i = ((y * h as f64) as u32 * w + (x * w as f64) as u32) as usize * 4;
            f.rgba[i + 3]
        };
        let middle = at(0.75, 0.75);
        assert!((120..230).contains(&middle), "dim: {middle}");
        let (marked, x0, x1) = inked(&f, look.accent);
        assert!(marked > 2000, "the marked word is up: {marked}");
        let (head_x0, head_x1) = (
            (face.0 - 0.2 * face.2) / 1000.0 * w as f64,
            (face.0 + 1.2 * face.2) / 1000.0 * w as f64,
        );
        assert!(
            (x1 as f64) < head_x0 || (x0 as f64) > head_x1,
            "marked word {x0}..{x1} clear of the head {head_x0}..{head_x1}"
        );
        assert_eq!(at(0.75, 0.75), middle);
        assert_eq!(ink(&r.frame(&g, 0.0, 1.0).unwrap()), None, "starts clear");
    }

    #[test]
    fn a_lists_points_come_up_on_their_beats_and_its_plate_grows_to_take_them() {
        let mut r = Renderer::new();
        let mut g = stat("editorial", (1920, 1080));
        g.seconds = 4.0;
        g.scene = Scene::List {
            items: vec![
                "Write the brief".into(),
                "Review once".into(),
                "Approve".into(),
            ],
            title: String::new(),
            icons: Vec::new(),
            beats: vec![0.3, 1.2, 2.0],
        };
        let mut bottom = |t: f64| ink(&r.frame(&g, t, 0.5).unwrap()).unwrap().3;
        let (one, two, three) = (bottom(1.0), bottom(1.9), bottom(3.0));
        assert!(one < two && two < three, "{one} {two} {three}");
        let mut right = g.clone();
        right.place = Place::Right;
        let (x0, _, _, _) = ink(&r.frame(&right, 3.0, 0.5).unwrap()).unwrap();
        assert!(x0 > 480, "on the right: {x0}");
    }

    #[test]
    fn a_flows_steps_and_their_arrows_come_up_in_order_on_their_beats() {
        let mut r = Renderer::new();
        let mut g = stat("editorial", (1920, 1080));
        g.seconds = 4.0;
        g.scene = Scene::Flow {
            steps: vec!["Clips".into(), "Transcript".into(), "Video".into()],
            icons: vec!["folder".into(), "text".into(), "film".into()],
            title: String::new(),
            beats: vec![0.3, 1.2, 2.1],
        };
        let mut right = |t: f64| ink(&r.frame(&g, t, 0.5).unwrap()).unwrap().2;
        let (one, two, three) = (right(0.9), right(1.8), right(3.0));
        assert!(one < two && two < three, "{one} {two} {three}");
        for c in checked(&mut r, &g) {
            assert!(c.passed, "{}: {}", c.name, c.detail);
        }
    }

    #[test]
    fn a_charts_bars_share_one_scale_and_the_last_is_the_accent() {
        let mut r = Renderer::new();
        let look = Look::built_in("clean").unwrap();
        let mut g = stat("clean", (1920, 1080));
        g.seconds = 4.0;
        let chart = |most: &str| Scene::Chart {
            bars: vec![
                Bar {
                    label: "Before".into(),
                    value: most.into(),
                },
                Bar {
                    label: "Now".into(),
                    value: "20".into(),
                },
            ],
            title: String::new(),
            beats: vec![0.2, 0.4],
        };
        // The last bar, 20, is a quarter of 80 and half of 40: drawn twice
        // as long beside 40 (its value at its end, in the accent too).
        let mut answer = |most: &str| {
            g.scene = chart(most);
            let (n, x0, x1) = inked(&r.frame(&g, 3.0, 1.0).unwrap(), look.accent);
            assert!(n > 500, "the answer is in the accent");
            (x1 - x0) as f64
        };
        let (quarter, half) = (answer("80"), answer("40"));
        assert!(half > quarter * 1.5, "{quarter} {half}");
        g.scene = Scene::Chart {
            bars: vec![
                Bar {
                    label: "A".into(),
                    value: "fast".into(),
                },
                Bar {
                    label: "B".into(),
                    value: "2".into(),
                },
            ],
            title: String::new(),
            beats: Vec::new(),
        };
        assert!(
            r.frame(&g, 1.0, 0.5).is_err(),
            "a value that isn't a number"
        );
    }

    #[test]
    fn a_compares_after_lands_on_its_beat_in_the_accent() {
        let mut r = Renderer::new();
        let look = Look::built_in("clean").unwrap();
        let mut g = stat("clean", (1920, 1080));
        g.seconds = 4.0;
        g.scene = Scene::Compare {
            before: "Three days".into(),
            after: "Ten minutes".into(),
            labels: [String::new(), String::new()],
            icons: vec!["hourglass".into(), "lightning".into()],
            beats: vec![0.3, 2.0],
        };
        let accent = |r: &mut Renderer, t: f64| inked(&r.frame(&g, t, 0.5).unwrap(), look.accent).0;
        // The after's label and icon outline are the accent's only full use.
        let (before, after) = (accent(&mut r, 1.5), accent(&mut r, 3.2));
        assert!(after > before + 50, "{before} then {after}");
    }

    #[test]
    fn an_unknown_icon_or_a_wrong_count_of_icons_is_refused() {
        let mut r = Renderer::new();
        let mut g = stat("clean", (960, 540));
        g.scene = Scene::Title {
            title: "Hi".into(),
            kicker: String::new(),
            icon: "person".into(),
        };
        assert!(r.frame(&g, 1.0, 0.5).is_err());
        g.scene = Scene::Flow {
            steps: vec!["A".into(), "B".into(), "C".into()],
            icons: vec!["folder".into(), "film".into()],
            title: String::new(),
            beats: Vec::new(),
        };
        assert!(r.frame(&g, 1.0, 0.5).is_err());
    }

    #[test]
    fn a_mark_sweeps_across_its_box_see_through_and_holds_still() {
        let mut r = Renderer::new();
        let mut g = stat("clean", (960, 540));
        g.scene = Scene::Mark {
            area: [0.25, 0.5, 0.5, 0.1],
        };
        assert_eq!(
            ink(&r.frame(&g, 0.3, 1.0).unwrap()),
            None,
            "the picture is seen first"
        );
        let half = ink(&r.frame(&g, 0.62, 1.0).unwrap()).unwrap();
        let held = r.frame(&g, 2.0, 1.0).unwrap();
        let (x0, y0, x1, y1) = ink(&held).unwrap();
        assert!(half.2 < x1, "left to right: {half:?}");
        let near = |a: u32, b: u32| a.abs_diff(b) <= 2;
        assert!(
            near(x0, 240) && near(y0, 270) && near(x1, 719) && near(y1, 323),
            "{:?}",
            (x0, y0, x1, y1)
        );
        // The picture shows through it.
        let alpha = held.rgba[((297 * 960 + 480) * 4 + 3) as usize];
        assert!((95..125).contains(&alpha), "{alpha}");
        for c in checked(&mut r, &g) {
            assert!(c.passed, "{}: {}", c.name, c.detail);
        }
    }

    #[test]
    fn type_is_larger_on_a_tall_frame() {
        let mut r = Renderer::new();
        let mut height = |size: (u32, u32)| {
            let (_, y0, _, y1) = ink(&r.frame(&stat("clean", size), 1.8, 1.0).unwrap()).unwrap();
            (y1 - y0) as f64
        };
        let (wide, tall) = (height((1920, 1080)), height((1080, 1920)));
        // The same graphic, one and a half times as tall on the phone's frame.
        assert!(tall > wide * 1.45 && tall < wide * 1.7, "{wide} vs {tall}");
    }

    #[test]
    fn text_too_small_to_read_on_a_phone_fails_its_check() {
        let mut r = Renderer::new();
        // A name so long it's set small to fit across the frame.
        let mut g = stat("clean", (1080, 1920));
        g.scene = Scene::Lower {
            name: "Pneumonoultramicroscopicsilicovolcanoconiosis-researcher".into(),
            role: "Lab".into(),
        };
        let small = checked(&mut r, &g)
            .into_iter()
            .find(|c| c.name == "Text big enough")
            .unwrap();
        assert!(!small.passed, "{}", small.detail);
        assert!(
            small.detail.contains("too small to read on a phone"),
            "{}",
            small.detail
        );
    }

    #[test]
    fn text_where_an_app_puts_its_buttons_fails_its_check_on_9x16_only() {
        let mut r = Renderer::new();
        let mut clear = |size, dy| {
            let mut g = stat("clean", size);
            g.place = Place::Moved { dx: 0, dy };
            checked(&mut r, &g)
                .into_iter()
                .find(|c| c.name == CLEAR_OF_APPS)
                .map(|c| c.passed)
        };
        assert_eq!(clear((1080, 1920), 0), Some(true));
        assert_eq!(clear((1080, 1920), 200), Some(false));
        assert_eq!(clear((1080, 1920), -570), Some(false));
        assert_eq!(clear((1080, 1350), 200), None);
        assert_eq!(clear((1920, 1080), 200), None);
    }

    #[test]
    fn rendering_writes_every_frame_and_passes_the_checks() {
        let mut r = Renderer::new();
        let g = stat("editorial", (960, 540));
        for (scale, (w, h)) in [(1.0, (960, 540)), (0.5, (480, 270))] {
            let mut n = 0;
            let checks = r
                .render(&g, scale, |f| {
                    assert_eq!((f.width, f.height), (w, h));
                    assert_eq!(f.rgba.len(), (w * h * 4) as usize);
                    n += 1;
                    Ok(())
                })
                .unwrap();
            assert_eq!(n, 90);
            for c in &checks {
                assert!(c.passed, "{scale}: {}: {}", c.name, c.detail);
            }
        }
    }

    fn difference(a: &Frame, b: &Frame) -> f64 {
        let total: u64 = a
            .rgba
            .iter()
            .zip(&b.rgba)
            .map(|(x, y)| x.abs_diff(*y) as u64)
            .sum();
        total as f64 / a.rgba.len() as f64
    }

    #[test]
    fn the_shown_frame_has_everything_on_screen_before_it_leaves() {
        let mut r = Renderer::new();
        for look in LOOKS {
            let g = stat(look, (960, 540));
            let shown = g.shown();
            let at = |i: u64| i as f64 / g.fps as f64;
            let still = r.frame(&g, at(shown), 1.0).unwrap();
            assert!(ink(&still).is_some(), "{look}: visible");
            let mut off = |t: f64| difference(&still, &r.frame(&g, t, 1.0).unwrap());
            // Settled: a fifth of a second earlier, only the slow drift
            // differs, far less than anything entering or leaving does.
            let (before, entering, leaving) = (off(at(shown - 6)), off(0.2), off(g.seconds - 0.1));
            assert!(
                before * 5.0 < entering,
                "{look}: entered ({before} vs {entering})"
            );
            assert!(
                before * 5.0 < leaving,
                "{look}: leaves after ({before} vs {leaving})"
            );
        }
    }

    #[test]
    fn a_frame_reads_back_from_its_png() {
        let mut r = Renderer::new();
        let g = stat("clean", (960, 540));
        let f = r.frame(&g, 1.5, 0.5).unwrap();
        let png = f.png().unwrap();
        let mut reader = png::Decoder::new(std::io::Cursor::new(png))
            .read_info()
            .unwrap();
        let mut rgba = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut rgba).unwrap();
        assert_eq!(
            (info.width, info.height, info.color_type),
            (480, 270, png::ColorType::Rgba)
        );
        assert_eq!(rgba, f.rgba);
    }
}

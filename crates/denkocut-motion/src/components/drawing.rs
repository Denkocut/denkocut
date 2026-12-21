//! A drawing is made of parts placed one by one, where a component lays its
//! own parts out. It keeps the look's colours and type, its easing and the
//! shared exit, so a drawing moves like the components beside it.

use std::collections::HashMap;
use std::sync::Arc;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use vello_cpu::kurbo::{
    Affine, BezPath, Ellipse, ParamCurve, ParamCurveArclen, PathEl, PathSeg, Point, Rect,
    RoundedRect, Shape, Vec2,
};

use vello_cpu::Pixmap;

use super::arrange::{arrange, Arranged, Prim};
use super::stat::{self, Number};
use super::{Kit, Reveal};
use crate::draw::{Blend, Item, Turn};
use crate::ease::{progress, Ease};
use crate::look::{Color, Ground};
use crate::text::{Align, Block, Fonts, Style};
use crate::{apps, Error, Place};

const CANVAS: [f64; 2] = [1920.0, 1080.0];
const MAX_PARTS: usize = 200;
/// Seconds a drawing beside the speaker takes to slide in and out: the time
/// the engine gives the shot to move aside, eased the same way, so its edge
/// stays ahead of what the shot uncovers.
const SLIDE: f64 = 0.4;
const MAX_STEPS: usize = 16;
/// Past this a number is a mistake, not a place on any canvas.
const FAR: f64 = 100_000.0;
const RISE: f64 = 0.45;
/// An SVG drawing on: long enough to see its outlines traced before they fill.
const TRACE: f64 = 1.6;
const STEP: f64 = 0.4;
/// Letters a second, typing in at pace 1.
const TYPE_RATE: f64 = 30.0;
const MAX_TEXT: usize = 2000;
/// How far in front of the canvas it's seen from, in units: near enough for
/// a turned screenshot to look turned, far enough not to bulge.
const DEPTH: f64 = 2200.0;
const TILT: &str = "tilt is [top away, right side away], each -80 to 80 degrees";
pub(super) const KINDS: &str = "give exactly one of rect, ellipse, line, path, text, image, icon, node, link, row, column and grid (a node may also have an icon and a rect)";

fn canvas() -> [f64; 2] {
    CANVAS
}

fn is_canvas(size: &[f64; 2]) -> bool {
    *size == CANVAS
}

fn turnable(t: [f64; 2]) -> bool {
    t.iter().all(|a| (-80.0..=80.0).contains(a))
}

pub(super) fn svg(file: &str) -> bool {
    std::path::Path::new(file)
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("svg"))
}

fn is_false(x: &bool) -> bool {
    !*x
}

/// A picture made of parts: boxes, ellipses, lines, outlines and words, each
/// placed on a canvas, coming in at its own time and changing in steps.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(inline)]
pub struct Drawing {
    /// The canvas the parts are measured on: its width and height in units.
    /// Left out: 1920 by 1080. The whole canvas is fitted into the frame and
    /// centred, so a drawing made for a wide frame sits smaller in a tall
    /// one.
    #[serde(default = "canvas", skip_serializing_if = "is_canvas")]
    pub size: [f64; 2],
    /// A colour that fills the frame behind the parts, written as a part's
    /// `fill` and always solid. Left out: the picture under the graphic
    /// shows between them.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub backdrop: String,
    /// What the backdrop is made of: "flat" (its colour), "gradient",
    /// "paper", "contour" or "rays", drawn from the backdrop's colour and
    /// the look's accent and ink. Left out: the look's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ground: Option<Ground>,
    /// 1 to 200, each repeat's copies counted, drawn in order: the first is
    /// at the back.
    pub parts: Vec<Part>,
    /// Changes to several parts at once, up to 16: each step names its
    /// `parts` or all `except` some, and is otherwise a part's own step. A
    /// spotlight is one step: {"at": 6, "except": ["answer"], "opacity": 0.3}.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub then: Vec<Step>,
}

/// One thing in a drawing. Give exactly one of `rect`, `ellipse`, `line`,
/// `path`, `text`, `image`, `icon`, `node`, `link`, `row`, `column` and
/// `grid` (a node may also have an `icon`, and a `rect` to fix its box).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(inline)]
pub struct Part {
    /// A name other parts point at: a link's ends, a row's members, a
    /// drawing-level step's `parts`. Up to 40 letters, digits, "-" and "_".
    /// A repeated part has none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub id: String,
    /// A labelled object that sizes itself to these words: a box around
    /// them (`shape`), with an `icon` above them and a `note` under them if
    /// given. It sits with its middle on `xy`, or in a `rect`, or where a
    /// row, column or grid puts it. Its `fill` and `stroke` colour the
    /// shape (left out: the look's surface with a quiet outline); the words
    /// are ink, or the surface colour on a fill they wouldn't read on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
    /// A node's smaller, quieter words under its label.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// What a node's words sit in. Left out: a box.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shape: Option<NodeShape>,
    /// One of the built-in icons by name ("browser", "server", "database",
    /// "cloud", "phone", "document"...: the names `graphic --icon` takes),
    /// objects and symbols drawn in outline over a soft tint. On its own,
    /// its middle sits on `xy` and `size` is its side (left out: 96), in
    /// its `fill` (left out: ink). In a node it sits above the words, in
    /// the node's line colour.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// An arrow or line from one part to another, by their ids: [from,
    /// to]. It leaves the edge of the first and meets the edge of the
    /// second, wherever they are, so nothing is measured by hand. Give it
    /// `arrow` for an arrowhead. Left without a `stroke` it's a quiet grey;
    /// left without `at` it draws on just before the part it points at
    /// comes in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<[String; 2]>,
    /// How a link gets there. Left out: curve.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bend: Option<Bend>,
    /// Parts placed side by side, by their ids, middles in line: the whole
    /// row is centred on `xy` (left out: the canvas's middle), `gap` apart.
    /// Its nodes take one size, the biggest's. A member needs no place of
    /// its own, and can be another row, column or grid. Left without their
    /// own `at`, members come in one after another from the row's `at`,
    /// `every` seconds apart.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row: Option<Vec<String>>,
    /// As `row`, top to bottom.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub column: Option<Vec<String>>,
    /// As `row`, in equal cells filled left to right, then down.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grid: Option<Vec<String>>,
    /// How many cells across a grid is. Left out: as near square as it goes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub columns: Option<u32>,
    /// A row, column or grid: the space between its members (left out: 64).
    /// A link: how far it stays from the parts it joins (left out: 14).
    /// With `next_to`: how far it sits from that part (left out: 16).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gap: Option<f64>,
    /// The id of a part this one sits next to, in place of `xy`: under it
    /// unless `side` says otherwise, their middles in line. For a label
    /// under a node or a note beside a box, wherever a row put them. On a
    /// node, an icon or a plain part that no row places.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub next_to: String,
    /// Which side of its `next_to` part it sits on. Left out: below.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub side: Option<Side>,
    /// A row, column or grid: how much later each member comes in than the
    /// one before, in seconds. Left out: 0.15.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub every: Option<f64>,
    /// A box: x, y, width and height (x and y are its top left).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rect: Option<[f64; 4]>,
    /// An ellipse filling the box x, y, width, height.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ellipse: Option<[f64; 4]>,
    /// A line through 2 to 64 points, each [x, y].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<Vec<[f64; 2]>>,
    /// Any outline, as SVG path data ("M 100 100 C 200 0 300 0 400 100").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Words, placed by `xy`: 1 to 2000 characters. A new line starts at
    /// each "\n", and spaces keep their width, so code keeps its indents.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// A picture filling `rect`: a PNG or JPEG file (a path from the
    /// project's folder, or a full path) or the media id of a picture in the
    /// project ("m3"). It's cropped to fill the box, its corners rounded by
    /// `radius`. An SVG file (a logo) is drawn whole instead, as large as
    /// fits and centred, from its shapes and colours (not its text, pictures
    /// or filters), and can draw on: its outlines traced, then filled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    /// An image: one colour for all of it, written as a fill, its shape and
    /// see-through parts kept: a logo in the look's ink.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub tint: String,
    /// A PNG or JPEG: out of focus by this much, in units, 0 to 40: 4 a
    /// little, 16 well out, for pictures behind the one in focus.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blur: Option<f64>,
    /// A rect, ellipse, path or PNG or JPEG: turned in depth and seen in
    /// perspective, [top away, right side away] in degrees, each -80 to 80:
    /// [0, -25] turns a screenshot to face right, [20, 0] lays it back. On
    /// a row, column or grid, its members turn together as one plane about
    /// its middle. Text, nodes, icons and SVGs don't turn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tilt: Option<[f64; 2]>,
    /// Text: the point its middle sits on, top to bottom; across, the point
    /// `align` names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xy: Option<[f64; 2]>,
    /// Text or a node: which of its edges `xy` is, across. Left out: its
    /// centre.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub align: Option<Align>,
    /// Text: its size in units. Left out: 40.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<f64>,
    /// Text: the look's display or text face, a monospace face for code
    /// and terminals, or one face whatever the look: serif, sans or
    /// condensed (tall and narrow, for big words stacked tight). Left out:
    /// the text face.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font: Option<Font>,
    /// Text or a node's words: how heavy, 100 to 900. Left out: the face's
    /// in the look. The serif has one weight.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weight: Option<f64>,
    /// Text or a node's words: italic. The serif has its own; the others
    /// lean.
    #[serde(default, skip_serializing_if = "is_false")]
    pub italic: bool,
    /// Text or a node's words: space added between letters, in sizes: -0.05
    /// to set big words tight, 0.1 to 0.3 for small capitals. Left out: the
    /// face's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spacing: Option<f64>,
    /// Text or a node's words: from one line to the next, in sizes, 0.7 to
    /// 3. Left out: 1.15.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leading: Option<f64>,
    /// Text with `wrap`: every line but the last spread to the full width.
    #[serde(default, skip_serializing_if = "is_false")]
    pub justify: bool,
    /// Text: the width it wraps at. Left out: one line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wrap: Option<f64>,
    /// Text: code in this language ("rust", "py", "js", "ts", "go", "sh",
    /// "sql", "json"...), coloured from the look: keywords in the accent,
    /// strings and numbers in lighter shades of it, comments faded. Sets the
    /// mono face unless `font` says otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lang: Option<String>,
    /// Text: its number counts up from this as it comes in, written as the
    /// text writes it ("$1.2M" from 0 goes $0.0M, $0.1M... $1.2M). The
    /// number is the text's first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<f64>,
    /// A rect's corner radius.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub radius: Option<f64>,
    /// What it's filled with: one of the look's colours (`ink`, `accent`,
    /// `surface`) or a hex colour ("#1F6FEB"), with "/40" after it for 40%
    /// of it ("accent/15"). Text left without one is ink; a line has none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub fill: String,
    /// Colours blending into each other across it, in place of `fill`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gradient: Option<Gradient>,
    /// The colour of its outline, written as `fill`. A line left without one
    /// is ink; text has none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub stroke: String,
    /// How thick its outline is. Left out: 4.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<f64>,
    /// A line or a path ends in an arrowhead.
    #[serde(default, skip_serializing_if = "is_false")]
    pub arrow: bool,
    /// A soft, blurred copy of it behind it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub glow: Option<Glow>,
    /// The shape it shows through: what's outside is cut away. The shape
    /// stays where it's put while the part moves (`then` with `by`), so a
    /// part can slide into view through it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clip: Option<Clip>,
    /// 0 (clear) to 1 (solid). Left out: 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opacity: Option<f64>,
    /// When it comes in, in seconds from the graphic's start. Left out: at
    /// the start. With `on`, seconds after that word.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<f64>,
    /// A word or a few of the voice, as the transcript writes them: the part
    /// comes in as they're said, and still does after the video is cut.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub on: String,
    /// How it comes in. Left out: an outline with no fill draws on,
    /// everything else rises.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enter: Option<Enter>,
    /// Changes after it has come in, up to 16.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub then: Vec<Step>,
    /// Drawn several times, each copy moved and coming in a little later:
    /// rows, columns and grids of boxes, bars or dots without writing each.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repeat: Option<Repeat>,
}

/// Copies of a part. In its text, and a node's words and note, "{#}" is the
/// copy's number, from 1 ("Server {#}").
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(inline)]
pub struct Repeat {
    /// How many copies, the part itself counted: 2 to 50.
    pub times: u32,
    /// How far each copy is from the one before: [right, down].
    pub by: [f64; 2],
    /// How much later each copy comes in and changes, in seconds. Left out:
    /// 0.1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub every: Option<f64>,
}

/// What a node's words sit in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum NodeShape {
    /// A box with rounded corners (`radius` sets them).
    Box,
    Pill,
    Circle,
    /// An app or browser window: a box with a title bar and its three dots.
    Window,
    /// A database: an upright cylinder.
    Cylinder,
    /// A chat message: a round box with a tail at its bottom left, its
    /// words from the left.
    Message,
    /// The other side of a chat: the tail at its bottom right, filled with
    /// the accent unless `fill` says otherwise.
    Reply,
    /// Nothing around them: an icon three times the words' size with its
    /// label under it.
    None,
}

fn one_or_many<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Ids {
        One(String),
        Many(Vec<String>),
    }
    Ok(match Ids::deserialize(d)? {
        Ids::One(id) if id.is_empty() => Vec::new(),
        Ids::One(id) => vec![id],
        Ids::Many(ids) => ids,
    })
}

/// One id is written back as it was given, not as a list of one.
fn one_or_list<S: serde::Serializer>(ids: &[String], s: S) -> Result<S::Ok, S::Error> {
    match ids {
        [id] => s.serialize_str(id),
        ids => ids.serialize(s),
    }
}

fn string_or_list(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({
        "anyOf": [{ "type": "string" }, { "type": "array", "items": { "type": "string" } }]
    })
}

/// How a link gets from one part to the other.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum Bend {
    Straight,
    /// Leaves and arrives square to the parts' edges, easing between them.
    Curve,
    /// Out, across and in at right angles, its corners rounded.
    Elbow,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum Side {
    Below,
    Above,
    Left,
    Right,
}

/// How a part comes in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum Enter {
    Fade,
    /// Fades in while moving up into place; text rises word by word from
    /// behind its line's edge.
    Rise,
    /// Fades in while growing to its size.
    Pop,
    /// Its outline is drawn from its first point to its last.
    Draw,
    /// Text only: typed letter by letter, about 30 a second, with a block
    /// cursor that blinks once it's done.
    Type,
    /// There at once.
    Cut,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum Font {
    Text,
    Display,
    Mono,
    Serif,
    Sans,
    Condensed,
}

/// Colours blending into each other across a part.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(inline)]
pub struct Gradient {
    /// 2 to 4 colours, each written as a `fill`, evenly spread from its
    /// first edge to its last.
    pub colors: Vec<String>,
    /// Which way it runs, in degrees: 0 is left to right, 90 top to bottom.
    /// Left out: 90.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub angle: Option<f64>,
    /// From its centre out, in place of a direction.
    #[serde(default, skip_serializing_if = "is_false")]
    pub radial: bool,
}

/// A soft, blurred copy of a part behind it: a glow in a bright colour, or a
/// drop shadow in a dark one moved down a little.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(inline)]
pub struct Glow {
    /// Written as a `fill` ("accent/60", "#000000/35").
    pub color: String,
    /// How far it spreads, in units: 2 to 200. Left out: 24.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blur: Option<f64>,
    /// Moved from the part by this much: [right, down]. Left out: right
    /// behind it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<[f64; 2]>,
}

/// A shape a part shows through. Give `rect` or `ellipse`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(inline)]
pub struct Clip {
    /// A box: x, y, width and height.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rect: Option<[f64; 4]>,
    /// An ellipse filling the box x, y, width, height.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ellipse: Option<[f64; 4]>,
    /// The rect's corner radius.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub radius: Option<f64>,
}

/// A change to a part: from `at` (or `on`), each thing it names goes from
/// what it was to the value given, over `over` seconds, on the look's
/// easing. Name at least one. A part takes about 0.45 seconds to come in,
/// so its first step usually starts at least that long after its `at`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(inline)]
pub struct Step {
    /// When it starts, in seconds from the graphic's start. With `on`,
    /// seconds after that word.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<f64>,
    /// As a part's `on`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub on: String,
    /// How long it takes, in seconds. Left out: 0.4 at the look's pace.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub over: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opacity: Option<f64>,
    /// Moved from where it was placed by this much: [right, down].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<[f64; 2]>,
    /// The id of a link, a line or a path: it travels along it, its middle
    /// on the line, from the line's first point to its last, easing in and
    /// out. A list of ids is one trip down each in turn, straight across
    /// whatever lies between them. A dot sent down the arrows shows
    /// something moving through a system; give the dot the step's `at` as
    /// its own so it first shows at the line's start.
    #[serde(
        default,
        deserialize_with = "one_or_many",
        serialize_with = "one_or_list",
        skip_serializing_if = "Vec::is_empty"
    )]
    #[schemars(schema_with = "string_or_list")]
    pub along: Vec<String>,
    /// Its size, about its centre: 1 is as placed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<f64>,
    /// How much of its outline is drawn, from its first point: 0 to 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub draw: Option<f64>,
    /// Turned in depth to this, as a part's `tilt`. A step of the drawing's
    /// own `then` naming a row turns the row as one plane.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tilt: Option<[f64; 2]>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub fill: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub stroke: String,
    /// In the drawing's own `then` only: the ids of the parts it changes (a
    /// row, column or grid's id is all its members).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<String>,
    /// In the drawing's own `then` only: it changes every part but these.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub except: Vec<String>,
}

pub(super) fn invalid(what: impl Into<String>) -> Error {
    Error::Invalid(what.into())
}

pub(super) fn sane(values: &[f64]) -> bool {
    values.iter().all(|v| v.is_finite() && v.abs() <= FAR)
}

pub(super) struct Pal<'a> {
    pub kit: &'a Kit,
    pub muted: Color,
}

pub(super) fn color(pal: &Pal, name: &str) -> Result<Option<Color>, Error> {
    let kit = pal.kit;
    let name = name.trim();
    if name.is_empty() {
        return Ok(None);
    }
    let bad = || {
        invalid(format!(
            "a colour is ink, muted, accent, surface or a hex colour like #1F6FEB, with /40 after it for 40% of it; \"{name}\" isn't"
        ))
    };
    let (base, percent) = match name.split_once('/') {
        Some((base, percent)) => {
            let percent: f64 = percent.trim().parse().map_err(|_| bad())?;
            if !(0.0..=100.0).contains(&percent) {
                return Err(bad());
            }
            (base.trim(), percent)
        }
        None => (name, 100.0),
    };
    let solid = match base {
        "ink" => kit.look.ink,
        "muted" => pal.muted,
        "accent" => kit.look.accent,
        "surface" => kit.look.surface,
        hex => Color::parse(hex).ok_or_else(bad)?,
    };
    Ok(Some(solid.fade(percent / 100.0)))
}

fn share(name: &str, value: Option<f64>) -> Result<Option<f64>, Error> {
    match value {
        Some(v) if !(0.0..=1.0).contains(&v) => Err(invalid(format!("{name} is 0 to 1"))),
        v => Ok(v),
    }
}

pub(super) fn seconds(name: &str, value: Option<f64>) -> Result<Option<f64>, Error> {
    match value {
        Some(v) if !(0.0..=60.0).contains(&v) => {
            Err(invalid(format!("{name} is in seconds, 0 to 60")))
        }
        v => Ok(v),
    }
}

pub(crate) struct Drawn {
    kit: Kit,
    backdrop: Option<Color>,
    ground: Ground,
    /// What the backdrop fills and the canvas is fitted into: the frame, or
    /// the part of it a drawing beside the speaker takes.
    panel: Rect,
    /// Beside the speaker: how far off the frame its panel starts and ends.
    slide: Option<Vec2>,
    parts: Vec<Built>,
    pub(super) plate: Rect,
}

/// In frame pixels: the canvas is fitted once, when it's built.
struct Built {
    form: Form,
    bounds: Rect,
    picture: Option<Arc<Pixmap>>,
    vector: Option<Arc<crate::vector::Vector>>,
    blend: Option<Arc<Blend>>,
    halo: Option<(Arc<Pixmap>, Rect)>,
    clip: Option<Arc<BezPath>>,
    counting: Option<Counting>,
    fill: Option<Color>,
    stroke: Option<Color>,
    width: f64,
    arrow: bool,
    /// An arrowhead's length and half its width.
    head: (f64, f64),
    /// What it grows and shrinks about.
    about: Point,
    turn: Turn,
    opacity: f64,
    start: f64,
    enter: Enter,
    /// How far a rising part starts below its place.
    rise: f64,
    steps: Vec<Change>,
}

enum Form {
    Outline {
        path: Arc<BezPath>,
        pieces: Vec<(PathSeg, f64)>,
        length: f64,
    },
    Text {
        block: Block,
        origin: Point,
        /// Where each word starts typing, in letters from the first.
        marks: Vec<usize>,
    },
}

struct Counting {
    number: Number,
    from: f64,
    style: Style,
    wrap: Option<f64>,
    align: Align,
    anchor: Point,
}

/// A see-through box counts as itself over what's under its middle.
fn lay(behind: &mut Vec<(Rect, Color)>, rect: Rect, top: Color) {
    let under = behind.iter().rev().find(|(r, _)| r.contains(rect.center()));
    let color = match under {
        Some((_, under)) => {
            let (a, b) = (top.opacity(), under.opacity());
            let out = a + b * (1.0 - a);
            let mix = |t: u8, u: u8| {
                ((t as f64 * a + u as f64 * b * (1.0 - a)) / out.max(1e-6)).round() as u8
            };
            Color::rgba(
                mix(top.r, under.r),
                mix(top.g, under.g),
                mix(top.b, under.b),
                (out * 255.0).round() as u8,
            )
        }
        None => top,
    };
    behind.push((rect, color));
}

fn placed(block: &Block, anchor: Point, align: Align) -> Point {
    let left = match align {
        Align::Start => anchor.x,
        Align::Center => anchor.x - block.width / 2.0,
        Align::End => anchor.x - block.width,
    };
    Point::new(left, anchor.y - block.height / 2.0)
}

pub(super) fn face(kit: &Kit, font: Font, size: f64, k: f64) -> Style {
    let own = |family: &str, weight: f64, tracking: f64| Style {
        family: family.into(),
        weight,
        tracking,
        ..kit.body(size)
    };
    let mut style = match font {
        Font::Display => kit.display(size),
        Font::Mono => kit.mono(size),
        Font::Text => kit.body(size),
        Font::Serif => own("Instrument Serif", 400.0, -0.005),
        Font::Sans => own("Geist", 600.0, -0.02),
        Font::Condensed => own("Oswald", 600.0, 0.0),
    };
    // The canvas sets a drawing's sizes, not the frame's shape.
    style.size = size * k;
    style
}

pub(super) fn styled(
    kit: &Kit,
    part: &Part,
    font: Font,
    size: f64,
    k: f64,
) -> Result<Style, Error> {
    let mut style = face(kit, font, size, k);
    if let Some(w) = part.weight {
        if !(100.0..=900.0).contains(&w) {
            return Err(invalid("weight is 100 to 900"));
        }
        style.weight = w;
    }
    if let Some(s) = part.spacing {
        if !(-0.1..=0.5).contains(&s) {
            return Err(invalid("spacing is -0.1 to 0.5, in sizes"));
        }
        style.tracking = s;
    }
    if let Some(l) = part.leading {
        if !(0.7..=3.0).contains(&l) {
            return Err(invalid("leading is 0.7 to 3, in sizes"));
        }
        style.leading = l;
    }
    style.italic = part.italic;
    Ok(style)
}

pub(super) fn copies(part: &Part) -> Result<Vec<(Part, Vec2)>, Error> {
    let Some(r) = &part.repeat else {
        return Ok(vec![(part.clone(), Vec2::ZERO)]);
    };
    if !(2..=50).contains(&r.times) {
        return Err(invalid("a repeat makes 2 to 50 copies (times)"));
    }
    if !sane(&r.by) {
        return Err(invalid("a repeat's by is [right, down]"));
    }
    let every = seconds("a repeat's every", r.every)?.unwrap_or(0.1);
    Ok((0..r.times)
        .map(|i| {
            let later = every * i as f64;
            let mut copy = part.clone();
            copy.repeat = None;
            let n = (i + 1).to_string();
            copy.text = copy.text.map(|t| t.replace("{#}", &n));
            copy.node = copy.node.map(|t| t.replace("{#}", &n));
            copy.note = copy.note.replace("{#}", &n);
            copy.at = Some(part.at.unwrap_or(0.0) + later);
            for step in &mut copy.then {
                step.at = Some(step.at.unwrap_or(0.0) + later);
            }
            (copy, Vec2::new(r.by[0], r.by[1]) * i as f64)
        })
        .collect())
}

struct Change {
    start: f64,
    length: f64,
    opacity: Option<f64>,
    by: Option<Vec2>,
    along: Option<Arc<Vec<(PathSeg, f64)>>>,
    scale: Option<f64>,
    draw: Option<f64>,
    fill: Option<Color>,
    stroke: Option<Color>,
    tilt: Option<[f64; 2]>,
}

impl Drawn {
    pub fn new(kit: Kit, d: &Drawing, place: Place, fonts: &mut Fonts) -> Result<Drawn, Error> {
        let [cw, ch] = d.size;
        let side = |v: f64| v.is_finite() && (16.0..=8192.0).contains(&v);
        if !side(cw) || !side(ch) {
            return Err(invalid(
                "a drawing's size is its canvas's width and height, 16 to 8192 units each",
            ));
        }
        if d.parts.is_empty() || d.parts.len() > MAX_PARTS {
            return Err(invalid(format!(
                "a drawing has 1 to {MAX_PARTS} parts; this has {}",
                d.parts.len()
            )));
        }
        let frame = Rect::new(0.0, 0.0, kit.width, kit.height);
        let (panel, slide) = match place {
            Place::Beside { x, y, w, h } => {
                let at = |v: i32, side: f64| f64::from(v) / 1000.0 * side;
                let panel = Rect::new(
                    at(x, kit.width),
                    at(y, kit.height),
                    at(x + w, kit.width),
                    at(y + h, kit.height),
                );
                let slide = if panel.width() >= kit.width - 1.0 {
                    Vec2::new(0.0, -panel.y1)
                } else if panel.x0 < 1.0 {
                    Vec2::new(-panel.x1, 0.0)
                } else {
                    Vec2::new(kit.width - panel.x0, 0.0)
                };
                (panel, Some(slide))
            }
            _ => (frame, None),
        };
        let mut area = panel;
        if slide.is_some() && apps::cover(kit.width, kit.height) {
            area.y0 = area.y0.max(kit.height * apps::TOP);
        }
        let k = (area.width() / cw).min(area.height() / ch);
        let fit = Affine::translate((
            area.x0 + (area.width() - cw * k) / 2.0,
            area.y0 + (area.height() - ch * k) / 2.0,
        )) * Affine::scale(k);
        let ink = kit.look.ink;
        let mut pal = Pal {
            kit: &kit,
            muted: ink.fade(0.7),
        };
        let backdrop = color(&pal, &d.backdrop)?.map(Color::opaque);
        if let Some(b) = backdrop {
            // Far enough from the backdrop for small words to pass the contrast check.
            pal.muted = b.mix(ink, 0.65);
        }
        let Arranged {
            prims,
            written,
            tracks,
        } = arrange(&pal, d, k, fonts)?;
        if written > MAX_PARTS {
            return Err(invalid(format!(
                "a drawing has at most {MAX_PARTS} parts, each repeat's copies counted; this has {written}"
            )));
        }
        let mut parts = Vec::with_capacity(prims.len());
        for prim in &prims {
            let built = Built::new(&pal, prim, &tracks, fit, k, fonts).map_err(|e| match e {
                Error::Invalid(why) => invalid(format!("part {}: {why}", prim.number)),
                other => other,
            })?;
            parts.push(built);
        }
        let plate = match (backdrop, parts.split_first()) {
            (None, Some((first, rest))) => rest.iter().fold(first.bounds, |r, p| r.union(p.bounds)),
            _ => panel,
        };
        Ok(Drawn {
            ground: d.ground.unwrap_or(kit.look.ground),
            kit,
            backdrop,
            parts,
            plate,
            panel,
            slide,
        })
    }

    pub fn draw(&self, t: f64, fonts: &mut Fonts) -> Vec<Item> {
        let kit = &self.kit;
        let mut items = Vec::new();
        // What's filled so far, back to front: what a word's contrast is checked against.
        let mut behind: Vec<(Rect, Color)> = Vec::new();
        if let Some(slide) = self.slide {
            let length = SLIDE.min(kit.seconds / 2.0).max(1e-3);
            let k = (t / length).min((kit.seconds - t) / length).clamp(0.0, 1.0);
            items.push(Item::Group {
                transform: Affine::translate(slide * (1.0 - k * k * (3.0 - 2.0 * k))),
                opacity: 1.0,
            });
            items.push(Item::Clip(self.panel));
        }
        if let Some(c) = self.backdrop {
            let shown = match self.slide {
                Some(_) => 1.0,
                None => kit.enter(t, 0.0, 0.3).clamp(0.0, 1.0) * (1.0 - kit.exit(t)),
            };
            items.push(Item::Plate {
                rect: self.panel,
                radius: 0.0,
                color: c.fade(shown),
            });
            items.push(kit.ground(self.ground, c, self.panel, t, shown));
            behind.push((self.panel, c));
        }
        items.push(kit.group(t, self.plate.center(), Vec2::ZERO, 0.02));
        for part in &self.parts {
            part.draw(kit, t, &mut items, &mut behind, fonts);
        }
        items.push(Item::Pop);
        if self.slide.is_some() {
            items.extend([Item::Pop, Item::Pop]);
        }
        items
    }
}

impl Built {
    fn new(
        pal: &Pal,
        prim: &Prim,
        tracks: &HashMap<String, BezPath>,
        canvas: Affine,
        k: f64,
        fonts: &mut Fonts,
    ) -> Result<Built, Error> {
        let kit = pal.kit;
        let part = &prim.part;
        let fit = canvas * Affine::translate(prim.by);
        let given = [
            part.rect.is_some() && part.image.is_none(),
            part.ellipse.is_some(),
            part.line.is_some(),
            part.path.is_some(),
            part.text.is_some(),
            part.image.is_some(),
            prim.outline.is_some(),
        ];
        if given.iter().filter(|x| **x).count() != 1 {
            return Err(invalid(KINDS));
        }
        if part.image.is_some() && part.rect.is_none() {
            return Err(invalid("a picture needs rect: the box it fills"));
        }
        let boxed = |[x, y, w, h]: [f64; 4], what: &str| {
            if sane(&[x, y, w, h]) && w > 0.0 && h > 0.0 {
                Ok(Rect::new(x, y, x + w, y + h))
            } else {
                Err(invalid(format!(
                    "a {what} is x, y, width and height, with a width and a height above 0"
                )))
            }
        };
        let mut fill = color(pal, &part.fill)?;
        let mut stroke = color(pal, &part.stroke)?;
        let shaded = match &part.gradient {
            None => None,
            Some(g) => {
                if !(2..=4).contains(&g.colors.len()) {
                    return Err(invalid("a gradient has 2 to 4 colors"));
                }
                if fill.is_some() {
                    return Err(invalid("give a fill or a gradient, not both"));
                }
                let mut colors = Vec::with_capacity(g.colors.len());
                for c in &g.colors {
                    colors.extend(color(pal, c)?);
                }
                if colors.len() != g.colors.len() {
                    return Err(invalid("a gradient's colors are written as a fill"));
                }
                let angle = g.angle.unwrap_or(90.0);
                if !sane(&[angle]) {
                    return Err(invalid("a gradient's angle is in degrees"));
                }
                Some((colors, angle, g.radial))
            }
        };
        if shaded.is_some() && (part.line.is_some() || part.text.is_some() || part.image.is_some())
        {
            return Err(invalid("a gradient fills a rect, an ellipse or a path"));
        }
        if part.image.is_some() && fill.is_some() {
            return Err(invalid("a picture fills its box: it has no fill"));
        }
        let outline = if let Some(shape) = &prim.outline {
            Some(shape.clone())
        } else if let Some(b) = part.rect {
            let r = boxed(b, "rect")?;
            let radius = part.radius.unwrap_or(0.0);
            if !radius.is_finite() || radius < 0.0 {
                return Err(invalid("radius is 0 or more"));
            }
            let radius = radius.min(r.width().min(r.height()) / 2.0);
            Some(RoundedRect::from_rect(r, radius).to_path(0.05))
        } else if let Some(b) = part.ellipse {
            Some(Ellipse::from_rect(boxed(b, "ellipse")?).to_path(0.05))
        } else if let Some(points) = &part.line {
            if !(2..=64).contains(&points.len()) || !points.iter().all(|p| sane(p)) {
                return Err(invalid("a line goes through 2 to 64 points, each [x, y]"));
            }
            if fill.is_some() {
                return Err(invalid(
                    "a line has a stroke, not a fill: use a path to fill a shape",
                ));
            }
            stroke = stroke.or(Some(kit.look.ink));
            let mut path = BezPath::new();
            for (i, [x, y]) in points.iter().enumerate() {
                if i == 0 {
                    path.move_to((*x, *y));
                } else {
                    path.line_to((*x, *y));
                }
            }
            Some(path)
        } else if let Some(data) = &part.path {
            let path = (data.len() <= 4000)
                .then(|| BezPath::from_svg(data).ok())
                .flatten()
                .filter(|p| p.segments().next().is_some())
                .ok_or_else(|| {
                    invalid(
                        "a path is SVG path data of at most 4000 characters, like \"M 100 100 L 300 100\"",
                    )
                })?;
            let r = path.bounding_box();
            if !sane(&[r.x0, r.y0, r.x1, r.y1]) {
                return Err(invalid("a path stays on or near its canvas"));
            }
            Some(path)
        } else {
            None
        };
        if part.arrow && (part.rect.is_some() || part.ellipse.is_some() || part.text.is_some()) {
            return Err(invalid("an arrowhead goes on a line or a path"));
        }
        let width = part.width.unwrap_or(4.0);
        if !(0.5..=200.0).contains(&width) {
            return Err(invalid("width is 0.5 to 200"));
        }

        let mut counting = None;
        if part.text.is_none() && (part.lang.is_some() || part.count.is_some()) {
            return Err(invalid("lang and count go on text"));
        }
        if part.text.is_none() && part.enter == Some(Enter::Type) {
            return Err(invalid("only text types in"));
        }
        let (form, bounds, enter) = match (outline, &part.text) {
            (Some(path), _) => {
                if fill.is_none() && stroke.is_none() && shaded.is_none() && part.image.is_none() {
                    return Err(invalid("give it a fill, a stroke or both"));
                }
                if part.image.as_deref().is_some_and(|f| !svg(f)) && part.enter == Some(Enter::Draw)
                {
                    return Err(invalid(
                        "a PNG or JPEG can't draw on: it fades, rises, pops or cuts (an SVG draws on)",
                    ));
                }
                if part.arrow && stroke.is_none() {
                    return Err(invalid("an arrowhead needs a stroke"));
                }
                let path = fit * path;
                let pieces: Vec<(PathSeg, f64)> =
                    path.segments().map(|s| (s, s.arclen(0.05))).collect();
                let length = pieces.iter().map(|(_, l)| l).sum();
                let bounds = path.bounding_box();
                let enter = part.enter.unwrap_or(
                    if fill.is_none() && shaded.is_none() && part.image.is_none() {
                        Enter::Draw
                    } else {
                        Enter::Rise
                    },
                );
                (
                    Form::Outline {
                        path: Arc::new(path),
                        pieces,
                        length,
                    },
                    bounds,
                    enter,
                )
            }
            (None, Some(text)) => {
                let text = text.trim();
                if text.is_empty() || text.chars().count() > MAX_TEXT {
                    return Err(invalid(format!("text is 1 to {MAX_TEXT} characters")));
                }
                if stroke.is_some() {
                    return Err(invalid("text has a fill, not a stroke"));
                }
                if part.enter == Some(Enter::Draw) {
                    return Err(invalid("text can't draw on: it fades, rises, pops or cuts"));
                }
                let at = part
                    .xy
                    .filter(|p| sane(p))
                    .ok_or_else(|| invalid("text needs xy: the point its middle sits on"))?;
                let size = part.size.unwrap_or(40.0);
                if !(8.0..=600.0).contains(&size) {
                    return Err(invalid("size is 8 to 600"));
                }
                let wrap = match part.wrap {
                    Some(w) if !w.is_finite() || w < size => {
                        return Err(invalid("wrap is a width, at least the text's size"))
                    }
                    w => w.map(|w| w * k),
                };
                fill = fill.or(Some(kit.look.ink));
                let font = part
                    .font
                    .or(part.lang.as_ref().map(|_| Font::Mono))
                    .unwrap_or(Font::Text);
                let mut style = styled(kit, part, font, size, k)?;
                if part.justify && wrap.is_none() {
                    return Err(invalid("justify needs wrap: the width its lines fill"));
                }
                let enter = part.enter.unwrap_or(Enter::Rise);
                let number = match part.count {
                    None => None,
                    Some(from) if !sane(&[from]) => {
                        return Err(invalid("count is the number it counts up from"))
                    }
                    Some(from) => {
                        let number = stat::parse(text)
                            .ok_or_else(|| invalid("count needs a number in the text"))?;
                        if enter == Enter::Type {
                            return Err(invalid("a counting number comes in some way but type"));
                        }
                        style.tabular = true;
                        Some((number, from))
                    }
                };
                let inks = match &part.lang {
                    Some(lang) => {
                        let ink = color(pal, &part.fill)?.unwrap_or(kit.look.ink);
                        crate::code::inks(text, lang, ink, kit.look.accent)?
                    }
                    None => Vec::new(),
                };
                let align = part.align.unwrap_or(Align::Center);
                let mut block =
                    fonts.lay_out_justified(text, &style, wrap, align, &inks, part.justify);
                let widest = block
                    .words
                    .iter()
                    .map(|w| w.rect.width())
                    .fold(0.0, f64::max);
                if let Some(w) = wrap.filter(|w| widest > *w) {
                    style.size *= w / widest * 0.98;
                    block = fonts.lay_out_justified(text, &style, wrap, align, &inks, part.justify);
                }
                let anchor = fit * Point::new(at[0], at[1]);
                let origin = placed(&block, anchor, align);
                let bounds = Rect::from_origin_size(origin, (block.width, block.height));
                let mut marks = Vec::with_capacity(block.words.len());
                let mut letters = 0;
                for word in &block.words {
                    marks.push(letters);
                    letters += word.text.chars().count() + 1;
                }
                counting = number.map(|(number, from)| Counting {
                    number,
                    from,
                    style: style.clone(),
                    wrap,
                    align,
                    anchor,
                });
                (
                    Form::Text {
                        block,
                        origin,
                        marks,
                    },
                    bounds,
                    enter,
                )
            }
            (None, None) => return Err(invalid(KINDS)),
        };

        let tint = color(pal, &part.tint)?;
        if tint.is_some() && part.image.is_none() {
            return Err(invalid("tint goes on an image"));
        }
        let tilt = match part.tilt {
            None => [0.0, 0.0],
            Some(t) if turnable(t) => t,
            Some(_) => return Err(invalid(TILT)),
        };
        if tilt != [0.0, 0.0] || part.then.iter().any(|s| s.tilt.is_some()) {
            if part.text.is_some() {
                return Err(invalid(
                    "text doesn't turn in depth: tilt turns rects, ellipses, paths and pictures",
                ));
            }
            if part.image.as_deref().is_some_and(svg) {
                return Err(invalid("an SVG doesn't turn in depth: tilt turns rects, ellipses, paths, PNGs and JPEGs"));
            }
        }
        let blur = match part.blur {
            None => 0.0,
            Some(_) if part.image.as_deref().is_none_or(svg) => {
                return Err(invalid("blur goes on a PNG or JPEG"))
            }
            Some(b) if (0.0..=40.0).contains(&b) => b,
            Some(_) => return Err(invalid("blur is 0 to 40")),
        };
        let (mut picture, mut vector) = (None, None);
        match &part.image {
            Some(file) if svg(file) => {
                let art = crate::vector::load(std::path::Path::new(file))?;
                let art = crate::vector::placed(&art, bounds);
                vector = Some(Arc::new(match tint {
                    Some(c) => crate::vector::tinted(&art, c),
                    None => art,
                }));
            }
            Some(file) => {
                let mut image = crate::picture::load(
                    std::path::Path::new(file),
                    (bounds.width(), bounds.height()),
                )?;
                if blur > 0.0 {
                    let (w, h) = (image.width() as f64, image.height() as f64);
                    let shown = (bounds.width() / w).max(bounds.height() / h);
                    image = crate::picture::blurred(&image, blur * k / shown);
                }
                picture = Some(Arc::new(match tint {
                    Some(c) => crate::picture::tinted(&image, c),
                    None => image,
                }));
            }
            None => {}
        }
        let blend = shaded.map(|(colors, angle, radial)| {
            let c = bounds.center();
            let (w, h) = (bounds.width(), bounds.height());
            let to = if radial {
                c + Vec2::new(w.max(h) / 2.0, 0.0)
            } else {
                let d = Vec2::from_angle(angle.to_radians());
                c + d * ((w * d.x).abs() + (h * d.y).abs()) / 2.0
            };
            let from = if radial { c } else { c - (to - c) };
            Arc::new(Blend {
                from,
                to,
                radial,
                colors,
            })
        });
        let clip = match &part.clip {
            None => None,
            Some(c) => {
                let shape = match (c.rect, c.ellipse) {
                    (Some(b), None) => {
                        let r = boxed(b, "clip's rect")?;
                        let radius = c.radius.unwrap_or(0.0);
                        if !radius.is_finite() || radius < 0.0 {
                            return Err(invalid("a clip's radius is 0 or more"));
                        }
                        let radius = radius.min(r.width().min(r.height()) / 2.0);
                        RoundedRect::from_rect(r, radius).to_path(0.05)
                    }
                    (None, Some(b)) if c.radius.is_none() => {
                        Ellipse::from_rect(boxed(b, "clip's ellipse")?).to_path(0.05)
                    }
                    _ => {
                        return Err(invalid(
                            "a clip is a rect (with a radius if you like) or an ellipse",
                        ))
                    }
                };
                Some(Arc::new(fit * shape))
            }
        };
        let halo = match &part.glow {
            None => None,
            Some(g) => {
                let c = color(pal, &g.color)?
                    .ok_or_else(|| invalid("a glow needs its color, written as a fill"))?;
                let blur = g.blur.unwrap_or(24.0);
                if !(2.0..=200.0).contains(&blur) {
                    return Err(invalid("a glow's blur is 2 to 200"));
                }
                let by = match g.by {
                    Some(v) if !sane(&v) => return Err(invalid("a glow's by is [right, down]")),
                    v => v.map_or(Vec2::ZERO, |[x, y]| Vec2::new(x, y) * k),
                };
                let body = match &form {
                    Form::Outline { .. } if vector.is_some() => vector
                        .iter()
                        .map(|art| Item::Vector {
                            art: Arc::new(crate::vector::tinted(art, c)),
                            drawn: 1.0,
                        })
                        .collect(),
                    Form::Outline { path, .. } => {
                        let mut items = Vec::new();
                        if fill.is_some() || blend.is_some() || picture.is_some() {
                            items.push(Item::Shape {
                                path: path.clone(),
                                transform: Affine::IDENTITY,
                                color: c,
                            });
                        }
                        if stroke.is_some() {
                            items.push(Item::Stroke {
                                path: path.clone(),
                                color: c,
                                width: width * k,
                                flat_end: false,
                            });
                        }
                        items
                    }
                    Form::Text { block, origin, .. } => block
                        .words
                        .iter()
                        .map(|word| Item::Word {
                            word: word.clone(),
                            offset: origin.to_vec2(),
                            color: c,
                            backing: None,
                            size: block.size,
                            weight: block.weight,
                            decor: true,
                        })
                        .collect(),
                };
                let reach = bounds.inflate(width * k, width * k);
                let (sprite, area) = crate::draw::glow(&body, reach, (blur * k).max(1.0));
                Some((sprite, area + by))
            }
        };

        if part.then.len() > MAX_STEPS {
            return Err(invalid(format!(
                "a part changes in at most {MAX_STEPS} steps"
            )));
        }
        let mut steps = Vec::with_capacity(part.then.len());
        for step in &part.then {
            let change = Change {
                start: seconds("a step's at", step.at)?.unwrap_or(0.0),
                length: seconds("over", step.over)?.unwrap_or(kit.k(STEP)),
                opacity: share("opacity", step.opacity)?,
                by: step
                    .by
                    .filter(|v| sane(v))
                    .map(|[x, y]| Vec2::new(x, y) * k),
                along: if step.along.is_empty() {
                    None
                } else {
                    let mut way = BezPath::new();
                    for id in &step.along {
                        let track = tracks.get(id.as_str()).ok_or_else(|| {
                            invalid(format!(
                                "along takes the id of a link, a line or a path; \"{id}\" isn't one"
                            ))
                        })?;
                        for el in (canvas * track).elements() {
                            match (el, way.elements().is_empty()) {
                                (PathEl::MoveTo(p), false) => way.line_to(*p),
                                _ => way.push(*el),
                            }
                        }
                    }
                    let pieces = way.segments().map(|s| (s, s.arclen(0.05))).collect();
                    Some(Arc::new(pieces))
                },
                scale: match step.scale {
                    Some(s) if !(0.05..=20.0).contains(&s) => {
                        return Err(invalid("scale is 0.05 to 20"))
                    }
                    s => s,
                },
                draw: share("draw", step.draw)?,
                fill: match color(pal, &step.fill)? {
                    Some(_) if blend.is_some() || picture.is_some() => {
                        return Err(invalid(
                            "a step's fill changes a part filled with one colour",
                        ))
                    }
                    f => f,
                },
                stroke: color(pal, &step.stroke)?,
                tilt: match step.tilt {
                    Some(t) if !turnable(t) => return Err(invalid(TILT)),
                    t => t,
                },
            };
            if step.by.is_some() != change.by.is_some() {
                return Err(invalid("by is how far it moves: [right, down]"));
            }
            if change.opacity.is_none()
                && change.by.is_none()
                && change.along.is_none()
                && change.scale.is_none()
                && change.draw.is_none()
                && change.fill.is_none()
                && change.stroke.is_none()
                && change.tilt.is_none()
            {
                return Err(invalid(
                    "a step changes at least one of opacity, by, along, scale, draw, fill, stroke and tilt",
                ));
            }
            steps.push(change);
        }
        steps.sort_by(|a, b| a.start.total_cmp(&b.start));

        Ok(Built {
            form,
            bounds,
            picture,
            vector,
            blend,
            halo,
            clip,
            counting,
            fill,
            stroke,
            width: width * k,
            arrow: part.arrow,
            head: ((3.0 * width + 10.0) * k, (1.3 * width + 5.0) * k),
            about: prim.about.map_or(bounds.center(), |p| fit * p),
            turn: Turn {
                pivot: prim.pivot.map_or(bounds.center(), |p| canvas * p),
                tilt,
                depth: DEPTH * k,
            },
            opacity: share("opacity", part.opacity)?.unwrap_or(1.0),
            start: seconds("at", part.at)?.unwrap_or(0.0),
            enter,
            rise: 24.0 * k,
            steps,
        })
    }

    fn draw(
        &self,
        kit: &Kit,
        t: f64,
        items: &mut Vec<Item>,
        behind: &mut Vec<(Rect, Color)>,
        fonts: &mut Fonts,
    ) {
        if t < self.start {
            return;
        }
        let came = match self.enter {
            Enter::Cut | Enter::Type => 1.0,
            Enter::Draw if self.vector.is_some() => kit.arrive(t, self.start, TRACE),
            _ => kit.arrive(t, self.start, RISE),
        };
        if came <= 0.0 {
            return;
        }
        let (mut opacity, mut shift, mut scale, mut drawn) = (self.opacity, Vec2::ZERO, 1.0, 1.0);
        let (mut fill, mut stroke) = (self.fill, self.stroke);
        let mut tilt = self.turn.tilt;
        for step in &self.steps {
            // From its first moment, so what travels a line starts on it.
            if t < step.start {
                break;
            }
            let p = kit.eased(progress(t, step.start, step.length));
            let toward = |from: f64, to: Option<f64>| to.map_or(from, |to| from + (to - from) * p);
            opacity = toward(opacity, step.opacity);
            scale = toward(scale, step.scale);
            drawn = toward(drawn, step.draw);
            if let Some(to) = step.tilt {
                tilt = [toward(tilt[0], Some(to[0])), toward(tilt[1], Some(to[1]))];
            }
            if let Some(by) = step.by {
                shift += (by - shift) * p;
            }
            if let Some(track) = &step.along {
                let length: f64 = track.iter().map(|(_, l)| l).sum();
                // Even in and out whatever the look's easing: one that
                // front-loads would have it all but arrived half-way through.
                let q = progress(t, step.start, step.length);
                let gone = q * q * (3.0 - 2.0 * q);
                if let Some((_, tip, _)) = cut(track, (length * gone).max(1e-3)) {
                    shift = tip - self.about;
                }
            }
            let tint = |from: Option<Color>, to: Option<Color>| match to {
                Some(to) => Some(from.unwrap_or(to.fade(0.0)).mix(to, p)),
                None => from,
            };
            fill = tint(fill, step.fill);
            stroke = tint(stroke, step.stroke);
        }
        let seen = came.min(1.0);
        let text = matches!(self.form, Form::Text { .. });
        match self.enter {
            Enter::Fade => opacity *= seen,
            Enter::Pop => {
                opacity *= seen;
                scale *= 0.86 + 0.14 * came;
            }
            Enter::Rise if !text => {
                opacity *= seen;
                shift.y += (1.0 - came) * self.rise;
            }
            Enter::Draw => drawn *= seen,
            Enter::Rise | Enter::Type | Enter::Cut => {}
        }
        if let Some(clip) = &self.clip {
            items.push(Item::ClipPath(clip.clone()));
        }
        items.push(Item::Group {
            transform: Affine::translate(shift) * Affine::scale_about(scale, self.about),
            opacity: opacity.clamp(0.0, 1.0),
        });
        let turn = Turn { tilt, ..self.turn };
        let turned = |p: Arc<BezPath>| {
            if tilt == [0.0, 0.0] {
                p
            } else {
                Arc::new(turn.path(&p))
            }
        };
        if let Some((sprite, area)) = &self.halo {
            let opacity = match &self.form {
                Form::Text { marks, block, .. } if self.enter == Enter::Type => {
                    let letters = marks.last().copied().unwrap_or(0)
                        + block.words.last().map_or(1, |w| w.text.chars().count());
                    (self.letters(kit, t) / letters.max(1) as f64).clamp(0.0, 1.0)
                }
                _ if text => seen,
                _ => drawn.clamp(0.0, 1.0),
            };
            items.push(if tilt == [0.0, 0.0] {
                Item::Glow {
                    sprite: sprite.clone(),
                    area: *area,
                    opacity,
                }
            } else {
                Item::Warped {
                    image: sprite.clone(),
                    rect: *area,
                    outline: turned(Arc::new(area.to_path(0.1))),
                    turn,
                    alpha: opacity,
                }
            });
        }
        match &self.form {
            Form::Outline {
                path,
                pieces,
                length,
            } => {
                let outline = turned(path.clone());
                if let Some(image) = &self.picture {
                    items.push(if tilt == [0.0, 0.0] {
                        Item::Picture {
                            image: image.clone(),
                            path: path.clone(),
                            rect: self.bounds,
                        }
                    } else {
                        Item::Warped {
                            image: image.clone(),
                            rect: self.bounds,
                            outline: outline.clone(),
                            turn,
                            alpha: 1.0,
                        }
                    });
                }
                if let Some(art) = &self.vector {
                    items.push(Item::Vector {
                        art: art.clone(),
                        drawn: drawn.clamp(0.0, 1.0),
                    });
                }
                if let Some(blend) = &self.blend {
                    items.push(Item::Graded {
                        path: outline.clone(),
                        blend: blend.clone(),
                    });
                    if let (Some(first), Some(last)) = (blend.colors.first(), blend.colors.last()) {
                        lay(behind, self.bounds, first.mix(*last, 0.5));
                    }
                }
                if let Some(c) = fill {
                    let c = if self.enter == Enter::Draw {
                        c.fade(seen)
                    } else {
                        c
                    };
                    items.push(Item::Shape {
                        path: outline.clone(),
                        transform: Affine::IDENTITY,
                        color: c,
                    });
                    lay(behind, self.bounds, c);
                }
                if let Some(color) = stroke {
                    let reach = length * drawn.clamp(0.0, 1.0);
                    let head = if self.arrow {
                        self.head.0.min(reach)
                    } else {
                        0.0
                    };
                    if drawn >= 1.0 && !self.arrow {
                        items.push(Item::Stroke {
                            path: outline.clone(),
                            color,
                            width: self.width,
                            flat_end: false,
                        });
                    } else if let Some((shaft, ..)) = cut(pieces, reach - 0.9 * head) {
                        items.push(Item::Stroke {
                            path: turned(Arc::new(shaft)),
                            color,
                            width: self.width,
                            flat_end: self.arrow,
                        });
                    }
                    if let Some((_, tip, heading)) = cut(pieces, reach).filter(|_| self.arrow) {
                        // Along the line's last stretch, so the head follows a curve in.
                        let heading = match cut(pieces, reach - head) {
                            Some((_, back, _)) if (tip - back).hypot() > 1e-6 => {
                                (tip - back) / (tip - back).hypot()
                            }
                            _ => heading,
                        };
                        let side = Vec2::new(-heading.y, heading.x) * self.head.1;
                        let base = tip - heading * head;
                        let mut arrowhead = BezPath::new();
                        arrowhead.move_to(tip);
                        arrowhead.line_to(base + side);
                        arrowhead.line_to(base - side);
                        arrowhead.close_path();
                        items.push(Item::Shape {
                            path: turned(Arc::new(arrowhead)),
                            transform: Affine::IDENTITY,
                            color,
                        });
                    }
                }
            }
            Form::Text {
                block,
                origin,
                marks,
            } => {
                let centre = self.bounds.center();
                let recounted = self.counting.as_ref().and_then(|c| {
                    let p = Ease::LAND.at(progress(
                        kit.on_frame(t),
                        self.start + kit.k(0.1),
                        kit.k(1.3),
                    ));
                    (p < 1.0).then(|| {
                        let mut n = c.number.clone();
                        n.value = c.from + (c.number.value - c.from) * p;
                        let b = fonts.lay_out(&stat::format(&n, 1.0), &c.style, c.wrap, c.align);
                        let o = placed(&b, c.anchor, c.align);
                        (b, o)
                    })
                });
                let (block, origin) = match &recounted {
                    Some((b, o)) => (b, *o),
                    None => (block, *origin),
                };
                let reveal = Reveal {
                    block,
                    origin,
                    color: fill.unwrap_or(kit.look.ink),
                    backing: behind
                        .iter()
                        .rev()
                        .find(|(r, _)| r.contains(centre))
                        .map(|(_, c)| *c),
                };
                match self.enter {
                    Enter::Type => self.typed(kit, t, &reveal, marks, items),
                    // Line by line once there are several: word by word, a long text takes too long.
                    Enter::Rise if block.lines.len() > 1 => reveal.masked(items, |w| {
                        let line = block.words.get(w).map_or(0, |w| w.line);
                        kit.arrive(t, self.start + 0.07 * line as f64, RISE)
                    }),
                    Enter::Rise => {
                        reveal.masked(items, |w| kit.arrive(t, self.start + 0.04 * w as f64, RISE))
                    }
                    _ => reveal.masked(items, |_| 1.0),
                }
            }
        }
        items.push(Item::Pop);
        if self.clip.is_some() {
            items.push(Item::Pop);
        }
    }
}

impl Built {
    fn letters(&self, kit: &Kit, t: f64) -> f64 {
        // On the frame, so the cursor jumps between letters instead of smearing.
        ((kit.on_frame(t) - self.start) / kit.k(1.0 / TYPE_RATE)).max(0.0)
    }

    fn typed(&self, kit: &Kit, t: f64, reveal: &Reveal, marks: &[usize], items: &mut Vec<Item>) {
        let block = reveal.block;
        let size = block.size;
        let off = reveal.origin.to_vec2();
        let typed = self.letters(kit, t);
        let mut cursor = block.words.first().map(|w| (w.rect.x0, w.line));
        let mut letters = 0.0;
        for (word, from) in block.words.iter().zip(marks) {
            let from = *from as f64;
            let length = word.text.chars().count().max(1) as f64;
            letters = from + length;
            if typed <= from {
                break;
            }
            let shown = ((typed - from) / length).min(1.0);
            let end = word.rect.x0 + word.rect.width() * shown;
            let line = block.lines.get(word.line).copied();
            if let (true, Some(line)) = (shown < 1.0, line) {
                let r = Rect::new(
                    word.rect.x0 - 0.2 * size,
                    line.top - 0.3 * size,
                    end,
                    line.bottom + 0.1 * size,
                );
                items.push(Item::Clip(r + off));
            }
            items.push(Item::Word {
                word: word.clone(),
                offset: off,
                color: reveal.color,
                backing: reveal.backing,
                size,
                weight: block.weight,
                decor: false,
            });
            if shown < 1.0 && line.is_some() {
                items.push(Item::Pop);
            }
            cursor = Some((end, word.line));
        }
        let done = self.start + kit.k(letters / TYPE_RATE);
        let t = kit.on_frame(t);
        let blink_on = t < done || ((t - done) / 0.5).floor() as i64 % 2 == 0;
        if let (Some((x, line)), true) = (cursor, blink_on) {
            if let Some(line) = block.lines.get(line) {
                let h = line.bottom - line.top;
                let x = x + 0.08 * size;
                items.push(Item::Plate {
                    rect: Rect::new(
                        x,
                        line.top + 0.08 * h,
                        x + 0.56 * size,
                        line.bottom - 0.08 * h,
                    ) + off,
                    radius: 0.0,
                    color: reveal.color.fade(0.85),
                });
            }
        }
    }
}

/// The first `reach` pixels of an outline, where that ends and which way
/// it's heading there. None when nothing of it is reached.
fn cut(pieces: &[(PathSeg, f64)], reach: f64) -> Option<(BezPath, Point, Vec2)> {
    let mut left = reach;
    let mut kept = Vec::new();
    for (seg, length) in pieces {
        if left <= 0.0 {
            break;
        }
        kept.push(if *length <= left {
            *seg
        } else {
            seg.subsegment(0.0..seg.inv_arclen(left, 0.05))
        });
        left -= length;
    }
    let last = kept.last()?;
    let tip = last.end();
    let back = tip - last.eval(0.9);
    let heading = if back.hypot() > 1e-9 {
        back / back.hypot()
    } else {
        Vec2::new(1.0, 0.0)
    };
    Some((BezPath::from_path_segments(kept.into_iter()), tip, heading))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Frame, Graphic, Look, Place, Renderer, Scene};

    fn part() -> Part {
        Part::default()
    }

    fn graphic(parts: Vec<Part>, (width, height): (u32, u32)) -> Graphic {
        Graphic {
            scene: Scene::Drawing(Drawing {
                size: CANVAS,
                backdrop: String::new(),
                ground: None,
                parts,
                then: Vec::new(),
            }),
            look: Look::built_in("clean").unwrap(),
            width,
            height,
            fps: 30,
            seconds: 6.0,
            place: Place::Usual,
            cut: None,
        }
    }

    /// The pixel at a point of a 1920 by 1080 canvas.
    fn at(f: &Frame, x: f64, y: f64) -> [u8; 4] {
        let k = (f.width as f64 / 1920.0).min(f.height as f64 / 1080.0);
        let px = ((f.width as f64 - 1920.0 * k) / 2.0 + x * k) as usize;
        let py = ((f.height as f64 - 1080.0 * k) / 2.0 + y * k) as usize;
        let i = (py * f.width as usize + px) * 4;
        [f.rgba[i], f.rgba[i + 1], f.rgba[i + 2], f.rgba[i + 3]]
    }

    fn refusal(parts: Vec<Part>) -> String {
        match Renderer::new().frame(&graphic(parts, (960, 540)), 1.0, 1.0) {
            Err(e) => e.to_string(),
            Ok(_) => "drawn".into(),
        }
    }

    fn red_box() -> Part {
        Part {
            rect: Some([200.0, 200.0, 400.0, 200.0]),
            fill: "#FF0000".into(),
            enter: Some(Enter::Cut),
            ..part()
        }
    }

    #[test]
    fn parts_sit_where_they_are_put_and_come_in_at_their_times() {
        let mut r = Renderer::new();
        let g = graphic(
            vec![
                red_box(),
                Part {
                    ellipse: Some([1200.0, 600.0, 300.0, 300.0]),
                    fill: "#0000FF".into(),
                    at: Some(2.0),
                    ..part()
                },
            ],
            (960, 540),
        );
        let early = r.frame(&g, 1.0, 1.0).unwrap();
        assert_eq!(at(&early, 400.0, 300.0), [255, 0, 0, 255]);
        assert_eq!(at(&early, 100.0, 100.0)[3], 0, "clear beside it");
        let mut tinted = g.clone();
        let Scene::Drawing(d) = &mut tinted.scene else {
            panic!("{:?}", tinted.scene)
        };
        d.parts[0].fill = "#FF0000/40".into();
        assert_eq!(
            at(&r.frame(&tinted, 1.0, 1.0).unwrap(), 400.0, 300.0),
            [255, 0, 0, 102]
        );
        assert_eq!(at(&early, 1350.0, 750.0)[3], 0, "not in yet");
        let rising = at(&r.frame(&g, 2.1, 1.0).unwrap(), 1350.0, 750.0);
        assert!(rising[3] > 0 && rising[3] < 255, "fading in: {rising:?}");
        assert_eq!(
            at(&r.frame(&g, 3.5, 1.0).unwrap(), 1350.0, 750.0),
            [0, 0, 255, 255]
        );
    }

    #[test]
    fn a_wide_canvas_is_fitted_whole_into_a_tall_frame() {
        let mut r = Renderer::new();
        let tall = r
            .frame(&graphic(vec![red_box()], (540, 960)), 1.0, 1.0)
            .unwrap();
        assert_eq!(at(&tall, 400.0, 300.0), [255, 0, 0, 255]);
        // The canvas is 540 wide there, so 304 high, in the middle of 960.
        let row = |y: usize| tall.rgba[(y * 540 + 112) * 4 + 3];
        assert_eq!((row(300), row(400)), (0, 255));
    }

    #[test]
    fn a_line_draws_on_from_its_first_point_and_ends_in_its_arrowhead() {
        let mut r = Renderer::new();
        let g = graphic(
            vec![Part {
                line: Some(vec![[200.0, 500.0], [1700.0, 500.0]]),
                stroke: "#00FF00".into(),
                width: Some(10.0),
                arrow: true,
                at: Some(1.0),
                ..part()
            }],
            (960, 540),
        );
        let green = |f: &Frame, x: f64, y: f64| at(f, x, y) == [0, 255, 0, 255];
        let part_way = r.frame(&g, 1.12, 1.0).unwrap();
        assert!(green(&part_way, 220.0, 500.0), "its start is drawn first");
        assert!(!green(&part_way, 1600.0, 500.0), "its end isn't yet");
        let done = r.frame(&g, 3.0, 1.0).unwrap();
        assert!(green(&done, 1000.0, 500.0));
        // Wider than the line just behind the tip: the arrowhead.
        assert!(green(&done, 1670.0, 510.0) && !green(&done, 1000.0, 510.0));
        assert!(!green(&done, 1720.0, 500.0), "nothing past its last point");
    }

    #[test]
    fn a_step_changes_a_part_from_what_it_was_over_its_time() {
        let mut r = Renderer::new();
        let mut boxed = red_box();
        boxed.then = vec![
            Step {
                at: Some(2.0),
                over: Some(1.0),
                opacity: Some(0.2),
                ..Step::default()
            },
            Step {
                at: Some(4.0),
                over: Some(0.5),
                fill: "accent".into(),
                opacity: Some(1.0),
                ..Step::default()
            },
        ];
        let g = graphic(vec![boxed], (960, 540));
        let mut px = |t: f64| at(&r.frame(&g, t, 1.0).unwrap(), 400.0, 300.0);
        assert_eq!(px(1.9), [255, 0, 0, 255]);
        let (half, dim) = (px(2.4)[3], px(3.5)[3]);
        assert!(half < 255 && half > dim, "on its way: {half} then {dim}");
        assert!(dim.abs_diff(51) <= 2, "a fifth as solid: {dim}");
        let accent = Look::built_in("clean").unwrap().accent;
        assert_eq!(px(5.0), [accent.r, accent.g, accent.b, 255]);
    }

    #[test]
    fn words_sit_on_their_point_and_read_against_the_box_behind_them() {
        let mut r = Renderer::new();
        let label = |fill: &str| Part {
            text: Some("Load balancer".into()),
            xy: Some([960.0, 540.0]),
            size: Some(56.0),
            fill: fill.into(),
            ..part()
        };
        let dark_plate = || Part {
            rect: Some([560.0, 400.0, 800.0, 280.0]),
            radius: Some(32.0),
            fill: "#101010".into(),
            ..part()
        };
        let plate = dark_plate();
        let g = graphic(vec![plate.clone(), label("#FFFFFF")], (1920, 1080));
        let f = r.frame(&g, 3.0, 1.0).unwrap();
        let lit: Vec<usize> = (0..f.rgba.len() / 4)
            .filter(|i| f.rgba[i * 4] > 200)
            .collect();
        let (xs, ys) = (
            lit.iter().map(|i| i % 1920).sum::<usize>() / lit.len(),
            lit.iter().map(|i| i / 1920).sum::<usize>() / lit.len(),
        );
        assert!(xs.abs_diff(960) < 12 && ys.abs_diff(540) < 12, "{xs},{ys}");
        let passed = |g: &Graphic| {
            let checks = Renderer::new().render(g, 0.2, |_| Ok(())).unwrap();
            checks
                .into_iter()
                .filter(|c| !c.passed)
                .map(|c| c.name)
                .collect::<Vec<_>>()
        };
        assert_eq!(passed(&g), Vec::<String>::new());
        // Dark words on the dark box: the contrast check sees the box, not the picture.
        let dark = graphic(vec![plate, label("#181818")], (1920, 1080));
        assert_eq!(passed(&dark).len(), 1, "{:?}", passed(&dark));
        // A faint box on a white backdrop is still light behind dark words.
        let faint = Part {
            fill: "#000000/6".into(),
            ..dark_plate()
        };
        let small = Part {
            size: Some(30.0),
            ..label("#111111")
        };
        let mut on_white = graphic(vec![faint, small], (1920, 1080));
        if let Scene::Drawing(d) = &mut on_white.scene {
            d.backdrop = "#FFFFFF".into();
        }
        assert_eq!(passed(&on_white), Vec::<String>::new());
    }

    #[test]
    fn a_backdrop_fills_the_frame_whatever_its_shape() {
        let mut g = graphic(vec![red_box()], (540, 960));
        let Scene::Drawing(d) = &mut g.scene else {
            panic!("{:?}", g.scene)
        };
        d.backdrop = "#000000".into();
        let f = Renderer::new().frame(&g, 3.0, 1.0).unwrap();
        assert!(f.rgba.as_chunks::<4>().0.iter().all(|p| p[3] == 255));
    }

    #[test]
    fn a_gradient_runs_from_its_first_colour_to_its_last_across_the_part() {
        let mut r = Renderer::new();
        let shaded = |angle: f64| Part {
            rect: Some([200.0, 200.0, 800.0, 400.0]),
            gradient: Some(Gradient {
                colors: vec!["#FF0000".into(), "#0000FF".into()],
                angle: Some(angle),
                radial: false,
            }),
            enter: Some(Enter::Cut),
            ..part()
        };
        let down = r
            .frame(&graphic(vec![shaded(90.0)], (960, 540)), 1.0, 1.0)
            .unwrap();
        let (top, bottom) = (at(&down, 600.0, 210.0), at(&down, 600.0, 590.0));
        assert!(top[0] > 200 && top[2] < 50, "red at the top: {top:?}");
        assert!(
            bottom[2] > 200 && bottom[0] < 50,
            "blue at the bottom: {bottom:?}"
        );
        let across = r
            .frame(&graphic(vec![shaded(0.0)], (960, 540)), 1.0, 1.0)
            .unwrap();
        let (left, right) = (at(&across, 210.0, 400.0), at(&across, 990.0, 400.0));
        assert!(left[0] > 200 && right[2] > 200, "{left:?} to {right:?}");
    }

    #[test]
    fn a_glow_spreads_past_its_part_and_a_clip_cuts_it_away() {
        let mut r = Renderer::new();
        let glowing = Part {
            glow: Some(Glow {
                color: "#00FF00".into(),
                blur: Some(30.0),
                by: None,
            }),
            ..red_box()
        };
        let f = r
            .frame(&graphic(vec![glowing.clone()], (960, 540)), 1.0, 1.0)
            .unwrap();
        assert_eq!(
            at(&f, 400.0, 300.0),
            [255, 0, 0, 255],
            "the part stays on top"
        );
        let beside = at(&f, 400.0, 430.0);
        assert!(
            beside[1] > 20 && beside[0] == 0,
            "green just past it: {beside:?}"
        );
        assert_eq!(at(&f, 400.0, 700.0)[3], 0, "and gone further out");

        let clipped = Part {
            clip: Some(Clip {
                rect: Some([200.0, 200.0, 200.0, 200.0]),
                ..Clip::default()
            }),
            ..red_box()
        };
        let f = r
            .frame(&graphic(vec![clipped], (960, 540)), 1.0, 1.0)
            .unwrap();
        assert_eq!(at(&f, 300.0, 300.0), [255, 0, 0, 255]);
        assert_eq!(at(&f, 500.0, 300.0)[3], 0, "cut away outside its clip");
    }

    #[test]
    fn a_picture_fills_its_box() {
        let dir = std::env::temp_dir().join(format!("denkocut-picture-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("green.png");
        let mut green = Pixmap::new(8, 4);
        for px in green.data_as_u8_slice_mut().as_chunks_mut::<4>().0 {
            px.copy_from_slice(&[0, 255, 0, 255]);
        }
        std::fs::write(&file, green.into_png().unwrap()).unwrap();
        let photo = Part {
            image: Some(file.display().to_string()),
            rect: Some([200.0, 200.0, 400.0, 200.0]),
            radius: Some(40.0),
            enter: Some(Enter::Cut),
            ..part()
        };
        let f = Renderer::new()
            .frame(&graphic(vec![photo.clone()], (960, 540)), 1.0, 1.0)
            .unwrap();
        assert_eq!(at(&f, 400.0, 300.0), [0, 255, 0, 255]);
        assert_eq!(at(&f, 203.0, 203.0)[3], 0, "its corner is rounded off");
        let missing = Part {
            image: Some(dir.join("gone.png").display().to_string()),
            ..photo.clone()
        };
        assert!(refusal(vec![missing]).starts_with("part 1: couldn't read the picture"));
        let filled = Part {
            fill: "ink".into(),
            ..photo
        };
        assert!(refusal(vec![filled]).contains("no fill"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_svg_logo_is_drawn_whole_draws_on_and_takes_a_tint() {
        let dir = std::env::temp_dir().join(format!("denkocut-svg-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("mark.svg");
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="50"><rect width="100" height="50" fill="#00ff00"/></svg>"##;
        std::fs::write(&file, svg).unwrap();
        let logo = Part {
            image: Some(file.display().to_string()),
            rect: Some([200.0, 200.0, 400.0, 400.0]),
            enter: Some(Enter::Cut),
            ..part()
        };
        let mut r = Renderer::new();
        let f = r
            .frame(&graphic(vec![logo.clone()], (960, 540)), 1.0, 1.0)
            .unwrap();
        assert_eq!(
            at(&f, 400.0, 400.0),
            [0, 255, 0, 255],
            "whole, in the middle of its box"
        );
        assert_eq!(at(&f, 400.0, 250.0)[3], 0, "not stretched to fill it");
        let tinted = Part {
            tint: "#FF0000".into(),
            ..logo.clone()
        };
        let f = r
            .frame(&graphic(vec![tinted], (960, 540)), 1.0, 1.0)
            .unwrap();
        assert_eq!(at(&f, 400.0, 400.0), [255, 0, 0, 255]);
        let drawing_on = Part {
            enter: Some(Enter::Draw),
            ..logo.clone()
        };
        let g = graphic(vec![drawing_on], (960, 540));
        let early = r.frame(&g, 0.15, 1.0).unwrap();
        assert_eq!(at(&early, 400.0, 400.0)[3], 0, "its outline comes first");
        assert_ne!(at(&early, 200.0, 300.0)[3], 0, "traced along its edge");
        assert_eq!(
            at(&r.frame(&g, 3.0, 1.0).unwrap(), 400.0, 400.0),
            [0, 255, 0, 255]
        );
        assert!(refusal(vec![Part {
            tint: "ink".into(),
            ..red_box()
        }])
        .contains("tint goes on an image"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_mono_face_gives_every_letter_the_same_width() {
        let kit_width = |text: &str| {
            let mut fonts = Fonts::new();
            let kit = Kit::new(&graphic(vec![red_box()], (1920, 1080)), &mut fonts).unwrap();
            fonts
                .lay_out(text, &kit.mono(40.0), None, Align::Start)
                .width
        };
        assert!((kit_width("iiii") - kit_width("WWWW")).abs() < 0.5);
    }

    fn lit(f: &Frame) -> usize {
        f.rgba
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[3] > 128)
            .count()
    }

    fn words(text: &str) -> Part {
        Part {
            text: Some(text.into()),
            xy: Some([960.0, 540.0]),
            size: Some(64.0),
            fill: "#FFFFFF".into(),
            ..part()
        }
    }

    #[test]
    fn code_is_coloured_from_the_look() {
        let accent = Look::built_in("clean").unwrap().accent;
        let accented = |p: Part| {
            let f = Renderer::new()
                .frame(&graphic(vec![p], (960, 540)), 3.0, 1.0)
                .unwrap();
            f.rgba
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|p| p[..3] == [accent.r, accent.g, accent.b] && p[3] == 255)
                .count()
        };
        let code = Part {
            lang: Some("rust".into()),
            ..words("fn main() { let x = 1; }")
        };
        assert!(accented(code) > 50, "keywords in the accent");
        assert_eq!(accented(words("fn main() { let x = 1; }")), 0);
    }

    #[test]
    fn typed_text_comes_in_letter_by_letter_behind_a_blinking_cursor() {
        let mut r = Renderer::new();
        let typed = Part {
            enter: Some(Enter::Type),
            at: Some(1.0),
            ..words("npm install denkocut")
        };
        let g = graphic(vec![typed], (960, 540));
        let mut shown = |t: f64| lit(&r.frame(&g, t, 1.0).unwrap());
        // Just past its start: the frame at it is blurred with the one before.
        // 20 letters: typed by 1.67 s, then half a second lit, half dark.
        let (start, part_way, done) = (shown(1.02), shown(1.3), shown(2.0));
        assert!(
            start > 0,
            "the cursor is there before a letter is: {start} {part_way} {done}"
        );
        assert!(
            part_way > start && done > part_way,
            "{start} {part_way} {done}"
        );
        let (on, off) = (shown(2.0), shown(2.4));
        assert!(
            on > off,
            "the cursor blinks once it's done: {on} then {off}"
        );
    }

    #[test]
    fn a_number_counts_up_to_what_the_text_says() {
        let counting = graphic(
            vec![Part {
                count: Some(0.0),
                ..words("$1,200")
            }],
            (960, 540),
        );
        let mut fonts = Fonts::new();
        let kit = Kit::new(&counting, &mut fonts).unwrap();
        let Scene::Drawing(d) = &counting.scene else {
            panic!("{:?}", counting.scene)
        };
        let drawn = Drawn::new(kit, d, Place::Usual, &mut fonts).unwrap();
        let mut said = |t: f64| -> Vec<String> {
            crate::draw::seen(&drawn.draw(t, &mut fonts))
                .iter()
                .map(|s| s.word.text.clone())
                .collect()
        };
        let during = said(0.6);
        assert!(
            during != ["$1,200"] && during[0].starts_with('$'),
            "{during:?}"
        );
        assert_eq!(said(3.0), ["$1,200"]);
        assert!(refusal(vec![Part {
            count: Some(0.0),
            ..words("no number")
        }])
        .contains("count needs a number"));
    }

    #[test]
    fn a_repeated_part_is_drawn_again_moved_and_later_each_time() {
        let mut row = red_box();
        row.repeat = Some(Repeat {
            times: 3,
            by: [500.0, 0.0],
            every: Some(1.0),
        });
        row.enter = Some(Enter::Cut);
        let g = graphic(vec![row], (960, 540));
        let mut r = Renderer::new();
        let early = r.frame(&g, 0.5, 1.0).unwrap();
        assert_eq!(at(&early, 400.0, 300.0), [255, 0, 0, 255]);
        assert_eq!(at(&early, 900.0, 300.0)[3], 0, "the second isn't in yet");
        let all = r.frame(&g, 2.5, 1.0).unwrap();
        for x in [400.0, 900.0, 1400.0] {
            assert_eq!(at(&all, x, 300.0), [255, 0, 0, 255], "a copy at {x}");
        }
        let labels = copies(&Part {
            repeat: Some(Repeat {
                times: 3,
                by: [0.0, 100.0],
                every: None,
            }),
            ..words("Server {#}")
        })
        .unwrap();
        let texts: Vec<_> = labels
            .iter()
            .map(|(p, _)| p.text.clone().unwrap())
            .collect();
        assert_eq!(texts, ["Server 1", "Server 2", "Server 3"]);
        assert_eq!(labels[2].1, Vec2::new(0.0, 200.0));
        let mut many = red_box();
        many.repeat = Some(Repeat {
            times: 50,
            by: [1.0, 0.0],
            every: None,
        });
        assert!(refusal(vec![
            many.clone(),
            many.clone(),
            many.clone(),
            many.clone(),
            many
        ])
        .contains("each repeat's copies counted"));
    }

    #[test]
    fn the_skills_recipes_draw_and_pass_every_check_in_every_look() {
        let parts = [
            include_str!("../../../../plugins/denkocut/skills/broll-taste/drawings.md"),
            include_str!("../../../../plugins/denkocut/skills/broll-taste/cards.md"),
        ];
        let stem = std::env::temp_dir().join(format!("denkocut-recipe-{}", std::process::id()));
        let (screen, logo) = (stem.with_extension("png"), stem.with_extension("svg"));
        let page = Frame {
            width: 1920,
            height: 1080,
            rgba: [246, 247, 249, 255].repeat(1920 * 1080),
        };
        std::fs::write(&screen, page.png().unwrap()).unwrap();
        std::fs::write(
            &logo,
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 120 40"><rect width="40" height="40" rx="10" fill="#f2552c"/><rect x="50" y="12" width="70" height="16" rx="8" fill="#1f2937"/></svg>"##,
        )
        .unwrap();
        let blocks = |text: &'static str| -> Vec<&'static str> {
            text.split("```json")
                .skip(1)
                .filter_map(|b| b.split("```").next())
                .collect()
        };
        assert_eq!((blocks(parts[0]).len(), blocks(parts[1]).len()), (13, 10));
        for block in parts.into_iter().flat_map(blocks) {
            let mut drawing: Drawing = serde_json::from_str(block).unwrap();
            for part in &mut drawing.parts {
                if let Some(file) = &part.image {
                    let stand_in = if svg(file) { &logo } else { &screen };
                    part.image = Some(stand_in.display().to_string());
                }
            }
            for look in crate::look::LOOKS {
                let g = Graphic {
                    scene: Scene::Drawing(drawing.clone()),
                    look: Look::built_in(look).unwrap(),
                    seconds: 7.0,
                    ..graphic(Vec::new(), (1920, 1080))
                };
                let failed: Vec<String> = Renderer::new()
                    .render(&g, 0.2, |_| Ok(()))
                    .unwrap()
                    .into_iter()
                    .filter(|c| !c.passed)
                    .map(|c| format!("{}: {}", c.name, c.detail))
                    .collect();
                assert!(failed.is_empty(), "{look}, {:?}: {failed:?}", &block[..80]);
            }
        }
        let _ = std::fs::remove_file(screen);
        let _ = std::fs::remove_file(logo);
    }

    #[test]
    fn a_part_that_cant_be_drawn_is_refused_by_its_number_with_the_reason() {
        let two = Part {
            ellipse: Some([0.0, 0.0, 10.0, 10.0]),
            ..red_box()
        };
        assert!(refusal(vec![red_box(), two]).starts_with("part 2: give exactly one of"));
        assert!(refusal(vec![part()]).contains("exactly one of"));
        let colour = Part {
            fill: "blue".into(),
            ..red_box()
        };
        assert!(refusal(vec![colour]).contains("\"blue\" isn't"));
        let tint = Part {
            fill: "#FF0000/150".into(),
            ..red_box()
        };
        assert!(refusal(vec![tint]).contains("\"#FF0000/150\" isn't"));
        let bare = Part {
            fill: String::new(),
            ..red_box()
        };
        assert!(refusal(vec![bare]).contains("a fill, a stroke or both"));
        let nowhere = Part {
            text: Some("Hi".into()),
            ..part()
        };
        assert!(refusal(vec![nowhere]).contains("text needs xy"));
        let scribble = Part {
            path: Some("not a path".into()),
            stroke: "ink".into(),
            ..part()
        };
        assert!(refusal(vec![scribble]).contains("SVG path data"));
        let idle = Part {
            then: vec![Step {
                at: Some(1.0),
                ..Step::default()
            }],
            ..red_box()
        };
        assert!(refusal(vec![idle]).contains("changes at least one"));
        assert!(refusal(Vec::new()).contains("1 to 200 parts"));
    }

    #[test]
    fn a_drawing_reads_from_json_keeps_it_short_and_refuses_a_misspelt_field() {
        let json = r##"{"component":"drawing","parts":[{"rect":[0,0,100,50],"fill":"ink"},{"line":[[0,0],[9,9]],"on":"load balancer","then":[{"at":2,"draw":0}]}]}"##;
        let scene: Scene = serde_json::from_str(json).unwrap();
        let Scene::Drawing(d) = &scene else {
            panic!("{scene:?}")
        };
        assert_eq!((d.size, d.parts.len()), (CANVAS, 2));
        assert_eq!(d.parts[1].on, "load balancer");
        let written = serde_json::to_string(&scene).unwrap();
        assert_eq!(serde_json::from_str::<Scene>(&written).unwrap(), scene);
        for left_out in ["size", "backdrop", "opacity", "arrow", "enter"] {
            assert!(!written.contains(left_out), "{left_out} in {written}");
        }
        let typo = r#"{"component":"drawing","parts":[{"rect":[0,0,1,1],"colour":"ink"}]}"#;
        let e = serde_json::from_str::<Scene>(typo).unwrap_err().to_string();
        assert!(e.contains("colour"), "{e}");
    }
    fn grounded(ground: Option<Ground>, backdrop: &str) -> Graphic {
        let mut g = graphic(vec![red_box()], (480, 270));
        let Scene::Drawing(d) = &mut g.scene else {
            panic!("{:?}", g.scene)
        };
        d.ground = ground;
        d.backdrop = backdrop.into();
        g
    }

    #[test]
    fn a_ground_moves_behind_the_parts_and_only_with_a_backdrop() {
        let mut r = Renderer::new();
        let corner =
            |r: &mut Renderer, g: &Graphic, t: f64| at(&r.frame(g, t, 1.0).unwrap(), 1700.0, 150.0);
        let flat = grounded(Some(Ground::Flat), "#202020");
        assert_eq!(corner(&mut r, &flat, 1.0), [32, 32, 32, 255]);
        let drifting = grounded(Some(Ground::Gradient), "#202020");
        let (early, late) = (
            corner(&mut r, &drifting, 1.0),
            corner(&mut r, &drifting, 3.0),
        );
        assert_ne!(early, late, "a gradient drifts");
        assert_eq!(early[3], 255);
        let still = grounded(Some(Ground::Paper), "#202020");
        assert_eq!(
            corner(&mut r, &still, 1.0),
            corner(&mut r, &still, 3.0),
            "paper holds"
        );
        let inside = at(&r.frame(&drifting, 1.0, 1.0).unwrap(), 400.0, 300.0);
        assert_eq!(inside, [255, 0, 0, 255], "parts stay over the ground");
        let bare = grounded(Some(Ground::Gradient), "");
        assert_eq!(corner(&mut r, &bare, 1.0)[3], 0, "no backdrop, no ground");
        let looks = grounded(None, "#202020");
        assert_ne!(
            corner(&mut r, &looks, 1.0),
            [32, 32, 32, 255],
            "the clean look's contour lines"
        );
    }

    /// Left edge, right edge, pixels drawn.
    fn ink(parts: Vec<Part>) -> (usize, usize, usize) {
        let f = Renderer::new()
            .frame(&graphic(parts, (1920, 1080)), 3.0, 1.0)
            .unwrap();
        let (mut left, mut right, mut count) = (usize::MAX, 0, 0);
        for (i, px) in f.rgba.chunks(4).enumerate() {
            if px[3] > 128 {
                let x = i % f.width as usize;
                (left, right, count) = (left.min(x), right.max(x), count + 1);
            }
        }
        (left, right, count)
    }

    fn set(text: &str, font: Font) -> Part {
        Part {
            text: Some(text.into()),
            xy: Some([960.0, 540.0]),
            size: Some(120.0),
            font: Some(font),
            enter: Some(Enter::Cut),
            ..part()
        }
    }

    #[test]
    fn text_takes_its_own_face_weight_slant_and_spacing() {
        let span = |p: Part| {
            let (l, r, _) = ink(vec![p]);
            r - l
        };
        let sans = span(set("MOTION", Font::Sans));
        let condensed = span(set("MOTION", Font::Condensed));
        assert!(
            condensed < sans * 9 / 10,
            "condensed is narrow: {condensed} against {sans}"
        );
        assert!(
            span(Part {
                spacing: Some(0.3),
                ..set("MOTION", Font::Sans)
            }) > sans * 6 / 5
        );
        let weighed = |w: f64| {
            ink(vec![Part {
                weight: Some(w),
                ..set("MOTION", Font::Condensed)
            }])
            .2
        };
        assert!(weighed(700.0) > weighed(300.0) * 3 / 2, "Oswald's weights");
        for font in [Font::Sans, Font::Serif] {
            let upright = ink(vec![set("lI", font)]);
            let leaning = ink(vec![Part {
                italic: true,
                ..set("lI", font)
            }]);
            assert_ne!(upright, leaning, "{font:?} italic");
        }
        assert!(refusal(vec![Part {
            weight: Some(1000.0),
            ..set("a", Font::Sans)
        }])
        .contains("100 to 900"));
        assert!(refusal(vec![Part {
            justify: true,
            ..set("a b", Font::Sans)
        }])
        .contains("needs wrap"));
    }

    #[test]
    fn justified_lines_fill_the_wrap_and_long_words_shrink_to_it() {
        let text = "ship small changes often and keep every one of them easy to undo";
        let lines = |justify: bool| {
            ink(vec![Part {
                xy: Some([200.0, 540.0]),
                align: Some(Align::Start),
                size: Some(60.0),
                wrap: Some(900.0),
                justify,
                ..set(text, Font::Text)
            }])
        };
        let (left, right, _) = lines(true);
        assert!((right - left) as f64 > 900.0 * 0.98, "{left}..{right}");
        assert!(lines(false).1 < right);
        let long = ink(vec![Part {
            wrap: Some(300.0),
            ..set("Unbelievably", Font::Display)
        }]);
        assert!(long.1 - long.0 <= 300, "{long:?}");
    }

    #[test]
    fn chat_bubbles_line_up_by_their_edge_and_a_reply_takes_the_accent() {
        let bubble = |shape: NodeShape, x: f64, align: Align| Part {
            node: Some("ok".into()),
            shape: Some(shape),
            xy: Some([x, 540.0]),
            align: Some(align),
            enter: Some(Enter::Cut),
            ..part()
        };
        let g = graphic(
            vec![
                bubble(NodeShape::Message, 400.0, Align::Start),
                bubble(NodeShape::Reply, 1500.0, Align::End),
            ],
            (1920, 1080),
        );
        let f = Renderer::new().frame(&g, 1.0, 1.0).unwrap();
        assert_eq!(at(&f, 390.0, 540.0)[3], 0, "nothing left of the message");
        assert!(at(&f, 410.0, 540.0)[3] > 200, "the surface fills it");
        let accent = Look::built_in("clean").unwrap().accent;
        assert_eq!(at(&f, 1490.0, 540.0), [accent.r, accent.g, accent.b, 255]);
        assert_eq!(at(&f, 1510.0, 540.0)[3], 0, "nothing right of the reply");
    }

    fn red_height(f: &Frame, x: f64) -> usize {
        (0..1080)
            .step_by(2)
            .filter(|y| at(f, x, *y as f64)[0] > 200 && at(f, x, *y as f64)[3] > 200)
            .count()
    }

    #[test]
    fn a_turned_picture_and_its_shadow_have_no_seams() {
        let turned = Part {
            rect: Some([660.0, 340.0, 600.0, 300.0]),
            tilt: Some([8.0, -24.0]),
            enter: Some(Enter::Cut),
            ..part()
        };
        let mut shown = vec![(
            700,
            Part {
                fill: "#ff0000".into(),
                glow: Some(Glow {
                    color: "#000000".into(),
                    blur: Some(60.0),
                    by: Some([0.0, 60.0]),
                }),
                ..turned.clone()
            },
        )];
        let stem = std::env::temp_dir().join(format!("denkocut-turned-{}", std::process::id()));
        for alpha in [255, 128] {
            let mut plain = Pixmap::new(60, 30);
            plain.data_as_u8_slice_mut().fill(alpha);
            let file = stem.with_extension(format!("{alpha}.png"));
            std::fs::write(&file, plain.into_png().unwrap()).unwrap();
            shown.push((
                500,
                Part {
                    image: Some(file.display().to_string()),
                    ..turned.clone()
                },
            ));
        }
        for (y, p) in shown {
            let file = p.image.clone();
            let f = Renderer::new()
                .frame(&graphic(vec![p], (1920, 1080)), 1.0, 1.0)
                .unwrap();
            let shade = |x: usize, y: usize| f.rgba[(y * f.width as usize + x) * 4 + 3] as i32;
            assert!(shade(960, y) > 60, "the line runs through it: {file:?}");
            let worst = (750..1170)
                .flat_map(|x| (y - 20..y + 20).map(move |y| (x, y)))
                .map(|(x, y)| (shade(x, y) - (shade(x - 3, y) + shade(x + 3, y)) / 2).abs())
                .max();
            assert!(worst <= Some(3), "a seam in {file:?}: {worst:?}");
            if let Some(file) = file {
                std::fs::remove_file(file).unwrap();
            }
        }
    }

    #[test]
    fn a_part_turns_in_depth_and_a_row_turns_as_one_plane() {
        let mut r = Renderer::new();
        let turned = Part {
            rect: Some([760.0, 340.0, 400.0, 400.0]),
            tilt: Some([0.0, 40.0]),
            ..red_box()
        };
        let f = r
            .frame(&graphic(vec![turned.clone()], (960, 540)), 1.0, 1.0)
            .unwrap();
        let (near, far) = (red_height(&f, 800.0), red_height(&f, 1100.0));
        assert!(
            near > far + 20,
            "its right side is further away: {near} against {far}"
        );
        let row = vec![
            Part {
                id: "a".into(),
                rect: Some([0.0, 0.0, 300.0, 300.0]),
                ..red_box()
            },
            Part {
                id: "b".into(),
                rect: Some([0.0, 0.0, 300.0, 300.0]),
                ..red_box()
            },
            Part {
                row: Some(vec!["a".into(), "b".into()]),
                tilt: Some([0.0, 40.0]),
                ..part()
            },
        ];
        let f = r.frame(&graphic(row, (960, 540)), 1.0, 1.0).unwrap();
        let (left, right) = (red_height(&f, 700.0), red_height(&f, 1200.0));
        assert!(
            left > right + 20,
            "the row's far end is smaller: {left} against {right}"
        );
        let mut turning = graphic(vec![turned.clone()], (960, 540));
        let Scene::Drawing(d) = &mut turning.scene else {
            panic!("{:?}", turning.scene)
        };
        d.parts[0].then = vec![Step {
            at: Some(2.0),
            over: Some(0.5),
            tilt: Some([0.0, 0.0]),
            ..Step::default()
        }];
        let f = r.frame(&turning, 3.0, 1.0).unwrap();
        assert_eq!(
            red_height(&f, 800.0),
            red_height(&f, 1100.0),
            "turned back flat"
        );
        let words = Part {
            text: Some("hi".into()),
            xy: Some([500.0, 500.0]),
            tilt: Some([0.0, 10.0]),
            ..part()
        };
        assert!(refusal(vec![words]).contains("text doesn't turn"));
        assert!(refusal(vec![Part {
            tilt: Some([0.0, 95.0]),
            ..red_box()
        }])
        .contains("-80 to 80"));
        assert!(refusal(vec![Part {
            blur: Some(4.0),
            ..red_box()
        }])
        .contains("blur goes on a PNG or JPEG"));
        let node_row = vec![
            Part {
                id: "n".into(),
                node: Some("api".into()),
                ..part()
            },
            Part {
                row: Some(vec!["n".into()]),
                tilt: Some([0.0, 20.0]),
                ..part()
            },
        ];
        assert!(refusal(node_row).contains("holds only rects"));
        let words_row = vec![
            Part {
                id: "w".into(),
                text: Some("hi".into()),
                ..part()
            },
            Part {
                row: Some(vec!["w".into()]),
                tilt: Some([0.0, 20.0]),
                ..part()
            },
        ];
        assert!(refusal(words_row).contains("holds only rects"));
    }
}

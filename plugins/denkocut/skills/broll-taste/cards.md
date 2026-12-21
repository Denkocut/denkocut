# Cards: titles, brand, proof and product

A card is a full-frame drawing (`graphic --layout drawing --drawing <file>`) that carries a moment rather than a diagram: a chapter's title, a line set as type, the person's logo, a customer's words, their product, one thing against another. The `drawings` part gives the format and how to work; read it first. This part says how to make cards look rich, and gives ten recipes. Each recipe's picture is in the `drawings` folder, drawn by DenkoCut from the recipe as written (the clean look, the last frame).

## Real or nothing

Every logo, name, quote, number and screen on a card is the person's own:
- **Their logo** is the brand kit's logo file (`brand-kit` gives its path). Without one, the name in the display face stands in; never draw a logo.
- **Customers' logos** only from files the person gives for this video, and only those they say they may show. A logo wall of companies the person didn't name is a claim they didn't make.
- **A quote** is a customer's exact words, from the transcript, the brief or a message the person gives, with the name and role they gave. A chat thread is a real one they gave, its names as they wrote them.
- **Numbers** in a versus card are ones the person said or wrote, said within about 2 s of the card.
- **A screen** is the person's own screenshot (a still in `status`, as `m3`) or a frame of their screen recording.

The recipes' words, names and logos are stand-ins: every one is replaced with the person's own, and a part with nothing real to put in it is left out.

## The ground behind it

A drawing with a `backdrop` fills the frame with the look's ground (`graphics-style --ground`, the `looks` part): soft fields of the accent, paper, contour lines or rays of light, each moving slowly behind the parts. One look, one ground: every card in a video uses the look's, so they read as a set. A drawing's own `ground` overrides it only for one that must differ: `"ground": "flat"` behind a busy screenshot or a diagram whose thin links the lines would fight, or `"ground": "rays"` for the one reveal on a dark look.

## Type that carries the card

- **Faces:** `font` takes the look's `display` (titles, names) or `text` face, `mono`, or a face of its own: `serif`, `sans` or `condensed`. A card uses two faces at most. A statement card can stack a heavy condensed line over a light one and end on one word in the serif's italic in the accent; everything else keeps the look's faces.
- **Weight** (`weight`, 100 to 900), **slant** (`italic`), **letter spacing** (`spacing`, in sizes) and **line spacing** (`leading`) go on text and a node's words. Big type sets tighter (`spacing` -0.02 to -0.04 over 120); a small label in capitals sets wider (0.15 to 0.25, about 28).
- **A paragraph** of 2 to 4 lines can fill its width (`justify` with `wrap`). A word longer than `wrap` shrinks the whole text to fit.

## Pictures in depth

- **`tilt`** turns a rect, an ellipse, a path or a PNG or JPEG in depth: [top away, right side away] in degrees. A screenshot facing the words beside it turns its far side away: words on the left, [6 to 10, -20 to -28] on a screen on the right. Laid back, a screen under a title takes [18 to 24, 0].
- **One plane per card.** Several screens turn as one when the `row`, `column` or `grid` holding them has the `tilt`, about its middle.
- **It turns while it holds:** a step to a smaller tilt over the whole hold (`{"at": 0.6, "tilt": [4, -14], "over": 5}`), so the screen comes round toward the viewer. A step in the drawing's own `then` naming a row turns the row.
- **One shadow** under a turned screen (`glow` in `#000000/25` to `/30`, `blur` 30 to 44, `by` [0, 16 to 28]) turns with it. No outline as well.
- **`blur`** (4 to 8) puts a screen behind the one in focus out of focus. Only pictures blur; text never does.
- Text, nodes, icons and SVGs don't turn. Keep the words flat beside the screen.

## Logos

An SVG logo is drawn from its shapes, sharp at any size. With `"enter": "draw"` its outlines trace on, then fill: a reveal of about 1.6 s. `tint` turns a logo into one colour; use it on a wall of others' logos (`ink/70` on a light look, `muted` on a dark one) so none shouts, never on the person's own logo in a reveal. A logo in layers that tints to one colour loses the shapes cut into it: give a one-colour version of it instead. A PNG logo works too, but can't draw on.

## On a vertical video

The recipes are 16:9. On a 9:16 video, write the card again on `"size": [1080, 1920]`: one column down the middle, what sat side by side now stacked (the words over the screen, one side of a versus over the other), and a screen laid back ([18 to 24, 0]) rather than turned aside. Text is 46 or more on a tall canvas, and the top 13% and bottom 19% stay clear for the platform. Look at its still in `--target 9x16`.

## A chapter card

**When:** the video moves to its next part, and the person names it. **Picture:** `drawings/chapter.png`.

```json
{
  "backdrop": "surface",
  "parts": [
    {"text": "PART TWO", "xy": [150, 300], "align": "start", "size": 28, "spacing": 0.2, "fill": "muted", "at": 0.1},
    {"text": "02", "xy": [150, 470], "align": "start", "size": 260, "font": "condensed", "weight": 600, "fill": "accent", "at": 0.25},
    {"text": "Working offline", "xy": [150, 690], "align": "start", "size": 112, "font": "display", "at": 0.55},
    {"text": "How sync waits for a signal", "xy": [150, 800], "align": "start", "size": 44, "fill": "muted", "at": 0.8}
  ]
}
```

Flush left at 150, the right side left to the ground. The number is the accent's, in the condensed face; the title takes the look's display face. Give the number only when the chapters are numbered in the video.

## A line set as type

**When:** the person says one line the video turns on, a promise or a principle. **Picture:** `drawings/statement.png`.

```json
{
  "backdrop": "surface",
  "parts": [
    {"text": "SHIP IT", "xy": [960, 330], "size": 230, "font": "condensed", "weight": 700, "at": 0.2},
    {"text": "BEFORE IT'S", "xy": [960, 560], "size": 150, "font": "condensed", "weight": 300, "spacing": 0.02, "at": 0.7},
    {"id": "word", "text": "perfect.", "xy": [960, 770], "size": 170, "font": "serif", "italic": true, "fill": "accent", "at": 1.3, "enter": "pop", "then": [{"at": 3.4, "scale": 1.04, "over": 1.2}, {"at": 4.6, "scale": 1, "over": 1.2}]}
  ]
}
```

Three lines, three weights: heavy condensed, light condensed, and the last word in the serif's italic in the accent. Each lands on its word. The last breathes while it holds. Keep it to the person's exact words, cut to six or fewer.

## A logo reveal

**When:** the video opens or closes on the person's product or company. **Picture:** `drawings/reveal.png`.

```json
{
  "backdrop": "surface",
  "parts": [
    {"id": "mark", "image": "logo.svg", "rect": [820, 230, 280, 280], "enter": "draw", "at": 0.1, "then": [{"at": 4.0, "scale": 1.03, "over": 1.0}, {"at": 5.0, "scale": 1, "over": 1.0}]},
    {"text": "Ferrule", "xy": [960, 640], "size": 120, "font": "display", "at": 1.5},
    {"text": "Edit the video you meant to make", "xy": [960, 750], "size": 44, "fill": "muted", "at": 2.0}
  ]
}
```

The person's SVG logo draws on (its outlines, then its fills), then the name and one line under it. The logo breathes once while it holds. Put this card at the very start or the very end, once a video.

## An end card

**When:** the person tells viewers where to go next. **Picture:** `drawings/end.png`.

```json
{
  "backdrop": "surface",
  "parts": [
    {"image": "logo.svg", "rect": [900, 200, 120, 120], "at": 0.1},
    {"text": "Try it on your next video", "xy": [960, 460], "size": 96, "font": "display", "at": 0.3},
    {"text": "Free on your own computer", "xy": [960, 570], "size": 44, "fill": "muted", "at": 0.5},
    {"id": "link", "node": "ferrule.example/start", "shape": "pill", "font": "mono", "size": 40, "fill": "accent", "xy": [960, 730], "at": 0.9, "enter": "pop", "then": [{"at": 3.0, "scale": 1.04, "over": 0.8}, {"at": 3.8, "scale": 1, "over": 0.8}]}
  ]
}
```

The logo small at the top, one line in the display face, a quieter line under it, and the address as a pill in the accent, in the mono face, that pops in and breathes. The address is the one the person says or gives in the brief.

## A wall of customers' logos

**When:** the person says who uses what they make. **Picture:** `drawings/logos.png`.

```json
{
  "backdrop": "surface",
  "parts": [
    {"text": "USED BY TEAMS AT", "xy": [960, 300], "size": 28, "spacing": 0.2, "fill": "muted", "at": 0.1},
    {"id": "ridgeline", "image": "logos/ridgeline.svg", "rect": [0, 0, 370, 92], "tint": "ink/70"},
    {"id": "orbit", "image": "logos/orbit.svg", "rect": [0, 0, 370, 92], "tint": "ink/70"},
    {"id": "stackwise", "image": "logos/stackwise.svg", "rect": [0, 0, 370, 92], "tint": "ink/70"},
    {"id": "halden", "image": "logos/halden.svg", "rect": [0, 0, 370, 92], "tint": "ink/70"},
    {"id": "lumen", "image": "logos/lumen.svg", "rect": [0, 0, 370, 92], "tint": "ink/70"},
    {"id": "tessel", "image": "logos/tessel.svg", "rect": [0, 0, 370, 92], "tint": "ink/70"},
    {"id": "wavelet", "image": "logos/wavelet.svg", "rect": [0, 0, 370, 92], "tint": "ink/70"},
    {"id": "northpine", "image": "logos/northpine.svg", "rect": [0, 0, 370, 92], "tint": "ink/70"},
    {"id": "wall", "grid": ["ridgeline", "orbit", "stackwise", "halden", "lumen", "tessel", "wavelet", "northpine"], "columns": 4, "gap": 80, "xy": [960, 600], "at": 0.4, "every": 0.12}
  ]
}
```

Logos of one height in a grid four across, each a `rect` the same size (each logo is fitted inside it), tinted one colour and coming in quickly one after another. Eight at most; with fewer than four, use a row.

## A customer's words

**When:** the person quotes a customer, or a customer's message is the proof. **Picture:** `drawings/quote.png`.

```json
{
  "backdrop": "surface",
  "parts": [
    {"text": "“", "xy": [196, 400], "align": "start", "size": 240, "font": "serif", "fill": "accent", "at": 0.1},
    {"text": "We used to lose two days to every edit. Now the cut is ready before lunch, and we ship a video every week.", "xy": [300, 500], "align": "start", "size": 70, "font": "serif", "italic": true, "wrap": 1380, "leading": 1.15, "at": 0.3, "enter": "fade"},
    {"text": "Maya Okafor", "xy": [300, 760], "align": "start", "size": 44, "font": "sans", "weight": 600, "at": 1.4},
    {"text": "Head of content", "xy": [300, 820], "align": "start", "size": 36, "fill": "muted", "at": 1.6},
    {"image": "logos/halden.svg", "rect": [1440, 750, 330, 82], "tint": "muted", "at": 1.8}
  ]
}
```

The quote in the serif's italic at 64 to 72, wrapped at about 1,400, under a large opening mark in the accent. The name in the sans, the role in `muted`, the customer's logo, tinted, across from them. Cut the quote at a sentence end; two sentences at most.

## A message thread

**When:** the person shows what a user wrote to them, and what they answered. **Picture:** `drawings/thread.png`.

```json
{
  "backdrop": "surface",
  "parts": [
    {"node": "did the offline sync land? my train has no signal", "shape": "message", "wrap": 620, "size": 36, "xy": [420, 320], "align": "start", "at": 0.2},
    {"node": "shipped this morning. try it now", "shape": "reply", "wrap": 620, "size": 36, "xy": [1500, 530], "align": "end", "at": 1.2},
    {"id": "answer", "node": "it just works. wrote three pages in the tunnel", "note": "Priya, 9:41", "shape": "message", "wrap": 620, "size": 36, "xy": [420, 750], "align": "start", "at": 2.4, "enter": "pop"}
  ],
  "then": [
    {"at": 2.6, "except": ["answer"], "opacity": 0.45, "over": 0.5}
  ]
}
```

A `message` sits on the left with its tail at the bottom left; a `reply` sits on the right in the accent. `xy` with `align` is the edge each lines up on. As the last message lands, the rest dims. A name and time go in that message's `note`.

## A product shot

**When:** the person talks about what their product does, with a screenshot of it. **Picture:** `drawings/product.png`.

```json
{
  "backdrop": "surface",
  "parts": [
    {"text": "NEW IN 2.0", "xy": [150, 330], "align": "start", "size": 28, "spacing": 0.2, "fill": "accent", "at": 0.1},
    {"text": "Every export, checked", "xy": [150, 450], "align": "start", "size": 88, "font": "display", "wrap": 640, "leading": 1.05, "at": 0.25},
    {"text": "Loudness, captions and cuts, before you see it", "xy": [150, 650], "align": "start", "size": 38, "wrap": 600, "fill": "muted", "at": 0.5},
    {"image": "m4", "rect": [860, 250, 940, 529], "radius": 20, "tilt": [8, -26], "enter": "fade", "at": 0.2, "glow": {"color": "#000000/28", "blur": 44, "by": [0, 28]}, "then": [{"at": 0.6, "tilt": [4, -14], "over": 5.0}]}
  ]
}
```

Words flush left; the screenshot on the right turned to face them, with one shadow, coming round toward the viewer while it holds. Use the person's own screenshot, never another product's.

## A wall of screens

**When:** the person shows that the product has several parts, or a feature in a few places. **Picture:** `drawings/wall.png`.

```json
{
  "backdrop": "surface",
  "parts": [
    {"id": "a", "image": "m5", "rect": [0, 0, 460, 259], "radius": 14, "blur": 5, "glow": {"color": "#000000/20", "blur": 30, "by": [0, 16]}},
    {"id": "b", "image": "m4", "rect": [0, 0, 660, 371], "radius": 16, "glow": {"color": "#000000/28", "blur": 40, "by": [0, 22]}},
    {"id": "c", "image": "m3", "rect": [0, 0, 460, 259], "radius": 14, "blur": 5, "glow": {"color": "#000000/20", "blur": 30, "by": [0, 16]}},
    {"id": "screens", "row": ["a", "b", "c"], "gap": 36, "xy": [960, 540], "tilt": [16, -14], "at": 0.2, "every": 0.2}
  ],
  "then": [
    {"at": 0.8, "parts": ["screens"], "tilt": [8, -6], "over": 5.0}
  ]
}
```

Three screenshots in a row, the middle one larger and in focus, the two beside it blurred. The row turns as one plane (`tilt` on the row) and comes round over the hold (the drawing's own step naming the row).

## This against that

**When:** the person compares before and after, or their way against the usual one. **Picture:** `drawings/versus.png`.

```json
{
  "backdrop": "surface",
  "parts": [
    {"id": "l1", "rect": [150, 250, 760, 580], "radius": 24, "fill": "ink/6", "at": 0.1},
    {"id": "l2", "text": "BY HAND", "xy": [530, 360], "size": 28, "spacing": 0.2, "fill": "muted", "at": 0.2},
    {"id": "l3", "text": "2 days", "xy": [530, 530], "size": 160, "font": "condensed", "weight": 500, "at": 0.3},
    {"id": "l4", "text": "cutting, captions, checks", "xy": [530, 690], "size": 38, "fill": "muted", "at": 0.4},
    {"text": "vs", "xy": [960, 540], "size": 56, "font": "serif", "italic": true, "fill": "muted", "at": 1.0},
    {"rect": [1010, 250, 760, 580], "radius": 24, "stroke": "accent", "width": 3, "at": 1.4},
    {"text": "WITH FERRULE", "xy": [1390, 360], "size": 28, "spacing": 0.2, "fill": "accent", "at": 1.5},
    {"text": "40 min", "xy": [1390, 530], "size": 160, "font": "condensed", "weight": 500, "fill": "accent", "at": 1.6, "enter": "pop"},
    {"text": "the same video, checked", "xy": [1390, 690], "size": 38, "fill": "muted", "at": 1.7}
  ],
  "then": [
    {"at": 2.2, "parts": ["l1", "l2", "l3", "l4"], "opacity": 0.45, "over": 0.5}
  ]
}
```

Two panels of one size. The old way is a quiet fill in `muted` type; the new way is the accent's outline and number. It comes in second and pops, and as it lands the old panel dims (the drawing's own step naming its parts). Both numbers are the person's, in the same unit.

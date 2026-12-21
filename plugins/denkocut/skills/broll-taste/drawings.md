# Drawing a graphic

When no layout shows what a line holds, draw it: `graphic --layout drawing --drawing <a file holding the drawing>`. The agent guide's Drawings section gives the format; this part says when to draw, how to make a drawing look designed, how to keep the person in the picture with it, and gives thirteen recipes. Each recipe's picture is in the `drawings` folder beside this file, drawn by DenkoCut from the recipe as written (the clean look, the last frame).

## When to draw

Use a layout when one fits (`broll-taste` Showing 2): it lays itself out and keeps off the face. Draw when the line holds:
- **How parts connect,** past what a `flow` shows (2 to 4 steps in a row): branches, a hub and what it serves, a stack of layers, two sides talking back and forth, a loop.
- **Where the time or the fault is** in a pipeline, a stack or a folder of files.
- **The person's code,** when they talk through it and have no screen recording of it.
- **A command they ran** and what it printed.
- **A part of their screenshot** to zoom into and name, when a `mark`'s bar isn't enough.

Real or nothing still holds. Code comes from the person's files, the repository the brief names or their screen; commands and output are ones they ran; numbers and dates are theirs. Never invent code, output, a figure or an app's screen, and never draw another product's interface. The recipes' words and numbers are stand-ins: every one is replaced with the person's own, and a note with no real number is left out.

## How to work

1. **Start from the nearest recipe** and write the drawing to a file. Put the person's words, code and numbers in it.
2. **Name the parts and let them place themselves** (next section). Work out coordinates by hand only for what rows and links can't place.
3. **Land each part on its word:** swap each `at` for `on` (the words, as the transcript writes them), keeping `at` as the seconds after them.
4. **Look before placing:** `graphic-preview --layout drawing --drawing <file> --seconds <s> --still --strip`, then open `strip.path`: eight moments across its life, to see it come in, hold and leave. For one moment, such as a step landing, `--still --at <seconds>`. Fix the file and look again.
5. **Place it:** `graphic --moment <id> --layout drawing --drawing <file> --seconds <s>`, then `graphic-preview --item <id> --still --strip` (its `stills` over the frame it lands on, one per format) and `graphic-render --item <id>` for its checks: inside the frame, text big enough, contrast, no overlaps and always moving. On a vertical video run it with `--target 9x16` too. Fix every check that fails.
6. **When every graphic is placed,** `graphic-preview --sheet` shows them all in one picture, in the order they play: they should read as one set (`review` part).

## Name the parts and let them place themselves

A diagram is things, what joins them, and what happens to them. Write those, not coordinates:

- **A thing is a `node`:** `{"id": "api", "node": "API", "icon": "server", "note": "40 ms"}`. It's a box that fits its words, with an icon above them and a quieter note under them if given. `shape` changes what the words sit in: `box`, `pill`, `circle`, `window` (what a person sees), `cylinder` (what stores things) or `none` (a large icon with its label under it, for devices and objects).
- **Things sit in a `row`, `column` or `grid`:** `{"row": ["browser", "api", "db"], "xy": [960, 590], "gap": 130, "at": 0.4, "every": 0.8}`. The row is centred on `xy`, its nodes of one shape take one size, and its members come in one after another. A member can be another row or column, so a column of servers is one member of the row.
- **What joins them is a `link`:** `{"link": ["browser", "api"], "arrow": true}`. It runs from the edge of one to the edge of the other wherever they are, curved unless `bend` says `straight` or `elbow`, in a quiet grey, and draws on just before the part it points at comes in. Several links into one side of a part spread along it.
- **What happens is a step of the drawing's own `then`:** `{"at": 4.9, "except": ["s3"], "opacity": 0.35}` dims everything but one part; `{"at": 4.9, "parts": ["s3"], "stroke": "accent", "scale": 1.06}` lifts it. A row's id names all its members.
- **What moves through is a dot sent `along` the links:** an ellipse with a step `{"at": 3, "along": ["in", "fan"], "over": 1.2}` travels each link in turn, straight across the part between them, easing in at the start and out at the end. A step per link instead makes it stop at each part.
- **A label goes `next_to` its part:** `{"text": "9 of 14 minutes", "next_to": "test"}` sits under that node wherever the row put it (`side`: `above`, `left` or `right`; `gap` from it, 16 when left out). No coordinates to work out.

Any part can have an `id` and sit in a row or at a link's end: a box, a line of text, a picture. The colour `muted` is ink taken back toward the backdrop, for everything of second rank.

## Keep the person in the picture

A full-frame drawing hides the person for its whole length: keep those short, a few seconds, for the one diagram the video turns on. For anything they talk through for longer, put the drawing beside them: `graphic ... --layout drawing --drawing <file> --blend beside`. It takes the side of a wide frame they aren't on (58% of it) and the top of a tall one (47%, the captions staying under it, off their eyes and mouth; start it on the first word of a caption, so no caption is caught mid-move); it slides in from that edge as the shot moves aside to keep them whole in the rest, and both go back together at the end. Give it a canvas the shape of that space, `"size": [1100, 640]`, with a `backdrop`: the same drawing then fits both formats. Look at both stills (`graphic-preview --item <id> --still`), each with the shot's move as `room`. A picture on a track above covering the main video makes it full frame again.

## What makes a drawing look designed

- **One idea, three to seven things.** A drawing answers one question the line raises. With more to show, make two drawings, or dim what isn't being talked about.
- **Three ranks and no more.** The answer (the accent, once), the things (ink on the surface), and everything else in `muted`: links, notes, the small heading, outlines. If two things shout, neither is the answer.
- **The accent is spent once:** on one node, or on one line and its label, under about a tenth of the drawing. The dot that travels may share it. Nothing else is coloured.
- **Shapes mean something.** The same kind of thing gets the same shape; a different shape says a different kind of thing. Never vary shapes to decorate.
- **Type is two sizes and a heading.** Labels 36 to 44; notes three quarters of that and never under 26 on a 1080-high canvas; a small heading in capitals at 28 in `muted`, flush left at 150; a display line of 64 to 72 only when the drawing leads with a number or a claim. One or two words a node, as the voice names it. No sentence goes in a box, and nothing repeats the sentence being said.
- **Lines have three weights:** outlines 3, links 4, hairlines 2. Nothing under 2. Keep the defaults unless the whole drawing changes together.
- **The ground comes from the look:** a `backdrop` is drawn with the look's ground (contour lines, paper, a gradient; the `looks` part). When its lines fight a dense diagram's links, give that drawing `"ground": "flat"`.
- **One kind of depth:** flat shapes with an outline (what a node is by default), or cards with one soft shadow. Never both on one card, and never a shadow on a link.
- **Space is even and generous.** Everything stays 5% inside the frame. A gap a link crosses is 110 or more; a stack's gap is 18 to 60. The drawing fills about two thirds of the frame: if it sits small in the middle, raise the nodes' `size` and the gaps, not the canvas.
- **Nothing crosses.** Links don't cross each other or run under a node, and no label sits on a line. Reorder the members until the links are clean.
- **It builds in the order it's said.** Things come in as they're named (`on`), 0.12 to 0.25 s apart inside a group and 0.5 to 1 s between groups. A link leads the thing it points at. The answer comes last, and as it lands the rest dims to 0.35 to 0.4.
- **Two ways in at most:** things rise, links draw. Keep `pop` for the answer.
- **It holds, and something small moves.** At least a second passes after the last change. While it holds, a dot travels the links, or the answer breathes (a step to `scale` 1.03 and back). The always-moving check fails a drawing that freezes.

## Placing things by hand

- **The canvas** is 1920 by 1080. Keep text inside 5% of each edge (96 from the sides, 54 from the top and bottom), and at least 26 tall.
- **Text** sits with its middle on `xy`. In the mono face a line is 1.3 × `size` tall, so line `i` (from 0) of a block of `n` lines has its middle at `y + (i - (n - 1) / 2) × 1.3 × size`. A bar behind a line is about 1.4 × `size` tall, centred there; move it to another line with a step whose `by` is a whole number of lines.
- **A point on a picture,** at fractions `fx, fy` of it (`0, 0` its top left), is at `x + fx × w, y + fy × h` when the picture fills the box `[x, y, w, h]`. Give the box the picture's shape; another shape crops it.
- **To zoom into a point `p`** of a picture, clip the picture to its box (`clip`) and give it a step with `scale: s` and `by: (1 - s) × (p - the box's centre)`. The point stays where it is and the picture keeps filling its box. What sits on the point after the zoom is `s` times its size, still centred on `p`.
- **Copies** of the same thing a fixed step apart are one part with `repeat: {"times": 3, "by": [0, 160]}`; in its text, `{#}` is the copy's number. A repeated part has no `id`: things a link joins are written one each.
- **Colours** are the look's roles, so the drawing matches the video's other graphics: `ink` text on `surface` boxes, `surface` text on the `accent` box. The accent goes on the answer only. A full-frame drawing takes `"backdrop": "surface"`.
- **Glow** goes on the one part that is the answer. A soft shadow under a card is a dark glow moved down: `"glow": {"color": "#000000/35", "blur": 60, "by": [0, 24]}`.
- **A bar that fills** is a thick line that draws on: `{"line": [[381, 860], [1422, 860]], "stroke": "accent", "width": 10}`.
- **Everything grows about 2%** while a drawing holds, so what you write at 150 lands a few pixels further out by the end. Leave that much room at the edges.

## A request through a system

**When:** the line follows something through the parts of a system and ends on one of them. **Picture:** `drawings/request-flow.png`.

```json
{
  "backdrop": "surface",
  "parts": [
    {"text": "WHERE A REQUEST GOES", "xy": [150, 190], "align": "start", "size": 28, "fill": "muted", "at": 0.1},
    {"id": "browser", "node": "Browser", "shape": "window", "icon": "globe"},
    {"id": "lb", "node": "Load balancer", "shape": "pill"},
    {"id": "s1", "node": "Server 1", "icon": "server"},
    {"id": "s2", "node": "Server 2", "icon": "server"},
    {"id": "s3", "node": "Server 3", "icon": "server"},
    {"id": "servers", "column": ["s1", "s2", "s3"], "gap": 36},
    {"id": "db", "node": "Database", "shape": "cylinder"},
    {"row": ["browser", "lb", "servers", "db"], "xy": [960, 590], "gap": 130, "at": 0.4, "every": 0.8},
    {"id": "in", "link": ["browser", "lb"], "arrow": true},
    {"link": ["lb", "s1"], "arrow": true},
    {"link": ["lb", "s2"], "arrow": true},
    {"id": "fan", "link": ["lb", "s3"], "arrow": true},
    {"link": ["s1", "db"], "arrow": true},
    {"link": ["s2", "db"], "arrow": true},
    {"id": "out", "link": ["s3", "db"], "arrow": true},
    {"id": "dot", "ellipse": [0, 0, 22, 22], "fill": "accent", "at": 3.6, "enter": "cut", "then": [{"at": 3.6, "along": "in", "over": 0.6}, {"at": 4.3, "along": "fan", "over": 0.6}, {"at": 5.4, "along": "out", "over": 0.6}, {"at": 6.0, "opacity": 0, "over": 0.2}]}
  ],
  "then": [
    {"at": 4.9, "except": ["s3", "dot"], "opacity": 0.35},
    {"at": 4.9, "parts": ["s3"], "stroke": "accent", "scale": 1.06}
  ]
}
```

The things are nodes in a row, the servers a column inside it; only the row has a place. Each link draws on ahead of the part it points at. The dot travels the links the request takes (`along`, one link's id a step), and as it reaches the answer the drawing's own steps dim the rest and turn that node's outline to the accent. Give the dot and anything else that must stay bright an `id` and name it in `except`.

## A pipeline and its slow step

**When:** the line says where the time goes in a run of steps. **Picture:** `drawings/pipeline.png`.

```json
{
  "backdrop": "surface",
  "parts": [
    {"id": "kicker", "text": "FROM COMMIT TO LIVE", "xy": [150, 250], "align": "start", "size": 28, "fill": "muted", "at": 0.1},
    {"id": "total", "text": "14 minutes", "xy": [150, 330], "align": "start", "size": 72, "font": "display", "count": 0, "at": 0.2},
    {"id": "build", "node": "Build", "icon": "package", "note": "2 min"},
    {"id": "test", "node": "Test", "icon": "checklist", "note": "9 min"},
    {"id": "review", "node": "Review", "icon": "eye", "note": "2 min"},
    {"id": "deploy", "node": "Deploy", "icon": "rocket", "note": "1 min"},
    {"row": ["build", "test", "review", "deploy"], "xy": [960, 640], "gap": 110, "at": 0.8, "every": 0.5},
    {"link": ["build", "test"], "arrow": true},
    {"link": ["test", "review"], "arrow": true},
    {"link": ["review", "deploy"], "arrow": true},
    {"line": [[150, 860], [1770, 860]], "stroke": "ink/10", "width": 10, "at": 2.8, "enter": "fade"},
    {"id": "share", "line": [[381, 860], [1422, 860]], "stroke": "accent", "width": 10, "at": 3.4}
  ],
  "then": [
    {"at": 3.4, "except": ["test", "share", "kicker", "total"], "opacity": 0.4},
    {"at": 3.4, "parts": ["test"], "stroke": "accent", "scale": 1.06}
  ]
}
```

The total leads as a display line that counts up; each step's note is its own share. The bar under them is two thick lines: the whole in `ink/10`, the slow step's share drawn on in the accent, its ends at that share of the whole (here 2 of 14 minutes in, 11 of 14 out). Without real times, leave the notes, the total and the bar out.

## One thing serving many

**When:** the line is about what sits in the middle. **Picture:** `drawings/hub.png`.

```json
{
  "backdrop": "surface",
  "parts": [
    {"id": "kicker", "text": "ONE API, EVERY CLIENT", "xy": [150, 150], "align": "start", "size": 28, "fill": "muted", "at": 0.1},
    {"id": "web", "node": "Web", "icon": "browser", "shape": "none"},
    {"id": "phone", "node": "Phone", "icon": "phone", "shape": "none"},
    {"id": "cli", "node": "Terminal", "icon": "terminal", "shape": "none"},
    {"id": "clients", "column": ["web", "phone", "cli"], "gap": 70},
    {"id": "api", "node": "API", "shape": "circle", "icon": "api", "fill": "accent", "size": 44},
    {"id": "db", "node": "Database", "shape": "cylinder"},
    {"id": "files", "node": "Files", "icon": "folder"},
    {"id": "back", "column": ["db", "files"], "gap": 60},
    {"row": ["clients", "api", "back"], "xy": [960, 590], "gap": 240, "at": 0.4, "every": 1.0},
    {"id": "w", "link": ["web", "api"], "arrow": true},
    {"link": ["phone", "api"], "arrow": true},
    {"link": ["cli", "api"], "arrow": true},
    {"id": "d", "link": ["api", "db"], "arrow": true},
    {"link": ["api", "files"], "arrow": true},
    {"ellipse": [0, 0, 22, 22], "fill": "accent", "at": 3.6, "enter": "cut", "then": [{"at": 3.6, "along": ["w", "d"], "over": 1.4}, {"at": 5.1, "opacity": 0, "over": 0.2}]}
  ]
}
```

The hub is the one filled shape, a circle in the accent, with its label in the surface colour (a node's words switch to it on a fill they wouldn't read on). Around it, devices are icons with no box (`shape: "none"`) and stores are a cylinder and a box. Links arriving on one side of the hub spread along it.

## Layers, and the one that matters

**When:** the line names one layer of a stack. **Picture:** `drawings/layers.png`.

```json
{
  "backdrop": "surface",
  "parts": [
    {"id": "kicker", "text": "WHAT RUNS YOUR CODE", "xy": [330, 170], "align": "start", "size": 28, "fill": "muted", "at": 0.1},
    {"id": "app", "node": "Your code", "rect": [0, 0, 760, 120]},
    {"id": "framework", "node": "Framework", "rect": [0, 0, 760, 120]},
    {"id": "runtime", "node": "Runtime", "rect": [0, 0, 760, 120]},
    {"id": "os", "node": "Operating system", "rect": [0, 0, 760, 120]},
    {"column": ["app", "framework", "runtime", "os"], "xy": [710, 590], "gap": 18, "at": 0.4, "every": 0.25},
    {"id": "why", "node": "Most of the wait is here", "shape": "pill", "fill": "accent", "xy": [1470, 660], "size": 32, "at": 2.6, "enter": "pop"},
    {"link": ["why", "runtime"], "arrow": true, "stroke": "accent", "at": 2.9}
  ],
  "then": [
    {"at": 2.4, "parts": ["app", "framework", "os"], "opacity": 0.4},
    {"at": 2.4, "parts": ["runtime"], "stroke": "accent"},
    {"at": 3.6, "parts": ["runtime"], "scale": 1.03, "over": 0.8},
    {"at": 4.6, "parts": ["runtime"], "scale": 1.0, "over": 0.8}
  ]
}
```

Each layer is a node with a `rect` that fixes its size (its place comes from the column). The note beside the stack is a pill in the accent with a link to the layer it's about. The named layer breathes while it holds.

## Two sides talking

**When:** the line walks through messages between two things, in order. **Picture:** `drawings/sequence.png`.

```json
{
  "backdrop": "surface",
  "parts": [
    {"id": "client", "node": "Browser", "icon": "browser", "xy": [520, 230], "at": 0.2},
    {"id": "server", "node": "Server", "icon": "server", "xy": [1400, 230], "at": 0.4},
    {"line": [[520, 340], [520, 960]], "stroke": "muted/50", "width": 3, "at": 0.6},
    {"line": [[1400, 340], [1400, 960]], "stroke": "muted/50", "width": 3, "at": 0.7},
    {"text": "POST /login", "font": "mono", "xy": [960, 420], "size": 32, "at": 1.2},
    {"line": [[540, 460], [1380, 460]], "stroke": "muted", "arrow": true, "at": 1.3},
    {"text": "200, a session cookie", "font": "mono", "xy": [960, 560], "size": 32, "at": 2.2},
    {"line": [[1380, 600], [540, 600]], "stroke": "muted", "arrow": true, "at": 2.3},
    {"text": "GET /account", "font": "mono", "xy": [960, 700], "size": 32, "at": 3.2},
    {"line": [[540, 740], [1380, 740]], "stroke": "muted", "arrow": true, "at": 3.3},
    {"text": "401: the cookie was never sent", "font": "mono", "xy": [960, 840], "size": 32, "fill": "accent", "at": 4.2},
    {"line": [[1380, 880], [540, 880]], "stroke": "accent", "arrow": true, "at": 4.3, "then": [{"at": 5.2, "opacity": 0.45, "over": 0.5}, {"at": 5.8, "opacity": 1, "over": 0.5}]}
  ]
}
```

The two sides are nodes; their lifelines and the messages are lines placed by hand, each message's words in the mono face above its arrow, 140 apart. The message the line is about is the only one in the accent, and it comes last.

## A loop

**When:** the line describes steps that repeat. **Picture:** `drawings/loop.png`.

```json
{
  "backdrop": "surface",
  "parts": [
    {"id": "kicker", "text": "EVERY CHANGE GOES ROUND", "xy": [150, 150], "align": "start", "size": 28, "fill": "muted", "at": 0.1},
    {"id": "write", "node": "Write", "icon": "pencil", "size": 44},
    {"id": "test", "node": "Test", "icon": "checklist", "size": 44},
    {"id": "learn", "node": "Learn", "icon": "idea", "size": 44},
    {"id": "ship", "node": "Ship", "icon": "rocket", "size": 44},
    {"grid": ["write", "test", "learn", "ship"], "columns": 2, "xy": [960, 610], "gap": 260, "at": 0.4, "every": 0.6},
    {"id": "a", "link": ["write", "test"], "arrow": true, "at": 0.8},
    {"id": "b", "link": ["test", "ship"], "arrow": true, "at": 2.0},
    {"id": "c", "link": ["ship", "learn"], "arrow": true, "at": 2.4},
    {"id": "d", "link": ["learn", "write"], "arrow": true, "at": 2.8},
    {"ellipse": [0, 0, 22, 22], "fill": "accent", "at": 3.4, "enter": "cut", "then": [{"at": 3.4, "along": ["a", "b", "c", "d"], "over": 2.0}, {"at": 5.4, "along": "a", "over": 0.5}, {"at": 5.9, "opacity": 0, "over": 0.2}]}
  ]
}
```

A grid two across holds the four steps, written in reading order; the links name them in the order the loop runs, so they close the square. The dot goes round once and starts again, which says it repeats without a word.

## A timeline

**When:** the line gives dates or stages in order. **Picture:** `drawings/timeline.png`.

```json
{
  "backdrop": "surface",
  "parts": [
    {"text": "HOW WE GOT HERE", "xy": [150, 250], "align": "start", "size": 28, "fill": "muted", "at": 0.1},
    {"line": [[150, 540], [1770, 540]], "stroke": "muted/50", "width": 3, "at": 0.3},
    {"ellipse": [318, 528, 24, 24], "fill": "ink", "at": 0.7, "enter": "pop", "repeat": {"times": 3, "by": [420, 0], "every": 0.7}},
    {"text": "March", "xy": [330, 470], "size": 30, "fill": "muted", "at": 0.7},
    {"text": "First users", "xy": [330, 620], "size": 40, "at": 0.8},
    {"text": "June", "xy": [750, 470], "size": 30, "fill": "muted", "at": 1.4},
    {"text": "Open source", "xy": [750, 620], "size": 40, "at": 1.5},
    {"text": "September", "xy": [1170, 470], "size": 30, "fill": "muted", "at": 2.1},
    {"text": "Teams", "xy": [1170, 620], "size": 40, "at": 2.2},
    {"ellipse": [1572, 522, 36, 36], "fill": "accent", "glow": {"color": "accent/60", "blur": 30}, "at": 2.9, "enter": "pop", "then": [{"at": 3.8, "scale": 1.25, "over": 0.6}, {"at": 4.4, "scale": 1, "over": 0.6}]},
    {"text": "Today", "xy": [1590, 470], "size": 30, "fill": "accent", "at": 2.9},
    {"text": "10,000 installs", "xy": [1590, 620], "size": 40, "count": 0, "at": 3.0}
  ]
}
```

Placed by hand: one line, a dot every 420, the date above in `muted` and the name under it. The last point is the accent's, larger, with a glow, and breathes. A number in a label counts up (`count`).

## Where a file lives

**When:** the line points into a folder of the person's project. **Picture:** `drawings/file-tree.png`.

```json
{
  "backdrop": "surface",
  "parts": [
    {"rect": [300, 180, 760, 720], "radius": 28, "fill": "surface", "stroke": "muted/40", "width": 2, "glow": {"color": "#000000/30", "blur": 60, "by": [0, 24]}, "enter": "fade"},
    {"text": "my-app", "xy": [360, 245], "align": "start", "font": "mono", "size": 28, "fill": "muted", "at": 0.2},
    {"line": [[302, 300], [1058, 300]], "stroke": "muted/30", "width": 2, "at": 0.2, "enter": "fade"},
    {"id": "bar", "rect": [330, 617, 700, 50], "radius": 10, "fill": "accent/16", "at": 2.0, "enter": "fade"},
    {"text": "src/\n  routes/\n    login.ts\n    account.ts\n  lib/\n    session.ts\n    cookies.ts\ntests/\npackage.json", "font": "mono", "xy": [360, 598], "align": "start", "size": 34, "at": 0.4},
    {"id": "why", "node": "Sets the cookie", "note": "but never for /account", "shape": "pill", "xy": [1420, 642], "size": 34, "at": 2.6, "enter": "pop"},
    {"link": ["why", "bar"], "arrow": true, "stroke": "accent", "at": 2.9, "then": [{"at": 4.0, "opacity": 0.4, "over": 0.5}, {"at": 4.6, "opacity": 1, "over": 0.5}]}
  ]
}
```

The tree is one block of mono text, two spaces a level, on a card with a soft shadow. The bar sits on the line being talked about (Placing things by hand gives a line's middle). The pill that explains it has a link to the bar: any part with an `id` can be a link's end.

## Devices and what moves between them

**When:** the line is about something going from one place to another. **Picture:** `drawings/devices.png`.

```json
{
  "backdrop": "surface",
  "parts": [
    {"id": "kicker", "text": "EDIT HERE, REVIEW ANYWHERE", "xy": [150, 190], "align": "start", "size": 28, "fill": "muted", "at": 0.1},
    {"id": "laptop", "node": "Your laptop", "note": "the edit", "icon": "laptop", "shape": "none", "size": 44},
    {"id": "cloud", "node": "Cloud", "note": "a small copy", "icon": "cloud", "shape": "none", "size": 44},
    {"id": "phone", "node": "Their phone", "note": "the review", "icon": "phone", "shape": "none", "size": 44},
    {"row": ["laptop", "cloud", "phone"], "xy": [960, 590], "gap": 260, "at": 0.4, "every": 0.9},
    {"id": "up", "link": ["laptop", "cloud"], "arrow": true, "gap": 30},
    {"id": "down", "link": ["cloud", "phone"], "arrow": true, "gap": 30},
    {"ellipse": [0, 0, 24, 24], "fill": "accent", "at": 3.0, "enter": "cut", "then": [{"at": 3.0, "along": ["up", "down"], "over": 1.4}, {"at": 4.5, "opacity": 0, "over": 0.2}]},
    {"ellipse": [0, 0, 24, 24], "fill": "accent", "at": 4.9, "enter": "cut", "then": [{"at": 4.9, "along": ["up", "down"], "over": 1.4}, {"at": 6.4, "opacity": 0, "over": 0.2}]}
  ]
}
```

Three objects drawn large with no boxes, each with a label and a quieter note. The links keep a wider `gap` from them, and a dot crosses twice while the drawing holds, each time down both links in one step.

## Beside the person

**When:** the person explains a short process for longer than a full-frame drawing should hide them; placed with `--blend beside`. **Picture:** `drawings/beside.png`.

```json
{
  "size": [1100, 640],
  "backdrop": "surface",
  "parts": [
    {"text": "EVERY CHANGE", "xy": [80, 110], "align": "start", "size": 48, "fill": "muted", "at": 0.5},
    {"id": "build", "node": "Build", "icon": "package", "size": 52},
    {"id": "test", "node": "Test", "icon": "checklist", "size": 52},
    {"id": "ship", "node": "Ship", "icon": "rocket", "size": 52},
    {"row": ["build", "test", "ship"], "xy": [550, 370], "gap": 110, "at": 0.8, "every": 0.6},
    {"id": "a", "link": ["build", "test"], "arrow": true},
    {"id": "b", "link": ["test", "ship"], "arrow": true},
    {"id": "why", "text": "9 of 14 minutes", "size": 40, "fill": "accent", "next_to": "test", "gap": 28, "at": 4.4, "enter": "fade"},
    {"id": "dot", "ellipse": [0, 0, 24, 24], "fill": "accent", "at": 2.8, "enter": "cut", "then": [{"at": 2.8, "along": ["a", "b"], "over": 1.2}, {"at": 4.1, "opacity": 0, "over": 0.2}]}
  ],
  "then": [
    {"at": 4.4, "except": ["test", "why"], "opacity": 0.4},
    {"at": 4.4, "parts": ["test"], "stroke": "accent", "scale": 1.06}
  ]
}
```

The canvas is the shape of the space beside them, and everything is a size larger, since the drawing is drawn smaller there. The answer's number sits `next_to` its node and comes in with the highlight.

## Code walkthrough

**When:** the person talks through their own code. **Picture:** `drawings/code-walkthrough.png`.

```json
{
  "backdrop": "surface",
  "parts": [
    {"rect": [260, 220, 1400, 640], "radius": 28, "fill": "surface", "stroke": "ink/12", "width": 2, "glow": {"color": "#000000/35", "blur": 60, "by": [0, 24]}, "enter": "fade"},
    {"text": "src/render.ts", "xy": [330, 285], "align": "start", "font": "mono", "size": 26, "fill": "ink/55", "at": 0.2},
    {"line": [[262, 340], [1658, 340]], "stroke": "ink/10", "width": 2, "at": 0.2, "enter": "fade"},
    {"rect": [290, 516, 1340, 44], "radius": 10, "fill": "accent/14", "at": 1.8, "enter": "fade", "then": [{"at": 3.6, "by": [0, 124.8], "over": 0.5}]},
    {"text": "export async function render(project: Project) {\n  const plan = await planRender(project);\n  for (const piece of plan.pieces) {\n    await encode(piece, { fps: plan.fps });\n  }\n  // Checks run before the file is handed over.\n  return check(plan.output);\n}", "lang": "ts", "xy": [330, 600], "align": "start", "size": 32, "at": 0.4}
  ]
}
```

At most about 12 lines of up to 60 characters at size 32; cut the lines the voice doesn't reach, and resize the card to fit (its top bar holds the file's name). `lang` colours the code from the look (keywords in the accent, comments faded). The bar starts on the line the voice is on (`on` that line's word) and moves a whole number of lines at a time (here 3 × 1.3 × 32 = 124.8).

## Terminal

**When:** the person ran a command and what it printed matters. **Picture:** `drawings/terminal.png`.

```json
{
  "backdrop": "surface",
  "parts": [
    {"rect": [360, 300, 1200, 480], "radius": 22, "fill": "#0D1117", "glow": {"color": "#000000/40", "blur": 60, "by": [0, 24]}, "enter": "fade"},
    {"ellipse": [398, 326, 18, 18], "fill": "#FFFFFF/22", "at": 0.1, "enter": "fade", "repeat": {"times": 3, "by": [30, 0], "every": 0.05}},
    {"text": "$ denkocut export . --target 9x16", "lang": "sh", "xy": [410, 420], "align": "start", "size": 34, "fill": "#E6EDF3", "at": 0.5, "enter": "type"},
    {"text": "Rendering 42 pieces\nChecks: 9 passed, 0 failed", "font": "mono", "xy": [410, 525], "align": "start", "size": 30, "fill": "#E6EDF3/60", "at": 2.0, "enter": "fade"},
    {"text": "Done in 38 s", "font": "mono", "xy": [410, 625], "align": "start", "size": 30, "fill": "#E6EDF3", "count": 0, "at": 2.6, "enter": "fade"}
  ]
}
```

The command types itself (`enter: "type"`, about 30 letters a second, so a 30-letter command takes a second), and its output fades in after it. A number in the output counts up to its value (`count`, from 0 here). The window keeps its own dark colours in every look; use the accent in it only where the contrast check passes.

## A callout on the person's screenshot

**When:** the line names a part of the person's screen. **Picture:** `drawings/screenshot-callout.png` (its screenshot is a stand-in drawn for the example: use the person's own).

```json
{
  "backdrop": "surface",
  "parts": [
    {"image": "m3", "rect": [160, 90, 1600, 900], "radius": 24, "enter": "fade", "clip": {"rect": [160, 90, 1600, 900], "radius": 24}, "then": [{"at": 1.0, "scale": 1.5, "by": [-318, 182], "over": 0.9}]},
    {"rect": [1437, 113, 320, 124], "radius": 20, "stroke": "accent", "width": 6, "glow": {"color": "accent/60", "blur": 30}, "at": 2.1},
    {"path": "M 1250 430 C 1300 360 1380 300 1452 254", "stroke": "accent", "width": 5, "arrow": true, "at": 2.6},
    {"rect": [890, 420, 400, 80], "radius": 40, "fill": "accent", "at": 2.9, "enter": "pop"},
    {"text": "Export from here", "xy": [1090, 460], "size": 34, "fill": "surface", "at": 3.0}
  ]
}
```

`image` is the screenshot's media id, in a box of its shape. Find the part as fractions of the screenshot and turn it into a point (Landing things where you mean). Zoom into it, then draw a ring around it at its zoomed size, an arrow to it and a short label in the accent. Keep the label's words to what the voice leaves out: what the part does, not its name read aloud.

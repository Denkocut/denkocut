---
name: broll-taste
description: B-roll and graphics taste for videos led by a person talking, edited with denkocut: which lines get a picture, what each picture shows (the person's own material first, then graphics built from their real numbers, names and words), the words on screen, the look, timing on the word, and a check against templated, generic graphics. Use before placing any picture or graphic, choosing a graphics style, or reviewing a cut's B-roll.
license: Apache-2.0
---

# B-roll taste

How to decide what the viewer sees while the person talks, and how to make each picture look designed for this video rather than taken from a template. `editing-taste` says when pictures arrive and how often (its B-roll and graphics section); this skill says what they show and how they look, and both apply. Every command is a `denkocut` command; the examples leave out the project folder and `--json`.

This skill has more parts, each read with `skill --action show --name broll-taste --part <part>`:
- `text`: words on pictures (how many, which, size, contrast, safe areas). Read it before writing the first graphic's words.
- `looks`: choosing and tuning the graphics style. Read it at step 3.
- `kinds`: what B-roll does in each kind of video (explainer, launch, docs walkthrough, customer story, talk clip, podcast clip, short, course). Read the row for this video at step 1.
- `drawings`: drawing a graphic part by part when no layout shows the line: how to name the parts so they place themselves, what makes a drawing look designed, and thirteen recipes (a request through a system, a pipeline, a hub, layers, two sides talking, a loop, a timeline, a file tree, devices, a drawing beside the person, a code walkthrough, a terminal and a callout on the person's screenshot). Read it before the first drawing.
- `cards`: full-frame drawings that carry a moment: the ground behind them, type in several faces, screenshots turned in depth, logos that draw on, and ten recipes (a chapter, a line set as type, a logo reveal, an end card, a wall of customers' logos, a customer's words, a message thread, a product shot, a wall of screens and this against that). Read it after `drawings`, before the first card.
- `review`: the check before showing the cut. Read it at step 7.

## Who decides

1. What the person asks for on this video.
2. Their brand kit (`brand-kit`), editing preferences (`editing-preferences`) and their own skills.
3. `editing-taste`, for timing, density and the face lines.
4. This skill.

## Words used here

- **Treatment:** what the picture does on one line: **face** (the speaker alone), **beside** (a small graphic next to the speaker: a stat or a lower third), **behind** (a phrase or title standing in the room behind the speaker, who stays in front of it; a key phrase is set large across the dimmed room, so keep it for the line the video turns on) or **full** (a picture or graphic fills the frame while the voice carries on).
- **The answer:** the one fact a line exists to deliver (the number, the name, the result). The look's accent colour goes on the answer and nowhere else.
- **Real material:** what only this video has: the person's own clips, screen recordings, screenshots, code, product, logo, numbers and words.
- **The paste test:** would this graphic fit any other video with its words swapped? Then it's decoration. A graphic passes when it carries real material.
- **Templated:** the same component and layout repeated for points that aren't the same kind of thing; every graphic entering, sitting and leaving alike.
- **Big moment:** the one picture the video builds to, on its key claim. A video has one.

## How to work

1. **Read.** The brief, the whole `transcript`, `brand-kit`, `editing-preferences`, and this video's row in the `kinds` part. List the person's material: `status` (their clips and stills), and `find --text "<thing>"` for what the words name. Done when you can name the video's key claim (its big moment) and every piece of real material you could show.
2. **Plan the treatments.** Go line by line and give each a treatment with a one-sentence reason (Plan below). Record each picture line as a moment: `moments --action add --words <ids> --kind clip|graphic --brief "<treatment>: <what it shows>. <why>"`; face lines get none. Done when every line has a treatment, every moment says what real material it shows, the plan meets the rhythm rules, and the shots the person's files lack are asked for (Asking for shots).
3. **Settle the look,** once, before the first graphic, as the `looks` part says: `graphics-style` with `--style brand`, or a look made for this video (`--style video --type <type> --motion <motion>`). `graphic` proposes a look by itself when none was chosen, so choose first. Say the look in one line in your first message, with its visible reason ("a crisp sans, smooth, the video's own accent: a docs walkthrough").
4. **Write the words** for each graphic, by the `text` part. Done when every graphic's words pass the paste test and none repeats the sentence being said.
5. **Place** each moment by the Showing and Timing rules: the person's material with `place --media <m> --track v2 --word <id> --from <s> --length <s>`, graphics with `graphic --moment <id> --layout <layout> --main "<words>" --small "<words>" --seconds <s>`.
6. **Look at every graphic** over its real frame before going on: `graphic-preview --item <id> --still` and open each of its `stills` (one per format, drawn over the main video's frame where the graphic lands; a still with `room` shows the shot moved to make room for it, as export does). Fix what reads badly by changing the words, the layout or the moment, never by adding an effect.
7. **Review the set** with the `review` part, then hand over as it says. Done when every item in it is checked or marked as not applying.

## Plan

1. **Face** for the opening line, opinions, stories, feelings, jokes, the turn, the ask and the closing line: the viewer meets the person first and leaves with them. The `editing-taste` face lines are these.
2. **Beside** when a line has one concrete fact worth seeing while the speaker is still worth watching: a number, a name, a term. One idea on screen at a time.
3. **Behind** when the line is the speaker's own claim, said to camera, and the shot has room around them (they're small in the frame or to one side): a short phrase or title with `--blend behind`, so the words share the room with the person instead of covering them. The engine draws it in front of them in a format with no room; read each still's `behind`.
4. **Full** when the line is better shown than said: a product or an interface working, a comparison, a process or steps, how something works, anything with three or more parts. The picture explains the line; it never just decorates it. With none of the person's footage for it, draw it: a flow, a before and after or a chart (Showing 2) explains more than words on a card.
5. **Vary it by the line.** Give each line the treatment its content asks for, not the one used last: a number beside, a claim behind, a process full, a story on the face. No treatment runs through the whole video, and none is used for its own sake. The look stays one for the video (`looks`).
6. **Rhythm:**
   - open and close on the face;
   - a full picture runs about 3 to 8 s; return to the face between two full pictures, so it never becomes a slideshow with a voice over it;
   - two pictures either meet (the second starts where the first ends) or leave at least 1 s of face between them, because less reads as a flicker;
   - fewer pictures that each build beat a new picture every sentence: hold one picture for one explanation (`editing-taste` B-roll and graphics 12);
   - one big moment, on the key claim or the payoff, after a quieter start; every other graphic stays small.
7. **A warning can stand** with a reason: a 10 s picture that carries one chart through three figures is right. Name it in the hand-over.

## Showing

For each picture line, take the first that fits:

1. **The person's own material that shows the thing:** their screen recording of the feature, their product, their code on screen, their other camera, their photo of the place. `find --moment <id>`, look at the `still`, then `place`. A screen recording is a full picture: put it full frame, or `layout --kind pip` to keep the speaker in a corner when the speaker's reaction matters. When a full line (Plan 3) would show something the person's files don't have, ask for it before choosing a graphic (Asking for shots).
2. **A graphic built from their real material,** by what the line holds:

   | The line holds | Graphic |
   |---|---|
   | A number that carries the argument (a share, a price, a time saved, a count) | `--layout stat --main "<the figure>" --small "<what it measures>"`. The bar fills to a percentage, and all the way for any other number: for a count that isn't a share, `title` with the figure as `--main` reads truer |
   | A person's name, the first time they speak | `--layout lower --main "<name>" --small "<role>"` |
   | A term the viewer may not know | `--layout title --small "<TERM>" --main "<a plain one-line definition>"` |
   | A sentence that must be read: a review, a customer's words, a passage read aloud | `--layout quote --main "<their exact words>" --small "<who>"` |
   | A list | `--layout list --main "<point>; <point>; <point>" --small "<what they are>"`: 2 to 6 points of 1 to 4 words, each coming up as it's said. Start it on the first point. Points said more than about 15 s apart get one graphic each instead, the same layout every time with its count (`--small "2 of 4"`): repeated content gets the repeated card. When each point is a thing an icon names, `--icon "<one>; <one>; <one>"` draws them in place of the numbers |
| How something works: one thing leading to the next, in 2 to 4 steps (clips, then a transcript, then a video; a request, the server, the database) | `--layout flow --main "<step>; <step>; <step>" --icon "<icon>; <icon>; <icon>"`: the steps joined by arrows, each coming up as it's said, the last in the accent. Steps of 1 to 3 words, named as the voice names them; leave out `--icon` when no icon names a step (they're numbered) |
| A change: how it was and how it is (a time, a cost, a way of working) | `--layout compare --main "<before>; <after>" --icon "<icon>; <icon>"`: the after lands on its word, in the accent, and the before steps back. The two sides are the same kind of thing ("3 days in the editor; 10 minutes"); `--small "Then; Now"` when Before and After don't fit |
| Numbers on one scale: growth over time, this against the usual way | `--layout chart --main "<label>: <value>; <label>: <value>" --small "<what's measured>"`: 2 to 6 bars from zero, each growing as it's said. Only values in one unit that the voice gives or the person's material holds; the last bar is the answer, so put the one the line is about last. One number alone is a `stat` |
| A thing the line names that a picture says faster than its name (the laptop the footage stays on, the database, the invoice) | `--icon <icon>` on its `title`, with the title saying what's true of it ("Your footage stays on your laptop"). The icon shows the object, never a mood |
   | The line to remember (the claim, the promise, the result), in 1 to 4 of its own words | `--layout phrase --main "<its words>" --small "<the word to mark>"`: the words come up on the picture as they're said, and the highlighter sweeps over the marked ones. It's the one graphic that shows the voice's own words, so a few a video at most, on the big moment, the payoff and the ask |
   | A part of the person's screenshot, chart or page that the line names | Place the picture, then `--layout mark --on <its id> --box x,y,w,h` (the part, as fractions of the picture: `0,0` is its top left): a see-through bar of the accent sweeps over it. It starts and ends with its picture; to mark parts one after another, give each its word (`--at` or `--moment`), and each ends where the next starts. Check the box on its still (`graphic-preview --item <the mark> --still`) |
   | How parts connect past a flow's 2 to 4 steps (branches, a hub, layers, a loop, two sides talking), where the time or the fault is, dates in order, the person's code they talk through, a command they ran, a part of their screenshot to zoom into and name | `--layout drawing --drawing <file>`, from the nearest recipe in the `drawings` part |
   | The person's logo at the open or close, where to go next, customers' logos the person gives, a customer's words or message as proof, their product's screens shown large, the line the video turns on set as type | `--layout drawing --drawing <file>`, from the nearest recipe in the `cards` part. A chapter, a quote or a before and after takes its layout above; a card is for the one that opens a part of the video or is its big moment |
   | A new chapter, at a turn | `--layout title --main "<the chapter in 1 to 4 words>"`, full frame, over a line that doesn't need the face |
   | Two options compared | the person's two pictures with `layout --kind split`, one after the other with the same question; a `compare` when one replaces the other; a `chart` when they're two numbers on one scale |

3. **The face,** when neither fits. A line with nothing real to show stays on the person; when a shot would help it, that shot goes on the list you ask for.

**Rules for every picture:**
- **Real or nothing.** Every number, name, logo, screen and quote is the person's own, from the transcript, the brief or their files. A figure that doesn't add up with what's said around it (a likely mishearing) stays off screen; say so in the hand-over. Code and commands are the person's own: their screen recording first, else a drawing of their real code or command (`drawings` part); never code made up, or typed into a title in a monospace to look technical.
- **Pick the device from this idea.** Ask what the line is about (a size, a change, an order, a choice, a person) and choose the graphic that shows that, not the one used last.
- **Show the same picture again** when the argument returns to it: the same clip from the same point, or the same graphic.
- **No people drawn.** The person on camera is the human; drawn pictures are numbers, words, objects and diagrams. The icons hold no people for this reason.
- **An icon names a thing.** Pick the object the words name (`database` for "your database", `mail` for "the email"), and the same icon for the same thing all video. A metaphor (a rocket for "launch", a light bulb for "idea") is the template showing: leave the icon out.
- **Under text, choose a calm shot:** one focal point, slow movement, a quiet area where the words sit, no text of its own in that area.

**Asking for shots.** Once the plan is done, list every line that a shot the person could film or record would show better than a graphic: the time, the words, what to film or record, and about how long ("1:12, 'export it vertical': a screen recording of choosing 9:16 in the Export dialog, about 5 s"). Ask for the whole list in one message, then go on with the rest of the edit. Those lines stay on the face until their shot arrives (`add` it, then `place` it); a graphic takes one of them only when the person says to go without.

## Timing

1. **Each part lands on its own word.** What the eye can prepare for (a card, a frame) may lead its word by about 0.2 s; the fact itself is readable on its word; an answer the line holds back waits for the word that gives it. `graphic --moment` starts on the moment's first kept word: start the moment on the word that names the thing, or on the word just before the reveal for a held-back answer. A list's points and a key phrase's words time themselves: each comes up as the voice says it, after later cuts too.
2. **Edges sit in the gaps between words,** never inside a word. Moments are word ranges, so start and end them on whole words.
3. **Long enough to read, short enough to stay true.** At least 1 s plus 0.4 s a word (`editing-taste` B-roll and graphics 6); a stat at least 3 s, so its count settles and holds; a lower third 4 to 8 s; a full picture 3 to 8 s. A graphic under 2 s is still animating when it leaves: lengthen it or drop it.
4. **One focus at a time.** One graphic on screen at once; no punch-in (`zoom`) and no moving picture under a graphic; no `transition` into or out of a graphic (its own entrance and exit are its transition).
5. **Moves on the person's stills** (`transform --key`) follow `editing-taste` Pace 6 (a slow 100 to 106%): one move a beat, never a push, a pan and a turn together, and a pan under a third of the frame unless it also scales.

## What makes graphics look generic

Each of these is the template showing. When one appears, take something away or change the choice; never add an effect to cover it.

| You see | Do instead |
|---|---|
| The same layout three or more times in a row for different kinds of point | Choose by what each line holds (Showing 2); move some to the person's own pictures; cut the weakest |
| A graphic that passes as any other video's | Put the real figure, name, term or screen in it, or keep the face |
| Words that repeat the sentence being said | The few words the voice leaves out: the exact figure, the name, the definition |
| A kicker over every title | A `--small` only when it carries information: the count, the term, the source |
| Every graphic a big moment | One big moment; the rest beside the speaker or the person's own pictures |
| A picture on a line that needed the face | The face, and the picture on the next how-it-works line |
| Two graphics, or a graphic and a punch-in, at once | One focus at a time |
| A key phrase on line after line | A few in a video, on the lines to remember; the voice carries the rest |
| An invented number, a pretend dashboard or code window, a logo the person didn't confirm | Only their real material |
| An icon on every graphic, or one that would fit any line | Icons only where they name the object the line is about; a list, flow or title without one is fine |
| A chart of numbers the voice doesn't give, or in different units | Only the person's figures on one scale; else a `stat` for the one that matters |
| A look nobody chose (the default, or a different look per graphic) | One look, chosen at step 3, for every graphic |

## Choices

The person's preferences settle these. When they don't, use the default and name it in the change's `--reason`.

| Choice | Default |
|---|---|
| How much of the video shows the person (Ask when the brief doesn't say) | The `kinds` row for this video |
| Light or dark ground for graphics | The brand's; else the look made for the video (from its own colours) |
| Graphics beside the speaker, behind them, or full frame | Beside for one fact; behind for their claim on a shot with room; full for a working product, a comparison or steps |
| Where the big moment goes | The key claim or the payoff |
| A list as one graphic per item, or the person's pictures | Their pictures when each item has one; else one graphic per item |
| Shots to ask the person for | Asked for in one message once the plan is done (Asking for shots); any still missing named in the hand-over, never filled with a graphic unless the person says |

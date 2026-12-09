# DenkoCut glossary

The words DenkoCut uses for a video edit, in the app, the command-line tool, the agent guide and the project format. Use them the same way everywhere. JSON field names stay as the format defines them (`spec/README.md`).

## Footage

**Project**:
A folder of footage plus the `.denkocut` folder that holds its edit, history and analysis.
_Avoid_: workspace, session

**Media**:
A video, sound or still file a **project** refers to where it is, never copied. Each has a media id such as `m1`.
_Avoid_: asset, file (when the project's entry is meant)

**Take**:
One recording of the same thing: a run at a line by the speaker.
_Avoid_: version (a version is of the edit), variant

**Source time**:
Seconds into a **media** file. The format stores every position in source time.
_Avoid_: file time, timecode

**Output time**:
Seconds into the finished video. Commands take `--at` in output time.
_Avoid_: timeline time, playhead time (in docs)

**Moment**:
A point in a **media** file (its media id and a **source time**) that something is stored against, so it moves with its words when the edit around it changes. Stored as `at`.
_Avoid_: anchor point, timestamp

## B-roll

**B-roll moment**:
A stretch of the transcript's words marked as a place for B-roll (a **graphic** or one of your clips), with a brief of what to show. It's a suggestion, not a **proposal**; placing something for it is the change. Commands and JSON call it a moment (`moments`, `mo3`); in prose say B-roll moment where it could be mistaken for a **moment** of footage.
_Avoid_: cue, beat, slot

**Graphic**:
A **placed item** drawn rather than filmed: a stat, a title, a lower third, a quote, a **key phrase**, a **list** or a **mark**. It takes its look from the **graphics style** and is drawn by the engine, frame by frame: at full size when a video is exported, smaller for the preview. (Projects from older versions may hold custom HTML graphics, which aren't drawn any more.)
_Avoid_: overlay, motion graphic, title card (a title is one layout)

**Key phrase**:
A **graphic** of a line's own words on the picture, each coming up as it's said, with a highlighter sweeping over the words that matter. It's the one graphic that shows what the voice says, so a video has only a few.
_Avoid_: kinetic text, caption (captions run through the whole video)

**List**:
A **graphic** of 2 to 6 short points (steps, reasons, a before and an after) that come up one by one as each is said.
_Avoid_: bullet points, slide

**Mark**:
A see-through highlighter swept over part of a picture on the timeline (a line of a screenshot, a number in a chart). It stays with its picture, which can carry several, one after another.
_Avoid_: annotation, callout

**Behind the speaker**:
A **graphic** drawn so the person stays in front of it: they're cut out of the picture on your computer, and the words sit in the room behind them. In a format where they'd hide most of it, it's drawn in front of them instead.
_Avoid_: text behind subject, depth effect

**Making room**:
The shot pushing in and moving, or shrinking to a card over a blurred copy of itself, while a **graphic** is on, so the graphic has a clear place beside the speaker. The engine does it in a format only when nothing around the face is clear, and eases back as the graphic leaves.
_Avoid_: reframe (that's the 9:16 framing on the face), zoom

**Graphics style**:
The one look every **graphic** in a project is drawn with: font, weight, letter spacing, colours, corner radius, easing and speed. Made for this video (a type, a motion and colours taken from the video's own frames) or Your brand; older projects may use Quiet editorial, Bold and fast or Clean and clear. Changing it restyles every graphic.
_Avoid_: theme, template (a template is a layout)

**Brand kit**:
Your logo, font, colours and caption style, kept on your computer for every project and free. The Your brand **graphics style** uses it. Only kits shared with a team or clients are paid.
_Avoid_: brand profile, assets

**Editing preferences**:
How you like your videos edited, as one plain text file kept on your computer for every project and free: pace, cuts and framing, captions, B-roll, sound, look, openings and endings. Your agent writes them from your **reference videos**, and you can change them. Agents follow them before DenkoCut's own editing guidance; what you ask for on a video comes first.
_Avoid_: style guide, taste profile, house style

**Reference video**:
One of your own videos (a link or a file) that DenkoCut measures on your computer so your agent can write your **editing preferences**.
_Avoid_: example video, sample

## The edit

**Main video**:
The sequence of **clips** on track V1, minus the footage the edit removes. Its sound is A1 and the captions follow its words.
_Avoid_: A-roll, sequence, primary track

**Clip**:
A video's place in the **main video**: its in and out points and whether it's included. A video has at most one clip, so commands name a clip by its media id (`--media m2`).
_Avoid_: take (a take is a recording, not its place in the edit)

**Piece**:
A continuous stretch of kept footage in the **main video**, between two **cut points**. JSON calls pieces `segments`.
_Avoid_: segment (in prose), chunk

**Cut point**:
Where one **piece** ends and the next begins in **output time**. Renders put every cut point on the video's frame grid.
_Avoid_: splice

**Split**:
A **moment** where the **main video** is divided into two **pieces** without removing any footage.
_Avoid_: razor, blade

**Placed item**:
A video, still or sound on a **track** other than V1, starting at a **moment** of the **main video**. Its id is the id of the **proposal** that placed it.
_Avoid_: layer, overlay (Overlay is V2's label, not a kind of item)

**Track**:
A row of the timeline. V1 (the **main video**) and A1 (its sound) always exist; video tracks V2, V3 and up hold pictures over V1, and audio tracks A2, A3 and up hold sound under A1. A track can be hidden, muted or locked.
_Avoid_: lane, layer

**Side**:
The picture or the sound of the **main video**. Switching a side off blanks the picture or silences the sound of a stretch without changing its timing.
_Avoid_: channel, stream

**Leave out**:
Take a **clip** out of the **main video** entirely, so the clips after it move up.
_Avoid_: delete, remove (for whole clips)

**Disable**:
Switch both **sides** of a **clip** off where it is: it keeps its place and length but shows black and stays silent.
_Avoid_: mute, hide (those are for **tracks**)

**Gap**:
Black and silence left in the **main video** where footage was deleted without closing up, the same length as what was deleted. Closing the gap moves what follows up.
_Avoid_: hole, blank

**Spliced footage**:
Footage of another take (or another part of a **clip**) put into the **main video** at a **moment** by `replace` or `insert`. Its id is the id of the **proposal** that put it there.
_Avoid_: patch, overwrite

**Transition**:
A dissolve, a dip to black or white, a wipe or a push on a **cut point** of the **main video**, stored against the first **moment** after the cut.
_Avoid_: effect, fade (in docs)

**J cut** and **L cut**:
At a **cut point**, the sound leads its picture (J: the next clip's sound starts early, under the end of the picture before) or trails it (L: the sound before carries on under the next picture). The opposite is a straight cut.
_Avoid_: split edit, audio offset

**Sound crossfade**:
A short overlap of the sound at every **cut point** (2 frames in new projects), so cuts don't click.
_Avoid_: audio transition

**Marker**:
A labelled **moment** of the **main video**. It moves with its words.
_Avoid_: bookmark, flag

**Planned duration**:
The length of the finished video for the current edit, as it renders: every applied **proposal** counts, and nothing still waiting does.
_Avoid_: estimated length, runtime

## Changes

**Proposal**:
A recorded change to the edit, with who proposed it and why. Nothing changes the edit until it's applied: by a person, or straight away when they let the agent apply its changes (it can still be undone). The app calls a proposal a **change** (the Changes panel).
_Avoid_: suggestion, edit (for a single change)

**Proposal status**:
One of _proposed_ (waiting for a decision: "waiting" in the app, "pending" in command output), _applied_, _rejected_ or _undone_. An undone proposal can be applied again. Rejected is a decision not to apply it; undone takes back one that was applied.
_Avoid_: reverted (say rejected or undone)

**History**:
The append-only log of every **proposal** and every decision about one. The current edit is rebuilt from it.
_Avoid_: undo stack, changelog

**Version**:
An alternate edit of the same footage, kept in the same **history** and free on your computer. The first is Main; a new one starts as a copy of another. Every command works on the current version, and switching never loses anything.
_Avoid_: branch (in the app), draft, copy (a copy is a new project folder)

**Sync**:
Keeping a video in DenkoCut's cloud so your other computers, or your team's, can open and edit it: its edit, transcripts, notes and footage go up when you turn it on for that video. When two computers changed the same version, the second one's changes become a version of their own. Agent chats stay on each computer.
_Avoid_: backup, upload (for the whole feature), share (sharing is review links and people)

**Hold**:
Who is editing a version of a synced video right now. While someone holds it, other computers can't change that version and can make their own instead; it lapses a few minutes after they stop.
_Avoid_: lock (in the interface; the engine's error code is `locked`), checkout

**Critic**:
DenkoCut's hosted second pass that reviews a finished cut before the person sees it: a score out of 100, _ready_ or _needs work_, and notes at moments of the finished video, each marked _fix_ (a viewer would notice or leave) or _consider_ (a taste choice). It runs in DenkoCut's cloud (Creator and up) and is paid from the DenkoCut AI balance; checking several **versions** together names the best (Pro and up). Its review never changes the edit: an agent or the person makes the changes.
_Avoid_: reviewer (a person who comments), judge, grader

**Client workspace**:
On Studio, a workspace for one client inside the studio's own: its own people, who see only the videos put in it, while the studio's people see every video. Everyone in it takes one of the studio's seats and spends the studio's DenkoCut AI balance. The studio's review links show its own name, logo and colour instead of DenkoCut's.
_Avoid_: client project, sub-team, portal

**Agent**:
An AI that proposes changes to the edit, such as Claude Code in the person's terminal or the agent in the app's side column. Several can work on one video at once; each one's changes are recorded as `agent:<name>` and land in the same Changes list.
_Avoid_: bot, assistant (for one of several agents)

**Area**:
What an agent works on: everything, cuts and takes, captions, B-roll, audio or color. The engine refuses an agent's changes outside its area, and all of them while it's paused. People are never limited.
_Avoid_: role, scope, permission

**Notes**:
The video's brief and your standing instructions for it ("for developers new to the product", "under 90 seconds", "keep B-roll minimal"), kept short with the video. Every agent on the video reads them, so what you tell one agent reaches the others. How you like every video edited goes in your **editing preferences** instead.
_Avoid_: memory, context, brief file

**Chat**:
One agent's conversation with you: your messages, its replies and the steps it took. Each agent keeps one chat, saved with the video, and deleting the agent deletes its chat.
_Avoid_: conversation (in the interface; the engine's `conversation` command and the code keep the word), thread, session

**Runtime**:
Where an agent runs: Claude Code or Codex run by the app (Chat here) or in the person's terminal, or a model reached with an API key, OpenRouter, a model on this computer or a compatible service.
_Avoid_: provider (for where it runs), connection (in code)

## Output

**Render**:
A fast half-resolution preview file, made from the original footage.
_Avoid_: preview export

**Export**:
The final full-resolution video, made from the original footage, followed by the **quality checks**.
_Avoid_: render (for the final file), publish

**Quality check**:
An automatic test of an **export** or a file, such as loudness or black frames. An _error_ check that fails means the video isn't ready; a _warning_ is worth a look.
_Avoid_: validation, QA

**Proxy**:
A small 540p preview copy of a video, used only for live playback in the app. **Renders** and **exports** never use proxies.
_Avoid_: low-res copy, optimized media

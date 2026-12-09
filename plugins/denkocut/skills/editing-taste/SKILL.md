---
name: editing-taste
description: Editing taste for videos led by a person talking, edited with denkocut: how to plan and stage the work, how tight to cut, which pauses to hold, when pictures and graphics arrive, captions, music, openings and endings, with default numbers. Use when editing a video where a person talks (to camera, over a screen or their own clips, in an interview or conversation, a documentary, a vlog or a short) and their editing preferences leave a choice open, or when reviewing a cut before showing it.
license: Apache-2.0
---

# Editing taste

The choices an editor makes in a video led by a person talking: what to cut, what to hold, what to show and when. Each number is a default; the range after it is what usually works. Every command is a `denkocut` command. The examples leave out the project folder and `--json`; add them as the `denkocut` skill says, which also has every command's inputs. This skill has more parts: the `review` checklist and a playbook for each kind of video. Read one with `skill --action show --name editing-taste --part <part>`, such as `--part review` or `--part playbooks/interview`.

## Who decides

1. What the person asks for on this video.
2. Their editing preferences (`editing-preferences`) and their own skills (`skill --action list`). Read both before the first change.
3. The playbook for this kind of video (see Pick the playbook).
4. The rules in this file.

The rules sit under the same headings as editing preferences, so a preference under a heading replaces the rules there that it covers. Two marks:
- **Optional:** a habit that suits some videos. Use it when the brief fits, and name it in the change's `--reason`.
- **Ask:** the person's call. It's listed under Choices with its default.

## Footage

Every picture is the person's own: their clips, stills, captures and screen recordings, or a graphic DenkoCut draws. Music and sound effects come from the person's own files. When a moment needs a shot the person's files don't have, ask for it before putting a graphic there: one message with every such shot (the time, the words, what to film or record, about how long), as the `broll-taste` skill says under Asking for shots. The line stays on the face until the shot comes, or the person says to go without.

## Words used here

- **Jump cut:** a cut inside one continuous take of the same person, so the picture jumps.
- **Punch-in:** the same shot shown closer by scaling it up (`zoom`).
- **Hold:** a pause kept on purpose, so a line can land.
- **Air:** the quiet left at a cut, after the last word and before the next.
- **B-roll:** pictures shown over the voice: the person's other clips, stills or screen recordings.
- **Lower third:** a name and a role in the lower part of the frame.
- **J-cut and L-cut:** the next shot's sound starts before its picture (J), or a shot's sound runs on under the next picture (L).
- **Hook:** the opening, up to the promise, which decides whether people stay. **Cold open:** a hook made of moments lifted from later in the video.
- **Beat:** one step of the plan: a line, what's seen, what's heard.
- **Turn:** the line where the argument or story changes direction. **Payoff:** the result or line the viewer was waiting for. **Peak:** the one moment that matters most.
- **Bed:** music low under the talk. **Duck:** the bed dips while words play (`gain --duck`). **Dead stop:** voice and music both gone for a moment.
- **Callback:** a picture or line from earlier shown again when the story returns to it.
- **LU:** loudness units, how loud something sounds; 1 LU is about 1 dB.

## Pick the playbook

| The video | Playbook |
|---|---|
| The person talks to camera and explains something, with B-roll and graphics | `--part playbooks/explainer` |
| A screen recording or a demo carries the video, the person talking over it or beside it | `--part playbooks/screen-tutorial` |
| The person's voice runs over their own clips; the face shows rarely or never | `--part playbooks/voice-over` |
| An interview or conversation: a guest, a table of two or three, or guests on calls | `--part playbooks/interview` |
| A story or a case told in chapters and built on sources: a documentary, an investigation, or commentary on a written source | `--part playbooks/documentary` |
| The person films their day or a trip, moving between places | `--part playbooks/vlog` |
| A 9:16 short cut from a longer video | `--part playbooks/short` |

For a video that mixes kinds, follow the playbook for the kind that fills most of it and borrow steps from another for its stretches. Read the playbook before the first change.

## How to work

Work in stages and finish each before the next, so a problem shows up where it starts.

1. **Read.** `editing-preferences`, `skill --action list`, the brief, then the First pass below. Done when you can name the idea, the turn, the peak and each section's first line.
2. **Plan the beats.** Before placing anything, write the beats in order: each section's first line, what's seen, what's heard, and where the holds, turns and peak fall. Record each with `marker add --word <first word> --label "Beat 3: <what happens>"`. Done when every section has its beats and every beat a line.
3. **Settle the look.** One graphics style for the video, chosen as the `broll-taste` skill's `looks` part says (`skill --action show --name broll-taste --part looks`): `graphics-style --style brand` when `brand-kit` shows a kit; otherwise worked out from the person's reference videos when they have some (`reference --action study`, then sheets of their graphics), else a look made for this video from the brief's tone. Say the look back in one line (style, accent, type) in your first message.
4. **Ask once.** Every open choice in one message, each with your default (see Choices), together with the plan when the brief leaves its shape open (the opening, what goes for length, the peak). Under `--auto-apply all`, take the defaults and say which.
5. **Build in this order,** checking each stage in `timeline` and `status` before the next: clean-up and retakes, holds, the opening, sections and ending, framing, pictures and graphics, sound and music, captions.
6. **Second pass on the render.** `render --target 16x9` (and `--target 9x16` for a short), `check <the render's file> --project <folder>`, then work through the `review` part. Fix what you find before showing anything.
7. **Hand over** as the `review` part says: what changed by kind, with seconds; what was given up; which choices came from the person and which are this file's defaults, named, so the next video can differ. When a note from the person would apply to every video, offer to add it to their editing preferences, keeping the rest.

## First pass: read before cutting

1. Read the brief and the whole `transcript`. Write down the idea in one sentence, the turn, the peak, and the sections.
2. Mark from the words:
   - **Holds:** after the one to three lines that matter most; between a set-up and a short reply (a question answered in four words or fewer); after a hard question, before its answer; before a reveal. `marker add --word <first word after the pause> --label "Hold: <why>"`.
   - **Face lines:** turns, questions, opinions, warnings and lines said straight to the viewer.
   - **Things named:** each thing, place, number, term, step or list item worth showing.
   - **Section starts:** where a new step, place, person or time begins.
   - **Picture-led stretches:** where the picture is the point (a demo, a result, an event), and the sentence that sets each up.
   - **Threads:** each question or promise the opening raises, so the ending can close it.
   - **Retakes:** lines said again later or in other words.
3. Look over the picture: `shots` across the whole video, then a sheet wherever the words say something happens on screen.

Done when every sentence has been read and every hold has a marker.

## Pace

1. **Tight talk.** Leave 0.1 to 0.2 s of air between sentences inside the flow of speech (median 0.18 s; 0.12 to 0.32). For energetic talk, clean up with `clean --max-pause 0.45 --keep-pause 0.08` (max-pause 0.35 to 0.6, keep-pause 0.03 to 0.12); the defaults (0.6 and 0.15) suit a calm video or a conversation. `clean` skips any pause an earlier clean-up proposal covered, even a rejected one, so the first clean-up sets the pace: on a project not analysed yet, run `transcribe`, then `clean` with your settings, then `faces`, in place of `analyze`. When a clean-up was already proposed, keep its pauses and tighten by hand (`cut --media --from --to`) only where the pace drags.
2. **Holds survive the clean-up.** Once the clean-up is applied, give back each hold it cut: `restore --media <m> --from <the last word's end> --to <that end plus the hold>` (file times from `transcript --format words`). Hold 1 to 2.5 s after a key line; 0.9 to 2.6 s between a set-up and its reply; 1.5 to 3.5 s after a hard question, with the thinker's face on screen 0.5 to 1.5 s into it; 0.3 to 0.5 s before a reveal (cut to the reveal inside that pause). About three holds in ten minutes; the fastest tutorials keep none over 0.6 s. A hold stays clear: nothing placed over it, no zoom, music out (Sound and music 2).
3. **Let the example play.** When the picture is the point, the voice sets it up in one sentence, stops for 2 to 8 s while it plays, then comments. After a result lands, the next words come 1.2 to 1.6 s later (0.3 to 0.5 s when they give its number). A clip heard with its own sound goes into the main video: `insert --at <s> --with-media <m> --with-from <s> --with-to <s>`; pictures placed on V2 and up play silent. In footage that is itself the main video, `restore` what the clean-up took.
4. **The cutting pace follows the job; the voice keeps its speed.** Change the picture fast over stories, concrete things and narration (every 1 to 2.5 s); slow down (3 to 5 s a picture, or one picture for a whole idea) while an idea is built, in conversation, in reflection and at the peak. Changes a minute can differ three to five times between sections. A slow scene after a fast one holds its shots about 2.5 times longer and keeps its pauses.
5. **The hook is the busiest stretch:** 1.3 to 2.8 times the rest's rate of picture changes, then settle in steps. The shape of the hook comes from the playbook; a question asked straight to camera holds the face instead (Openings and endings 3).
6. **Never still for long.** A placed still or picture held over about 4 s moves slowly: `transform --item <id> --key <start> --scale 100`, then `--key <end> --scale 106` (graphics take no `transform`; a long graphic gives way to the next part instead). In calm narration a big change comes every 5 to 8 s. Flag any stretch of 20 to 30 s with no cut, placed item, keyframe or zoom.
7. **Optional: a fast run for "a lot" or "time passed".** Only on the words that say it, once or twice a video: the person's stills at 0.15 to 0.25 s each (`place --media <m> --track v2 --at <s> --length 0.2`, back to back), or 0.5 to 1 s each for time passing.
8. **Cut what doesn't earn its time.** For a target length, cut set-up, process and lines that say what the picture already shows; never cut inside the line that carries the feeling. A favourite shot that delays the ask is cut to about 5 s; the peak the video was built for plays in full.

## Cuts and framing

1. **Cut where the next sentence's sound starts.** Leave the pause under the outgoing picture and change the picture as the voice comes back, within 0.1 s; in a conversation, cut to the new speaker 0.1 to 0.2 s before their first sound. `clean` and `cut` keep 0.04 s clear of words plus the keep-pause, so keep-pause 0.08 or less lands it. A placed picture that arrives with a sentence goes on its first word: `place --word <id>`. After a pause, transcript word times can run early by up to half a second: check a sheet.
2. **Every jump cut changes the framing** in a polished video. After the clean-up, `zoom --jump-cuts --amount 125` (115 to 135; the engine's default of 112 is gentler than most edits use), and again after later cuts. With a second camera or a listener, cut to it across the join instead.
3. **Cut on movement.** When a cut turns to a new place or section, land it a few frames into a movement (a lean, a point, a rise) so the motion carries across. When a shot starts on the person moving or entering, keep that lead-in (0.1 to 0.7 s). Look with `shots --from <s> --to <s + 1> --sheet` (24 frames, about one every 0.04 s); `restore` a lead-in the clean-up took; `cut --media --from --to --snap-to-shots` ends a cut on a shot change.
4. **Hard cuts.** Join with plain cuts. A soft transition marks a seam (an aside, a jump in time, a new place, the conclusion), one kind for one stated job, the same length each time, at most about one every 2 minutes: a dip to black (`transition add --at <s> --kind black --duration 0.5`, 1 for a long jump, inside a pause of 0.25 s or more), a dissolve into an aside (`--kind dissolve --duration 1.2`), or a short flash at section starts (`--kind white --duration 0.2`).
5. **Start a section with a change:** a new place, the music in or out, a card or a term title (Openings and endings 3), or the person's own line saying where they are or what comes next. `marker add --word <first word> --label "<section>"` at each start.
6. **Show a real event for real:** the build-up, the event, the reaction, then the result held 3 to 8 s, with the room's sound and its silence. Cut only the waiting in the middle (`cut --media --from --to --snap-to-shots`).
7. **Clean up in passes.** `clean` takes pauses, filler words and exact restarts. Then read for lines said again in other words or much later, line up every take of the line, and cut the others (`cut --words <ids> --reason "Said again in full at <time>"`). Keep the last complete take unless it's clearly worse, and name the choice in the reason. Done when no run of six or more words appears twice in what's kept.
8. **Read and listen before cutting a stretch for its picture.** Dense, excited speech can carry an empty picture, and transcript words that make no sense may be another voice (a demo or a playback). Look (`shots --sheet`) and read around it; when unsure, keep it and say so.
9. **Name each new speaker once,** at their first appearance: `graphic --layout lower --main "<name>" --small "<role>" --at <0.2 to 1 s after their first word> --seconds 5` (4 to 8). After that their voice can carry over pictures.
10. **Go closer for weight.** The hardest lines (loss, pressure, a confession, dry irony) get the closest framing: `split --at <the line's start>`, then `zoom --at <inside it> --kind punch --amount 140` (up to 190 for one line, held through the pause after it). Save the special shot (a second angle, the biggest punch-in) for one chosen moment rather than alternating it.

## Captions

These rules say whether and when words go on screen; how captions read and look (the words, breaks, style, size and place) follows the `caption-taste` skill.

1. **Follow the caption setting.** Vertical (9:16) video always runs captions. For horizontal (16:9) video, the person's saved answer decides (`status`'s `horizontal_captions_saved`; a new project already starts with it). When it's null, ask once whether 16:9 videos should run captions (many long talk-led videos run none and put a few words on screen instead), then `captions --horizontal <their answer> --remember`.
2. **Key phrases,** when running captions are off: only the strongest few, 1 to 4 words (a number, the second half of a contrast, the ask), on screen 1 to 3 s, from the phrase's first word: `graphic --layout phrase --main "<phrase>" --small "<the word to mark>" --at <its first word's start> --seconds 2` (its words come up as they're said; leave `--small` empty to mark none). Put them over B-roll, a screen or a plain stretch, with the face clear. Every number, date and comparison word on screen matches what's said under it.
3. **Words that must be read:** a passage read aloud, or a voice that's hard to follow or unseen, goes on screen as it's said: one `graphic --layout quote --main "<the sentence>" --small "<who>" --at <its first sound> --seconds <its reading>` per sentence (captions can't be on for one stretch).
4. **Shorts:** see `--part playbooks/short`.

## B-roll and graphics

These rules set when pictures arrive and how often. What each picture shows, the words on screen and the look are in the `broll-taste` skill: read it before placing the first picture or graphic (`skill --action show --name broll-taste`).

1. **Show the thing as it's named.** A picture arrives on the first word that describes the thing, or up to 0.3 s after its name; text lands on its word (0.25 s before to 0.3 s after). Add a moment for each (`moments --action add --words <ids> --kind clip --brief "<what to show>"`, or `--kind graphic`), then `place --media <m> --track v2 --word <id> --from <s> --length <s>` or `graphic --moment <id>`. Nudge with `place --move <item> --at <s>`, which moves graphics too.
2. **The face carries the turns.** Keep the face uncovered for face lines (First pass 2), and cover how-it-works sentences with pictures. A run without the face can last up to about a minute over exposition when it starts and ends on the face and the face returns for the key line. How much of the video shows the person varies from under 10% to over 80%: ask when the brief doesn't say.
3. **One job per picture.** Add a picture where it shows what the words can't: where, how big, who says so, what something looks like or does; literal when in doubt. Jokes, props and gestures stay on the face. `moments --action suggest` marks every spoken number: keep one only when it needs a picture or carries the argument, and `moments --action remove --id <id>` the rest. About 2 to 5 pictures a minute, each 2 to 8 s. Leave out good clips that are off the video's one theme, and name them in the hand-over.
4. **In a list, one picture per item, on its word:** 0.3 to 1.2 s an item for a quick list, 1.5 to 2.7 s when each needs reading. Graphics last at least 1 s, so quicker items are the person's stills or clips with `place --length 0.6`. `layout --kind grid` shows up to three items with the speaker. Short points said within about 15 s can be one graphic that builds, each point coming up on its word: `graphic --layout list --main "<point>; <point>; <point>" --small "<what they are>"` (2 to 6 points). A list the video returns to gets the same card each time, with its count: `graphic --layout title --main "<item>" --small "2 of 4"`.
5. **Few words in a graphic.** A graphic carries a number, a name or a short line, and the voice does the explaining: `--main` a few words, `--small` one short line, and different words from the sentence being said.
6. **Text stays up long enough to read:** at least 1 s plus 0.4 s a word, about 3 words a second at most. Look at each graphic before showing it: `graphic-preview --item <id> --still`, and open its `stills`, drawn over the frame it lands on in each format.
7. **Text adds what the voice leaves out:** a term the viewer may not know gets a one-line definition as it's explained (`graphic --layout title --small "<TERM>" --main "<definition>" --at <the term's start - 0.5> --seconds 6`); a rounded figure gets its exact value, or other units (`graphic --layout stat --main "<exact>" --small "<other units>"`); a side note goes in a `lower` (2 to 4 s). Facts only from the person's brief or sources.
8. **One graphics style a video** (`graphics-style --style <one>`, set in How to work 3), so every graphic shares one accent colour, used for the answer.
9. **Graphics never sit on the face** unless the person asks (`graphic --over-face true`). The engine keeps them off it and off the captions in each format: a stat or a lower third moves to the side away from the face, and anything still in the way moves above or below the face (`render.place` in `timeline`). It never hides the speaker, so a big title or quote that has no room beside the face belongs over B-roll or a screen; keep face lines (First pass 2) clear of it. Check it with `graphic-preview --item <id> --still`.
10. **Montages from the person's own shots:** about 1.2 s a shot (0.4 to 3.7), cut to the action rather than forced onto the beat: `place --media <m> --track v2 --at <s> --from <s> --length 1.2` for each.
11. **Compare in pairs:** before and after, or A and B, side by side (`layout --kind split`) or one after the other with the same question asked of each, 2 to 4 s each. When the words choose one, fade the other on the deciding word (`transform --item <id> --key <t> --opacity 100`, then `--key <t + 0.4> --opacity 30`).
12. **One picture for one explanation.** Hold an idea that's built clause by clause on one picture that changes as it goes (the person's own whiteboard, screen or model recording, 15 to 60 s: `place --media <m> --track v2 --word <id> --from <s> --length <s>`), with each part marked on it as it's named (`graphic --layout mark --on <the picture> --box x,y,w,h --at <s>`), or one graphic that builds part by part (`--layout list`), rather than a new unrelated picture each sentence.

## Sound and music

Cleaning voices, levelling sources against each other, keeping the room under cuts and the mix's numbers follow the `sound-taste` skill; these rules are about where music and sound go.

1. **Music under the talk is the person's choice:** ask once when the preferences don't say, and follow the playbook's default until they answer. A bed: `place --media <music> --track a2 --at <s> --length <s>`, then `gain --item <id> --duck -12` to dip under speech, or `gain --item <id> --db <level>` with no duck for a steady bed. Beds that work sit about 16 to 20 dB under the voice in its pauses; the person's ear sets the final level.
2. **Music out for what matters.** For a hold, the key line, a joke, a demo, a reveal, a real event, testimony and conversation, take the music out entirely: `split --item <music> --at <s>` at both ends, then `unplace --item <the middle part>`. Cut it within 0.25 s of the last word before, and bring it back on a cut. A ducked bed rises again in any pause of 1 s or more, so the hole is what keeps a hold silent.
3. **Music changes on section starts:** in, out or a new piece on a section's first cut, at full level within 0.1 to 0.4 s and out over 1 to 1.5 s (`gain --item <id> --fade-in 0.3 --fade-out 1.2`). `music --item <id>` gives the song's `rises` and `takes_off` in timeline seconds (`on_timeline`), to land one on a cut.
4. **A wordless moment of a second or more is full or empty:** sound near the voice's level, or at least 8 LU under it.
5. **Speech at one level** across places, speakers and clips; a shown clip at the talk's level. When a piece sounds louder or quieter than the rest, `gain --at <piece> --db <change>` toward the rest, and ask the person to listen.
6. **A J-cut into a new place or a reaction,** about 0.5 s: `audio-cut --at <cut> --kind j --seconds 0.5`.
7. **Optional: sound effects** on the frame of their action, from the person's own sound files, a little under the voice: `place --media <sound> --track new --at <s>` for the first one (it makes a sound track of its own, apart from the music on A2), then `--track <that track's id>` for the rest.
8. **Mark the real turns with sound.** At ordinary pauses the bed carries on. At the few turns that matter (at most about one every 2 to 3 minutes), either keep a breath of 0.6 to 1.2 s before the next line with the music under it, or stop dead: voice and music gone for 0.4 to 1.7 s, the next part starting on the voice's return with a new picture (`split --item <music> --at <pause start>`, `gain --item <first part> --fade-out 0.2`, then `place --move <second part> --at <the voice's return>`). Which one is a choice (see Choices).
9. **Let the picture's own sound speak.** A payoff with its own sound (an engine, a crowd, a product working) plays 9 to 18 dB over the bed, the voice out (Pace 3). A loud clip cut against dry talk works at most twice in a hook.

## Look

Colour correction, matching takes and looks follow the `color-taste` skill; these rules are about framing and consistency.

1. **One home base.** Takes from one setup share framing and look: `match --to <the best take>`, and the face's height stays within about 0.07 of the frame's height across them (from `faces`), apart from punch-ins. Other places keep their own look; lift a scene that's too dark with `grade --at <s> --exposure <stops>`, checked with `scopes`.
2. **Talking framing,** when reframing a shot with `transform --scale --y`: face height about 0.33 of the frame (0.23 to 0.56), the top of the face about 0.19 of the way down.
3. **Colour with a job.** The style's one accent points at the answer; stills from many sources can be calmed to sit together (`grade --item <id> --saturation -40`) so the accent stands out.

## Openings and endings

1. **Start talking at once:** the first word within 0.3 s. Cut what comes before it (`cut --media <m> --from <s> --to <s>`), unless the playbook's opening is a chosen device.
2. **Say what it's about early:** the topic clear within 10 to 40 s; the promise (what the viewer will get) within about 30 s, or about a minute in a video over 20 minutes. When the person says it later, suggest a preview of their own line near the start: `insert --at <s> --with-words <ids>`. The line then plays twice, early and again in its place (removing the later one would remove the copy too).
3. **Choose the opening by the kind of video,** as the playbook says: the payoff first (the result, then how it came about), a question asked straight to camera (the face held 8 to 12 s), the problem shown, a story's outcome in one sentence, or a cold open. Sections of a long video are marked by cards that name each part, by term titles as each idea is named, or by a break in sound and picture; see Choices.
4. **Plant and pay off.** A picture shown early comes back when its idea pays off, and when the story returns to something, show the same picture again for 1 to 4 s (`place` the same clip `--from` the same point, or the same graphic again). The ending can call back to the opening.
5. **End on the last line,** within 0.2 to 1 s of the last word, an end card straight after if the person uses one. A fade, when wanted: `transform --at <s> --key <t> --opacity 100`, then `transform --at <s> --key <t + 0.6> --opacity 0`. A long held close suits only an emotional peak, and is asked.
6. **Brand moments stay short:** a logo or branded open of 1 to 8 s (`graphic --layout title --seconds 2` in the brand style).
7. **Close the loop.** Before the end, every question and promise from the opening has its answer (the Threads from the First pass), a promised list gets its recap, and the last line answers the first.

## Choices

The person's preferences settle these. When they don't, use the default, ask about the ones marked Ask in your one message, and name each pick in its change's `--reason` ("Default: hidden jump cuts").

| Heading | Choice | Default |
|---|---|---|
| Pace | Pauses trimmed evenly, or kept in slow scenes | Trimmed where it informs or sells; kept in a slow scene after a fast one |
| Pace | Long wordless beats: none, short holds, or breathers with the picture's own sound | Holds as marked; breathers only where the picture's sound pays off |
| Cuts and framing | Jump cuts hidden or left visible (Ask) | Hidden; visible in a vlog |
| Cuts and framing | Punch-in at every jump cut, or one special shot | Both: 125% at jump cuts, the biggest move kept for one line |
| Cuts and framing | Soft transitions: none, or at seams | None; at seams in a documentary |
| Captions | Running captions on 16:9 videos (Ask) | Ask once, keep it with `captions --remember`; 9:16 always captioned |
| Captions | Key phrases on screen | A few, about one a minute at most |
| B-roll and graphics | How much the person is on screen (Ask when the brief doesn't say) | The face lines on camera, pictures over the explaining |
| B-roll and graphics | Text before, on or after its word | On the word; after the line in a conversation |
| B-roll and graphics | Name plates, or an introduction in the narration | Name plates on first words |
| Sound and music | Music under the talk (Ask) | The playbook's default |
| Sound and music | Turns: a breath with music under, or a dead stop | A breath; a dead stop only at the few marked turns |
| Sound and music | Music under conversation and testimony | Off |
| Look | A dark or light ground for graphics | The graphics style's |
| Openings and endings | The hook's shape and length (Ask when more than one fits) | The playbook's default |
| Openings and endings | Sections: cards, term titles, or untitled breaks | Cards over about 15 minutes; term titles under |
| Openings and endings | A recap before the end | Only when a list or steps were promised |
| Openings and endings | Tail and credits | End card within 1 s; credits only when the person has them |

## Before showing it

Work through the `review` part before telling the person the cut is ready. Done when every item in it is checked or marked as not applying, and your message says what you checked and what you kept on purpose.

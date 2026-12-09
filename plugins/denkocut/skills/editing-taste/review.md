# Review before showing a cut

The second pass, after the build and before telling the person a cut is ready. Render it first (`render --target 16x9`, and `--target 9x16` for a short), run `check <the render's file> --project <folder>`, then measure what the project's data can tell you, look at what needs eyes, and ask the person to listen to what needs ears. Rules cited as "Pace 2" and so on are in `editing-taste`. An item that doesn't fit this video is marked as not applying, with the reason.

## Measure

Times come from `timeline` (cuts, pieces, placed items, markers), `transcript --format words` (word times in each clip's file), `moments --action list` and `faces`. Word starts after a pause can run early by up to half a second, so treat timings against words as approximate.

| Check | Passes when | Rule |
|---|---|---|
| First word | within 0.3 s of the start, unless the playbook's opening is a chosen device | Openings and endings 1 |
| Last word | 0.2 to 1 s before the end, or before the end card | Openings and endings 5 |
| Topic and promise | topic clear within 40 s; promise within 30 s (about a minute in a video over 20 minutes) | Openings and endings 2 |
| Hook | the hook has at least 1.3 times the picture changes a second of the rest (cuts plus placed items starting) | Pace 5 |
| Pace by section | changes a minute differ between story and explaining sections; a slow scene keeps its pauses | Pace 4 |
| Longest stretch with no change | 20 to 30 s or less with no cut, placed item, keyframe or zoom; every still over 4 s moves | Pace 6 |
| Air at talk cuts | at most cuts between sentences, the next word starts within about 0.1 s of the cut | Cuts and framing 1 |
| Holds | each hold marker still has its pause, with nothing placed, zoomed or cut inside it and no music under it | Pace 2 |
| Questions | no clean-up cut sits between a question and a short reply, or inside a pause of 1.5 s or more after a hard question | Pace 2 |
| Jump cuts | each cut whose two sides come from one take (`out` and `in` in the same clip, not `continuous`) changes framing (`transform.scale` differs by 10 or more) or has a picture across it; unless the person chose visible jump cuts | Cuts and framing 2 |
| Section starts | each section marker has a change within 1 s (a cut, a card, music in or out) | Cuts and framing 5 |
| Items on their words | each placed item starts no more than 0.5 s before or 0.3 s after its moment's `at` | B-roll and graphics 1 |
| Reading time | each graphic lasts at least 1 s plus 0.4 s a word of `main` and `small` | B-roll and graphics 6 |
| Words on screen | every number, date and comparison word in a graphic is said within 2 s of it, with the same meaning | Captions 2 |
| Repeats | no run of six or more words appears twice in what's kept | Cuts and framing 7 |
| Qualifiers | every number or claim kept with the qualifier said with it (shorts especially) | `--part playbooks/short` |
| Transitions | one kind at most, each at a seam with its job in its reason | Cuts and framing 4 |
| Music | none under holds, conversation or testimony; changes on section starts; under talk only if chosen | Sound and music 1, 2, 3 |
| Threads | every question and promise from the opening is answered before the end | Openings and endings 7 |
| Framing | face height within about 0.07 across takes from one setup, apart from punch-ins | Look 1 |
| Export | every error-level check passed; every `notes` entry a change answered with (a `flash` or a `jump_cut`) fixed or explained | the agent guide |

Done when every row has a value, and each failure is fixed or explained.

## Look

- A sheet from a second before to a second after each new cut (`shots --from <s> --to <s> --sheet`): no flash, no unintended jump, movement that carries on.
- A still of every graphic (`graphic-preview --item <id> --still`): the words fit and read. Each graphic's `render.place` in `timeline` for both formats: a `full` one hides the speaker, so it must not land on a face line.
- The first and last 2 s as sheets.
- Each payoff and reveal: its picture lands on its word, and nothing shows it clean before.
- Every face line, joke, gesture and key answer: uncovered.
- Takes from one setup alike in brightness and colour (`scopes` on a frame of each when unsure).
- Borrowed pictures carry their source; claims against someone have their answer (documentary playbook).

Done when every new cut, graphic, payoff and edge has been looked at.

## Ask the person to listen

In the message that hands the cut over, ask the person to listen for:
- the voice's level across places, speakers and clips, and shown clips against the talk;
- the music's level under the voice, and whether it's in the right places;
- each deliberate silence after export (the export's loudness step can lift quiet parts);
- sudden jumps in sound at cuts.

## Report

The hand-over message says, in a few lines each:
1. What you checked, what failed, and what you did about it.
2. What changed, by kind, with seconds (lines, pauses, retakes, pictures), and what was given up to get there.
3. What you kept on purpose and why: each hold, each retake choice, visible jump cuts, a long silence, a stretch kept for its words.
4. Which choices came from the person and which are defaults, named ("Defaults kept: 125% punch-ins, a breath at turns, no captions on 16:9"), so the next video can be different.
5. What to listen to first.

Done when the message covers all five.

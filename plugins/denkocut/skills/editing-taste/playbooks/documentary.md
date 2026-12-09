# Playbook: documentary, investigation or story in chapters

A story or a case told in chapters and built on sources: footage, stills, documents, recordings, interviews and drawings, with the person narrating or presenting. Commentary on a written source follows the same playbook, with the changes under "When the proof is written". Rules cited as "Pace 2" and so on are in `editing-taste`; the person's preferences and words come first.

## Shape

- **Hook,** shaped by the story (see Choices), cut two to three times as fast as the body. The topic by about 0:40, the promise by about a minute.
- **Chapters** of 1 to 10 minutes, each opening on a change seen and heard.
- **The picture follows what each sentence does:** a sourced fact shows its source; an event shows a scene; an explanation holds one picture that builds; a human moment stays on the face.
- **Fast over stories, slow over explanations;** the voice keeps one speed.
- **Fair on screen:** every borrowed picture says where it's from, the other side is heard, and opinion is marked.
- **Ending:** a breath, the conclusion that answers the opening, callbacks, the last line, then the end card or credits.

## Numbers

| | Default | Usual range |
|---|---|---|
| Quiet between sentences | 0.2 s | 0.14 to 0.44 s; up to 1.2 s before a turn |
| Clean-up | `--max-pause 0.6 --keep-pause 0.12` | max-pause 0.45 to 0.8 |
| Hook | 1 minute in a 20 to 45-minute video | under 30 s (a story) to 3 minutes |
| Picture changes a minute | stories 20 to 28, explanations 6 to 9 | 4 to 40 |
| A big change | every 5 to 8 s; a still held over 4 s moves | |
| Chapters | 3 to 4 minutes | 1 to 10 minutes |
| Chapter cards | 5 s, after 1 to 3 s without voice | 3 to 5.6 s |
| Breath before a reveal | 0.8 s, music under | 0.6 to 1.2 s |
| Dead stops | 0.7 s, one every 2 to 3 minutes | 0.3 to 2 s |
| Music bed, when used | 18 dB under the voice in its pauses | 13.5 to 28 dB |
| The picture's own moment | 4 to 11 s, about one every 5 minutes | |
| Soft transitions | at seams only: dissolves 1.2 s, dips 1 to 2 s | none, to one every 2 minutes |
| Breath before the conclusion | 1.4 s of black | 1 to 5.6 s |

## Steps

1. **Read.** `editing-preferences`, `skill --action list`, the brief, then the First pass in `editing-taste`. Also mark: the opening's puzzle or outcome; each chapter's question; each reveal and the line before it; each source (what it is, who made it, when); each claim against someone; where the reporting stops and opinion starts; lines about death, injury or violence. Done when every source and claim has a marker or a note.
2. **Ask once,** every open choice together (see Choices).
3. **Clean up.** The narration or the presenter's takes are the main video (a sound-only narration can't be: see `--part playbooks/voice-over` step 1). On a project not analysed yet: `transcribe`, then `clean --max-pause 0.6 --keep-pause 0.12`, then `faces`. Then the retake pass (Cuts and framing 7) and the holds (Pace 2).
4. **Plan the chapters.** Write the beats of each chapter: its question, its first line, and for each sentence what it shows (its source, a scene, one building picture or the face). Sources and scenes take turns in runs of 10 to 40 s. `marker add --word <first word> --label "Ch 2: <question>"` at each start. Done when every sentence has its picture kind.
5. **Hook.** Build the chosen shape: a story's outcome in one sentence, a short pause, then three rising consequences, one picture per clause; a puzzle, with 8 to 20 s of the most intriguing picture under music before the first sentence and a pause of 1 to 1.5 s after it; or the promise, proofs with their numbers on screen, the doubt, and the questions the body answers. Tease with 0.75 to 1.4 s pieces of the body's own best pictures (`place --media <m> --track v2 --at <s> --from <the moment used later> --length 1`). Done when the topic lands by 0:40 and every teaser pays off later.
6. **Chapter starts.** Each chapter opens on a change (Choices): a card read aloud, `graphic --layout title --main "<the question, 3 to 6 words>" --small "Part 2" --at <s> --seconds 5`, with 1 to 3 s without voice before it and the music changing on it; a term title as each idea is named, 1.2 to 4 s; or an untitled break: the last picture held with the music, a cut to an empty frame, the voice back over it. After a break (a sponsor read, an aside), show the chapter's card again.
7. **Pictures.** Each on its naming word (B-roll and graphics 1). A borrowed picture carries what it is and where it's from on first appearance, and its date in a story told over time, said or shown within about 0.5 s: `graphic --layout lower --main "<what, date>" --small "<source>" --seconds 3`. A drawing or reconstruction says it is one. A still held over 4 s moves (Pace 6). After a drawing of a real thing, show the real thing within about 2 s. A run of very short pictures only on the words that say "a lot" or "time passed" (Pace 7).
8. **Explanations.** One picture that builds for one idea (B-roll and graphics 12): the person's own recording, or one graphic per part back to back, a new part every 2 to 5 s. A term gets its definition as it's explained (B-roll and graphics 7). Two options weighed: side by side, the loser faded on the deciding word (B-roll and graphics 11). A list the story narrows: the same card each time it returns, with its count.
9. **Quotes and evidence.** A quotation read aloud is its own scene: `graphic --layout quote --main "<the words>" --small "<who, date>" --at <the reading's first word> --seconds <its reading>` (up to 20 s; split a longer one by sentence), with the bed thinned under it (`split` the music at both ends, `gain --item <middle part> --db -5`). When the story reaches a real recording, the narrator stops, the music goes out 5 to 10 s before and stays out (`split`, `unplace`), and the recording plays with its own sound (`insert --with-media --with-from --with-to`), with its source line, at the talk's level (`gain --at <piece> --db`).
10. **Fairness.** After each claim against someone, their reply (or that they declined) on the same `quote` card layout each time. Loss is counted, not shown: numbers as `stat` graphics, nothing placed over lines about death or injury, one aftermath picture held 3 to 5 s. Someone accused but not convicted is shown through the evidence after their first appearance. Where the reporting stops and the judgement starts, the person says so, and a `title` card can mark it.
11. **Pace by section.** Read changes a minute per chapter from `timeline`: stories 20 to 28, explanations 6 to 9, the closing montage fastest. Changes come every 5 to 8 s even in the calmest chapter.
12. **Sound.** A bed per the person's choice, about 18 dB under the voice in its pauses (`gain --item <id> --db <level>`), changing on chapter cards. Music out for evidence, testimony, the peak and the turns (Sound and music 2). At the few turns that matter, a breath or a dead stop (Sound and music 8). Where the picture's own sound pays off, let it play 4 to 11 s, 9 to 18 dB over the bed (Sound and music 9).
13. **Asides and sponsor reads.** An aside gets its own look (`grade --at <s> --look <one>` on its pieces) and a dissolve in and out (`transition add --at <s> --kind dissolve --duration 1.2`). A sponsor read starts from a bridge line in the story, its name on screen as it's said (`graphic --layout lower --seconds 3`), and ends with about 1 s of quiet and the chapter's card again.
14. **Look.** One ground: the graphics style's, held to the end. Stills from many sources calmed to sit together (`grade --item <id> --saturation -40`) so the style's accent points at the proof. When threads alternate, each keeps its own setting or grade.
15. **Ending.** Every thread closed. A breath before the conclusion: `transition add --at <the cut before it> --kind black --duration 1.5`. The conclusion answers the opening puzzle; callbacks of 1 to 4 s to pictures from earlier (Openings and endings 4). The last line, then the end card or credits within 1 s; the last line can run under them.
16. **Review** with the `review` part, plus: every borrowed picture sourced, every claim answered, nothing over lines about death or injury, every chapter question answered.

## When the proof is written

Commentary on a page, article, post or document, read and answered:
- **Opening:** the source named within 3 s and its claim shown on its own pages; the person's position in one uncut take; a quiet title on a breath, with music under the opening only.
- **The page on screen only while it's cited:** it enters in the pause before the citing sentence and leaves in the pause after. The person's opinions and made-up examples stay on the face.
- **A document named on its header** for about 2.5 s, then the passage for 3 to 12 s. Until pages can be marked, push in on the passage as it's read (`transform --item <id> --key <t> --scale 100`, then `--key <t + 0.5> --scale 130 --x <x> --y <y>`), or put its exact words in a `quote` card.
- **Two angles,** cut straight in the pause after a sentence, about one sentence start in three; dip to black in and out of each page (`transition add --kind black --duration 0.5`, 1 for a long one).
- **Pauses kept** in a long argument: about 0.25 s inside a clause, 0.5 s after a sentence (`clean --max-pause 0.9 --keep-pause 0.2`).
- **Nothing without a job:** pages only where something is cited, no music, zooms or effects in the body.
- **Ending:** the source's own last line, then the person's one-line answer to it; the end within about 0.4 s of the last word, a fade over about 1 s.

## Choices to ask

| Choice | Default |
|---|---|
| The hook: an outcome, a puzzle, or promise, proof and doubt | An outcome for a story, a puzzle for a mystery, promise and proof for an explainer |
| Chapter starts: cards, term titles, or untitled breaks | Cards over about 15 minutes; term titles under |
| Music under the narration | A quiet bed when the person gave music |
| Turns: a breath with music under, or a dead stop | A breath; a dead stop at the few marked turns |
| Soft transitions | At seams only |
| Music under testimony | Off |
| Running captions on a long 16:9 video | As the project is set (Captions 1) |

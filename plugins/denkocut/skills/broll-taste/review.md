# Review the B-roll before showing it

The check on pictures and graphics, after placing them and before telling the person the cut is ready. It runs with `editing-taste`'s `review` part, which covers cutting, sound and timing against words. Rules cited as "Plan 4" and so on are in `broll-taste`.

## Look at the set

1. **Every graphic over its frame:** `graphic-preview --item <id> --still` for each, and open every `stills` picture (one per format). Judge each at phone size (`text` part, Reading).
2. **All of them together:** `graphic-preview --sheet` draws every graphic in one picture, in the order they play (`sheet.path`; `sheet.items` gives their ids row by row). Ask two questions:
   - **One set?** One look, one accent, one type pairing; nothing that looks borrowed from another video.
   - **Templated?** Any two that are the same picture with new words, for points that aren't the same kind of thing (a list's items are allowed to match). Change one by what its line holds (Showing 2), or remove it.
3. **The person's own pictures:** for each placed clip or still, look at its frames (`find`'s `still`, or `shots --from <s> --to <s> --sheet` for footage in the main video) for text of its own where a graphic's words would sit, and for a busy area under text.

## Measure

Times come from `timeline` (placed items, each graphic's `graphic` and `render.place`), `moments --action list` and `transcript --format words`.

| Check | Passes when | Rule |
|---|---|---|
| Treatments | every picture line has a moment with its reason; face lines have none; the treatment follows what each line holds, and no one treatment runs throughout | Plan 1–5 |
| Open and close | the first and last lines are on the face (or the person chose otherwise) | Plan 6 |
| Full pictures | each 3 to 8 s, or its reason named; none back to back | Plan 6 |
| Gaps | pictures meet or leave at least 1 s of face between them | Plan 6 |
| Behind | each graphic behind the speaker reads on its stills, in every format; where a still's `behind` says it went in front, it still reads there | Plan 3 |
| Big moment | one graphic or picture is the big moment, on the key claim | Plan 6 |
| Real material | every number, name, logo, screen and quote comes from the transcript, the brief or the person's files | Showing |
| Paste test | every graphic carries something only this video has | Words used here |
| Same layout | no three graphics of one layout in a row for different kinds of point | Showing 2 |
| Words | none repeats four or more words the voice says around it; `--main` and `--small` say different things | `text` 1, 4 |
| Reading time | each graphic at least 1 s plus 0.4 s a word; stats at least 3 s | Timing 3 |
| Edges | each picture starts and ends between words | Timing 2 |
| One focus | no two graphics at once, no punch-in or moving picture under a graphic | Timing 4 |
| 9:16 bands | no text in the top 13%, bottom 19% or the right-hand rail; nothing on the captions | `text` Placing 2 |
| Look | one look, chosen before the first graphic, with its reason | `looks` |

The engine's own notes on graphics (in `graphic`'s output, and as a warning from `render`, `export` and `check`) flag some of these; answer each one with a change or a reason.

## Take away

For each graphic, and for each decorative part the look gives you a choice over (a kicker, a picture behind text, a `--blend`), name the job it does. Then picture the cut without it: when the viewer loses no fact, name, structure or feeling, remove it (`unplace`, or `moments --action remove`). Fix by taking away or choosing differently, never by adding an effect. List what you removed in the hand-over.

## Rank and fix

Sort what you found:
- **Must fix:** a wrong or invented fact, text that can't be read (too small, too short, low contrast, under the 9:16 bands), a graphic on the face, two pictures fighting.
- **Should fix:** a templated run, a repeat of the voice, a graphic that fails the paste test, a picture that lands off its word.
- **Could improve:** a better shot exists in the person's footage, a list that could build, a calmer place for the text.

Fix every must and should before showing the cut. Done when each is fixed or has its reason.

## Hand over

Add to `editing-taste`'s report:
1. **The plan** as a short table: time, the words, the treatment, what's on screen.
2. **The look** and its reason.
3. **What you removed,** and the shots that would help that the person didn't have (with the time and what they'd show).
4. **Choices you made** that the person didn't ask for (the big moment, light or dark ground), named, so the next video can differ.

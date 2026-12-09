# Playbook: screen tutorial or demo

A screen recording or a demo carries the video; the person talks over it, and comes on camera for what needs a face. Rules cited as "Pace 2" and so on are in `editing-taste`; the person's preferences and words come first.

## Shape

- **Hook:** the result first (what the viewer will be able to do, shown working), then the promise, both within about 30 s. The first word within 0.3 s.
- **Steps in order,** each starting on a change (a new screen, a zoom, a short transition or a line naming the step).
- **The face** for judgements, recommendations, warnings and lines said straight to the viewer: one sentence of 2 to 6 s each. The screen for everything that's done.
- **Recap** of the steps, then end fast: within 0.7 s of the last word.

## Numbers

| | Default | Usual range |
|---|---|---|
| Quiet between sentences | 0.15 s | 0.12 to 0.18 s, none over 0.4 to 0.6 s |
| Clean-up | `--max-pause 0.35 --keep-pause 0.08` | max-pause 0.35 to 0.6 |
| Silence kept while the screen shows something happening | 4 to 8 s | 2 to 8 s |
| Quick zoom onto the part being talked about | 220%, in 0.5 s, held about 3 s | 200 to 250% |
| Slow push-in on a long read | 130% over 20 s | 130 to 140% over 15 to 25 s |
| Graphics | 2 to 5 a minute, held 2.5 to 6 s | |
| A typed instruction or prompt on screen | held until its sentence ends | 7 to 13 s |
| Transitions | none, or one 0.2 s kind at section starts | |
| Speaker on camera | the face lines only | 4% to 60% of the video |

## Steps

1. **Read.** `editing-preferences`, `skill --action list`, the brief, then the First pass in `editing-taste`. List each step of the task and the sentence that starts it. Done when every step has a start and you know which sentences are face lines.
2. **Ask once,** every open choice together (see Choices).
3. **The main video.** When the screen recording carries the voice, it's the main video and is cut by its words. When the voice is a camera take recorded at the same time, the camera take is the main video and the screen recording goes on V2 in pieces after the talk is cut: find the offset between the two once (a click or a page change against the words that name it), then for each step `place --media <screen> --track v2 --word <the step's first word> --from <that word's time minus the offset> --length <s>`. A screen recording placed whole drifts out of step as the talk is cut. Done when a sheet at each piece's start shows the screen matching the words.
4. **Clean up.** On a project not analysed yet: `transcribe`, then `clean --max-pause 0.35 --keep-pause 0.08`, then `faces`. Then `restore` the silences where the screen shows something happening (a result appearing, a page loading into the thing being taught), and cut the waiting with nothing to see: a wrong click, a spinner, a typo fixed (`cut --media --from --to --snap-to-shots`, per the agent guide's Cutting to the picture). Done when every silence over 1 s is either kept with something happening on screen or cut.
5. **Zooms.** From the first word of the sentence about a part of the screen, zoom onto it. For a placed recording: `transform --item <id> --key <t> --scale 100`, then `transform --item <id> --key <t + 0.5> --scale 220 --x <x> --y <y>`, hold about 3 s, then two keyframes back to 100. For the main video use `--at <s>` in place of `--item`. To keep a point at `px`, `py` percent across and down the screen in place while scaling to `s`%: `--x` is (50 - `px`) * (`s` - 100) / 100, and `--y` the same with `py`. Keyframes change evenly, so keep quick zooms short (0.3 to 0.6 s). For a long read, a slow push-in: `zoom --at <s> --kind push --amount 130` on the main video, or keyframes 15 to 25 s apart.
6. **The speaker.** Cut to the face for the face lines; `zoom --jump-cuts --amount 130` over the camera stretches. Where the screen and the speaker both matter for a while, `layout --kind split`. A small speaker box over a full-frame screen isn't possible yet: `layout --kind pip` does the reverse, the placed picture small over the speaker.
7. **Graphics.** A number as a `stat`, the hook's question or promise as a `title`, the name of each step as a short `title` (1 to 2 s) when the screen doesn't show it. A typed instruction or prompt the person dictates gets its own card with the exact text, corrected only where the speech slipped: a moment on the sentence (`moments --action add --words <ids> --kind graphic`), then `graphic --moment <id> --layout quote --main "<the text, up to 200 characters>" --small "<what it is>" --seconds <the sentence's length, up to 20>`. Explain with what changes on screen; a graphic adds 0 to 3 words of its own. Done when every graphic's `graphic-preview --item <id> --still` shows its words fitting and readable.
8. **Hook and recap.** Open on the result working, the promise said within 30 s. When the steps are counted in the hook, show the count as each step starts (`graphic --layout title --main "<step>" --small "2 of 4" --seconds 1.5`). Before the ending, a recap of the steps, one picture or title per step on its word.
9. **Ending.** Cut within 0.7 s of the last word. Optional: a 0.6 s fade starting as the last word ends (`transform --at <s> --key <t> --opacity 100`, then `--key <t + 0.6> --opacity 0`).
10. **Review** with the `review` part.

## Choices to ask

| Choice | Default |
|---|---|
| Where the voice is: in the screen recording, or a separate camera take | Read it from the clips; ask only when both exist |
| How much the speaker is on camera | The face lines only |
| Music under the talk | None |
| A transition at section starts | None; or one kind, 0.2 s, at every section start |
| Running captions | As the project is set (Captions 1) |

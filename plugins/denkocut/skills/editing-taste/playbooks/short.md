# Playbook: a short from a longer video

A 9:16 short of 30 to 60 s cut from a longer talk-led video. These numbers come from a single example, so every one is a starting point. Rules cited as "Pace 2" and so on are in `editing-taste`; the person's preferences and words come first.

## Shape

- **One idea** that stands on its own: a claim with its proof, a step with its result, a question with its answer.
- **The first line is the most specific one,** said within 0.3 s, with any qualifier said with it kept (a range, an "about", a condition).
- **Captions one word at a time,** under the chin.
- **The last word** ends at least 0.3 s before the end, on a line that lands.

## Numbers (starting points)

| | Default | Usual range |
|---|---|---|
| Length | 45 s | 30 to 60 s |
| First word | 0.3 s or less | |
| After the last word | 0.3 s or more, then the end | 0.3 to 0.7 s |
| Clean-up | as in the long video | |
| Caption size and place | one word, upper case, boxed, centred at mid-height | the box about 8% of the frame's height |

## Steps

1. **A version of its own:** `version --action new --name short`, so the long edit stays as it is. Done when `status` shows the new version as current.
2. **Candidates.** Read the transcript for two to four stretches of 30 to 60 s that stand alone. Pick the strongest and name the others in one line. Ask only when two are close, with your pick as the default; under `--auto-apply all`, build the pick and keep the runner-up as another version (`version --action new --from main --name short-2`).
3. **Cut to the stretch:** `cut --words <ids>` for everything before and after it, then tighten inside it (Pace 1, Cuts and framing 7). Done when `status` gives a planned length inside the range.
4. **Open on the most specific line.** Prefer a stretch that starts on it. When the best line comes later, suggest a preview of it at the start (`insert --at 0 --with-words <ids>`); it then plays twice, which suits a line of a few seconds. Keep every qualifier said with a number or a claim. Done when the first word plays within 0.3 s and no number lost its qualifier.
5. **Captions:** `captions --enabled true --style boxed --max-words 1 --lines 1 --case upper --position middle --size 150`.
6. **Framing.** A 9:16 export frames each shot on its face, and captions that would cover a face move. Check with `render --target 9x16` and a sheet of the first and last 2 s (`shots --from 0 --to 2 --sheet`, and the same for the end). Done when the face sits above the captions in every shot.
7. **Edges.** The first word within 0.3 s of the start; the last word ending 0.3 to 0.7 s before the end (`cut` the rest).
8. **Export:** `export --target 9x16`, or the platform's preset (`presets` lists them).
9. **Review** with the `review` part: the first word, the last word, qualifiers, captions under the chin.

## Choices to ask

| Choice | Default |
|---|---|
| Which stretch | The strongest candidate, the others named in one line |
| A preview of the best line at the start | Suggested when it comes later, in the person's own words as said |
| Music | None |

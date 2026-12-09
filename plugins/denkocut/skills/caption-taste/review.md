# Caption review

The check on the captions, after the last change to the words or the captions and before telling the person the cut is ready. It runs with `editing-taste`'s `review` part, on the same render (`render --target 9x16`, and `--target 16x9` when 16:9 runs captions; `check <the render's file> --project <folder>`). Rules cited as "step 5" and so on are in `caption-taste`'s SKILL.md. An item that doesn't apply to this video is marked so, with the reason.

## Measure

Read `timeline --target 9x16` (and `--target 16x9`) for the cues and `transcript --format words` for the words.

| Item | Passes when | Rule |
|---|---|---|
| Timing | `check`'s `caption_timing` passes | step 10, Targets |
| Notes | `check`'s `caption_notes` warning is gone, or each note left is one you chose to keep and can say why | steps 5 to 9 |
| Names, terms, numbers | every one in the cues matches the brief or the person's spelling; none hidden by a `caption-text` rewrite (the transcript still wrong underneath) | step 2 |
| Verbatim | every `edited` cue has the same words as its `words`, apart from line breaks and spelling | step 6 |
| Breaks | no cue splits a name, a number from its unit, or a command; at most a few end on a weak word; every `caption-break` you set still falls where you meant (the cue's `breaks`) | step 5 |
| Two-line balance | no line shorter than a third of the other; no one-word last line | step 5 |
| Length | 9:16: median 3 to 5 words, median time at least about 1 s; no cue under 0.6 s | Targets |
| Face | on 9:16, no caption over a face: `under-face` cues have a `y` under the face box, and a place set by hand (`place_vertical` above 0) ends below every piece's face box | step 7 |
| Emphasis | at most one marked phrase per caption, about three a minute, each a word or two the person would stress | step 9 |
| Case | as spoken, unless the person chose upper; never upper over a case-sensitive name | step 4 |
| One look | one style, one font, one emphasis colour, one highlight setting for the whole video | `styles` |
| 16:9 off | when 16:9 runs no captions, the SRT exists and the key phrases `editing-taste` asks for are on screen | step 3 |

## Look

`shots --target 9x16` (and `--target 16x9`) shows the finished frame, captions burned in, from a half-size preview it renders first when the edit changed. Plain `shots` shows the footage only.

- **The caption band at its busiest:** `shots --target <shape> --from <s> --to <s> --sheet` around the brightest and the busiest moments under the band (a window, a white wall, a patterned shirt, a screen full of text). With `shadow` over a bright or busy band, change to Calm or Boxed.
- **Every piece on 9:16:** a sheet across the video: each caption clear of the face, including zoomed shots.
- **Screen recordings:** at each moment the words name something on screen, the caption doesn't cover it (step 7).
- **Marked words and the brand font:** read at phone size; a colour or font that doesn't read goes back to the default.
- **The first caption after each long pause:** the speaker is already talking.

## Tell the person

In the editor's one message: the look and why (brand kit, the video's kind, or a default kept), the words-per-caption and place, the words you marked and the breaks you set, the names and terms you fixed with `word-text`, and anything you couldn't fix (a bad break left, a screen element under the band). Ask them to read the captions once on a phone at full speed.

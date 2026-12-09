# Review the colour before showing it

The check on the grade, after the last colour change and before telling the person the cut is ready. It runs with `editing-taste`'s `review` part. Rules cited as "stage 4" and so on are in `color-taste`'s SKILL.md.

## Measure

For each camera clip, and for each screen recording and product clip, measure a frame with the face large (or the thing shown): `scopes --media <m> --time <s>`, plus `--graded false` on the same frame where noted. Then `match --to <hero> --dry-run` once for every take's `measured`.

| Check | Passes when | Kind |
|---|---|---|
| Crushed shadows | `clipped.shadows_pct` ≤ 1, and no channel piled at the bottom of the parade (unless a look asked for black) | check |
| Clipped highlights | `clipped.highlights_pct` ≤ 0.5 outside speculars and windows, and nothing clipped after the look that wasn't clipped as shot | check |
| Flat top (log, or any clip darkened) | bright areas graded have a spread like as shot, and the waveform has no horizontal line at its top | check |
| Wrong colour space | graded against as shot: no jump in `shadows_pct`, no highlights jumping to the top, no new warm cast | check |
| The person's LUT | against the frame before it: no clipping jump, the floor didn't fall to 0 | check |
| Takes agree | `match --dry-run`'s `gaps` against the hero: `luma` (from the face) within 3, `skin_deg` within 3, `warm` and `green` within 3; the frame's `luma_mean` alone can hide a face gap | check |
| What `match` cost | against each take as shot: strongly coloured objects (brand, product, clothing) kept their colour, `luma.min` no higher than the hero's, nothing newly clipped | check |
| Face level | `face.luma_p50` 50 to 70 (40 to 52 for Low key; darker skin about 40 to 55) | band |
| Neutral | a white shirt, paper or screen white within 2 points across the parade (a painted wall: about 5) | band |
| Skin | `skin.off_line_deg` within about ±10, from the face | band |
| The look | on every clip: mean moved under 2, skin under 2°, `saturation` up under 15%, no new clipping | band |
| Tiny values | no `grade` value that moves nothing (`--exposure 0.05`, `--temperature 1`); a stage that needed nothing was left at 0 | check |
| Effects | no `--vignette`, `--sharpen` or `--grain` the person didn't ask for | check |
| Ungraded camera clips | no camera clip left ungraded while others were graded (`timeline`'s `graded` per piece), unless left as shot on purpose and named in the hand-over | check |
| Screens and graphics | screen recordings and DenkoCut's graphics have no grade (`timeline` shows `graded` false for them) | check |

A check that fails is fixed, or named in the hand-over with its reason. A band that fails is fixed unless the person chose otherwise.

## Look

Numbers can't tell whether the picture is right. Open these, after `render --target 16x9` (and `9x16` for a short):

1. **A sheet across each cut between cameras or takes:** `shots --from <cut - 1> --to <cut + 1> --sheet`. The same person looks the same on both sides: skin, brightness, the wall behind.
2. **One still per camera, the face large.** Skin looks like skin: not grey, green, orange or pink. Dark hair and clothes keep their detail. Nothing behind the person (a window, a lamp, a coloured wall) is brighter or more colourful than the face unless it was as shot.
3. **Every screen recording:** whites white, text crisp, colours as the app draws them.
4. **Every brand colour on screen** (logo, product, graphic): next to its value in `brand-kit`, the same colour.
5. **The vectorscope PNG of the hero:** the trace spreads over several hues; one long spoke means the colour has collapsed to one hue (report it if a look was asked for, fix it if not).

## Hand over

In the message to the person, one line each:
- what changed on which clips (colour space, exposure, balance, skin, match), with the main values;
- the look and its strength, and that it was the default or their choice;
- what stayed as shot on purpose (screens, graphics, a window behind them);
- what can't be fixed (clipped highlights, noise, a white balance baked in) and what would fix it next time (lower exposure when filming, a light on the face);
- each band you left outside its default at their request.

When a note from the person would apply to every video ("always a little warmer"), offer to add it to their editing preferences.

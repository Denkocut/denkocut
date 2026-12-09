---
name: color-taste
description: Colour taste for videos led by a person talking, graded with denkocut: setting how each clip was recorded, exposure, white balance, skin, matching takes and cameras, a light look, and keeping screens and brand colours true, with target numbers and what to measure. Use before any grade, match, LUT or look, and when reviewing a cut's colour.
license: Apache-2.0
---

# Colour taste

How to correct and grade footage of a person talking so they look like themselves on a good day, the same in every take, with screens and brand colours untouched. Every number is a default with its usual band; the person's words and editing preferences win. Every command is a `denkocut` command; the examples leave out the project folder and `--json`, and the `denkocut` skill has every input. This skill has two more parts, read with `skill --action show --name color-taste --part <part>`: `looks` (the looks, as `grade` values) and `review` (the check before showing the cut).

## Who decides

1. What the person asks for on this video.
2. Their editing preferences (`editing-preferences`), brand kit (`brand-kit`) and their own skills.
3. This skill.

A look is the person's choice. Correction is not: every clip gets it.

## Words used here

- **Correction:** making the picture right: exposure, white balance, matching. **Look:** a creative change on top, the same on every clip.
- **Exposure:** overall brightness, in stops (`--exposure 1` doubles the light). **Contrast:** how far apart darks and brights are; `--contrast` pivots on middle grey, so grey stays put, and eases off at both ends, so black and white stay where they are.
- **Middle grey:** the level a mid-grey card lands at, about 41 on DenkoCut's 0 to 100 scale.
- **White balance:** `--temperature` (warm–cool) and `--tint` (green–magenta). **Neutral:** something that should have no colour: a white wall, a grey shirt, a screen's white.
- **Log:** a flat, grey-looking recording from a camera, which needs its colour space set to look normal. **Rec. 709:** the normal video picture; webcams, most phones and screen recordings. **HDR:** a phone's high-range recording (`hlg` or `pq`), tone-mapped to normal video.
- **Clipped / crushed:** detail lost to pure white / pure black. **Flat top:** a bright area that clipped and was then darkened, so it reads as a flat grey band with no texture.
- **Waveform, parade, vectorscope:** the `scopes` pictures. The waveform's left-to-right is the picture's left-to-right, height is brightness; the parade is the same for red, green and blue, side by side; the vectorscope shows hue as an angle and saturation as distance from the centre.
- **Skin line:** the angle on the vectorscope where skin of every complexion sits. `stats.skin.off_line_deg` is skin's distance from it: positive is yellower, negative redder.
- **Hero take:** the take or camera every other is matched to.
- **Check** versus **band:** a check is a broken picture (clipping, a crushed channel, takes that don't match) and is always fixed or reported; a band is a default the person can override.

## Measuring when you can't see

`scopes --media <m> --time <s>` measures one frame (`--graded false`: as shot). Run `faces` first: then skin and `stats.face` come from inside the face, and a dark room, a bright window or warm wood can't move them. Without a face, `stats` cover the **whole frame**. So:
- **The face's level:** `stats.face.luma_p50` (and `luma_p90` for its brightest part). Measure frames where the face is large.
- **A neutral:** `stats.neutral_balance` gives the balance of near-neutral pixels in the shadows, midtones and highlights. To check one object (a white shirt, paper, a screen's white), read the parade PNG in its columns: the three traces at the same height means neutral. Walls are often slightly coloured on purpose.
- **Skin:** `stats.skin.off_line_deg` and its middle half (`p25_deg` to `p75_deg`); check `skin.from` is `face`. Compare take with take and before with after, and confirm on a still.
- **Clipping you can't see in the totals:** `clipped.channels` (one channel crushed or blown) and `clipped.flat_top_pct` (a blown area darkened).
- **Per-take numbers in one read:** `match --to <hero> --dry-run` gives each take's `measured` (`luma_mean`, `face_luma`, `rgb_balance`, `neutral_balance`, `contrast`, `skin_line_deg`) on 3 frames and the `gaps` left after its values, and changes nothing.
- **Look at it:** `shots --from <s> --to <s + 1> --sheet` shows graded frames. Open one for each camera after every stage.

## How to work

Run the same stages on every clip, in this order. At each stage, change a value only when the measure is outside its band; otherwise leave it and say "checked, no change". Stop when every stage has been checked once.

1. **Read and measure.** `editing-preferences`, `brand-kit`, `status`, `timeline`; run `faces` if `timeline` shows no `face`. For every video clip, sort it by kind (Footage below) and measure it as shot at a frame with the face large. Done when every clip has a kind, a first `scopes` reading and a sheet you've opened.
2. **Ask once,** in the editor's one message (`editing-taste` How to work 4): the look (default: Light, see Choices), the hero camera when there are several, and which camera shot any clip that reads as log. Under `--auto-apply all`, take the defaults and say which.
3. **Set the colour space** per clip: `grade --media <m> --color-space <rec709|slog3|vlog|clog3|logc3|flog|hlg|pq>`. `rec709` unless you have evidence (Footage); HDR files (`probe` shows `color_transfer` `arib-std-b67` or `smpte2084`) are tone-mapped without it. For a camera's log, use its `--color-space`; when the person wants the maker's LUT, `--lut <file.cube> --lut-input camera` with the `--color-space` set too. A creative LUT the person brings: `--lut <file.cube>` (Choices). Done when each clip, measured graded, shows none of the wrong-space signs: `shadows_pct` up several points against as shot, highlights jumping to the top, a warm cast that wasn't there.
4. **Exposure and contrast, for the face.** `--exposure` until `face.luma_p50` sits in its band (Targets), never the frame mean (contrast moves the mean of a dark frame). Exposure works on the footage's light before anything rolls off, so bringing a bright log clip down recovers its highlights, and raising one eases into white rather than clipping. With no white in frame, the brightest skin (forehead, cheek) is the ceiling: about 80; a dark room stays dark rather than lifted to look like a bright one. Then `--contrast` only if the picture is flat or harsh next to the other takes. Use `--whites`/`--blacks` for the ends. Highlights matter more than shadows: when a window or lamp clips that didn't clip as shot (`--graded false`), lower `--whites` or `--highlights` while the face drops by 1 point or less. A flat top that's already in the file (`flat_top_pct` high as shot) can't come back: leave it and tell the person. Done when the face, floor and ceiling are in band and nothing new clips or crushes.
5. **Balance.** `--temperature` and `--tint` only, in steps of 2 to 5, re-measuring each time, until `neutral_balance.midtones` (or a neutral you picked) is neutral. When only the shadows or only the highlights carry a cast, that band's wheel fixes it, a small step. With no neutral in frame, balance for the face: skin in band, not grey, not orange. Colours that are real (wood, clothing, plants, sky) stay. Done when a true neutral is within 2 points across R, G, B, or within about 5 when the only reference is a painted wall and the face reads right.
6. **Skin.** Leave it when it sits in band and agrees with the other takes. When it's off, or the person says it looks wrong: `--skin 0,0,<hue>` turns skin alone (negative redder, positive yellower; ±2 to ±6), `--skin <stops>,0,0` brightens or darkens skin alone (up to about +0.3 for a face a little under its band), then back off by a third. Done when skin is in band and a still looks like a person, not a filter.
7. **Match takes.** Correct the hero alone first (stages 3 to 6), then `match --to <hero> --dry-run`, check each take's `gaps` (face level, warm, green and skin left over; `luma_from` should say `face`), and run it. `match` judges by the face and near-neutral pixels and leaves saturation alone; fix a remaining face gap with `--exposure` on that take. And check what the match cost, against the take as shot: the floor lifted (`luma.min` and the parade's bottom above the hero's: `--blacks` down), or something newly clipped. When a take is filled by a strong colour (a red shirt, a green wall), check its skin and a neutral on a sheet and fix small differences with `--tint`/`--temperature`. Done when every take is within the matching bands of the hero.
8. **The look,** last, as the `looks` part says: the same values on every camera clip (`grade --media <m>` for each, or `--track v1` when the main video holds only camera footage). Build looks from curves, or a built-in `--look` with `--look-strength`; both run after your corrections. Then measure every clip again: if any clip moved further from right (more clipping, face level moved over 2, skin moved over 2°, colour up over 15%), lower the look for every clip, not just that one. Contrast curves can bring back clipping your correction removed: re-check highlights first. Done when every clip passes.
9. **Screens, graphics and brand colours.** Screen recordings stay as shot: no look, no saturation, no balance; grade camera clips by `--media` so a screen in the main video isn't caught by a track-wide grade. Leave DenkoCut's graphics ungraded. Where a brand colour appears in footage (a logo, a product), compare it on a still with `brand-kit`; a look or saturation change that shifted it is undone on that clip. Done when every screen, graphic and brand colour is as shot or as designed.
10. **Second pass** with the `review` part, on a render. Fix what fails before showing anything.

## Targets

| Measure | Band | How to read it |
|---|---|---|
| Face level | 50 to 70 (low-key look: 40 to 52); darker skin sits lower in it, about 40 to 55, and is never lifted to a lighter face's level | `face.luma_p50` |
| Crushed shadows | `clipped.shadows_pct` ≤ 1, and each channel's `low_pct` ≤ 1 | `clipped`, parade PNG |
| Clipped highlights | `clipped.highlights_pct` ≤ 0.5 outside speculars and a window, each channel's `high_pct` likewise, nothing clipped that wasn't as shot; `flat_top_pct` no higher than as shot | `clipped`, waveform PNG |
| Brightest skin, with no white in frame | about 80 | `face.luma_p90` |
| A known white (shirt, paper) | 75 to 90, not touching the top | waveform in its columns |
| Neutral | R, G, B within 2 points (about 5 when it's a painted wall) | `neutral_balance`, parade in its columns |
| Skin | `skin.off_line_deg` within about ±10, and within 3° of the hero | `stats.skin`, a still |
| Takes against the hero | face level within 3, skin within 3°, `warm` and `green` within 3; floor no higher, nothing newly clipped, real colours kept | `match --dry-run`'s `gaps`, a sheet |
| A look | mean moves under 2 per clip; skin under 2°; `saturation` up under 15%; no new clipping | before and after on every clip |

These numbers prove correction is done; they can't prove a look is good. Once the person approves a grade, bands don't reopen it; report a check that fails, once.

## Footage

| Kind | How to tell | What it needs |
|---|---|---|
| Webcam | Rec. 709, small sensor, often noisy, drifting auto white balance | Gentle: `--exposure` up to about +0.7, small `--shadows`; little contrast; `--denoise 20` to `35` when it's dim and grainy. Measure early, middle and late in long takes; when the balance drifts, `split` the take where it changes and balance each part |
| Phone, normal | Rec. 709, already contrasty and saturated | Correct only what's off; trim `--saturation` rather than add |
| Phone, HDR | `probe` shows `color_transfer` `arib-std-b67` (HLG) or `smpte2084` (PQ) | Tone-mapped on its own; correct as usual. An HDR file with its tags stripped looks flat and dim with a bright sky still detailed: ask, then `--color-space hlg` (most phones) or `pq` |
| Camera, log | as shot: darkest point about 5 or more, brightest under about 70, little colour (channels within about 4) | Ask which camera, set its `--color-space`, measure graded, never the log frame. Watch bright windows for flat tops |
| Camera, flat profile (not log) | Rec. 709 whose brightest area sits in the low 70s, low colour | Bring the whites to 75 to 90, `--contrast` modestly, `--saturation` about +10 |
| Screen recording | the person's screen | Nothing. As shot |
| Podcast or interview, 2 or 3 cameras | several cameras, one room | Hero first, then `match`; compare each person's face level and skin on every camera that shows them, on a sheet |
| Product clips and stills | the person's own | Correct to sit with the speaker; product and UI colours stay true; stills from many sources can be calmed together (`--saturation -40`, `editing-taste` Look 3) |

**Mixed light** (a window one side, a lamp the other): balance for the face, not the room; a little warm and cool across the face reads natural. **A bright window or lamp behind the person:** expose for the face; to quiet the window, `--background-exposure` negative (about -0.3 to -0.7) darkens everything around the face and leaves it; check `face.luma_p50` stays put and that the edge of the oval doesn't show on a still. Without a face from `faces`, `--highlights` negative only while the face drops by 1 point or less, else offer it as a choice. **A face a little under its band while the room is right:** `--face-exposure` (about +0.2 to +0.4) lifts the face alone, inside a soft oval that follows each piece's face; `--skin <stops>,0,0` lifts skin's colours wherever they are (wood, a warm wall too). Re-measure, and check a still.

## Rules that hold everywhere

- **Every flag interacts with the fixed order.** `grade` runs: noise reduction, colour space (or a camera LUT) with exposure and white balance in its light, contrast and the tonal sliders, saturation and vibrance, wheels, curves, HSL, a creative LUT, the built-in look, skin protection and `--skin`, density, fade, intensity. So `--saturation -100` undoes a `--temperature` push. `--hsl` picks its ranges by the colours as shot, so white balance doesn't move a colour into another range.
- **Exposure for brightness, contrast for spread.** Never set brightness with wheel brightness or curves.
- **One change, then measure.** Read `scopes` after every `grade`; predict nothing from flags alone.
- **Saturation keeps brightness,** so a strong red or orange glows when it rises: add `--density 20` to `40` (strong colours darker, as film does) or a small negative luminance on that range (`--hsl reds:0,0,-8`).
- **Contrast adds saturation.** After a contrast or curve change, compare `saturation` before and after; trim `--saturation` when it rose over 15%.
- **A strong look is the person's right.** When asked, apply it, then say in one line what it cost ("the warm push leaves most of the colour one hue and crushes the blue in the shadows"). Don't refuse and don't quietly soften it.
- **Effects only when asked:** `--vignette`, `--sharpen`, `--grain`, `--clarity` (agent guide, Grading from numbers). `--denoise` is correction, for noisy footage.
- **Name what you can't fix:** clipped highlights, noise, a wrong white balance baked into a phone clip. One line each in the hand-over.

## Choices

The person's preferences settle these. When they don't, use the default and name it in the change's `--reason` ("Default: Light look").

| Choice | Default |
|---|---|
| The look (Ask) | Light: a gentle contrast curve, no colour push (`looks` part) |
| Look strength | About half of what reads as obvious |
| Correct first or look first | Correct and match first, the look last. A creative LUT and a built-in look run after your corrections whenever they're set |
| Hero camera (Ask when several) | The best-lit camera, or the main speaker's |
| Skin | As corrected; nudged only when off or asked |
| A bright window behind the person | Left as shot; darkened only within the face limit |
| Screen recordings | As shot |
| The person's own LUT | Used when they ask, through `--lut`; a camera maker's LUT with `--lut-input camera`. If clipping jumps or the floor falls to 0 against the frame before it, it expects another input: try the other `--lut-input`, then tell them |

## Before showing it

Work through the `review` part. Done when every item is checked or marked as not applying, and your message says what you changed per clip, what you left as shot on purpose, and which choices were defaults.

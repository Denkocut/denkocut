# Looks

A look is a creative change on top of correction, the same on every camera clip. Correct and match first (SKILL.md stages 3 to 7), then add the look last, in one change over every camera clip: `grade --media m1 --media m2 --media m3 <the look's values> --reason "Look: Light"`. Screen recordings and graphics never get one.

## How every look here is built

- **From curves,** which run after your corrections, so every take enters the look already matched. Each curve passes through middle grey (`41/41`), so the look doesn't change exposure.
- **A soft toe and shoulder:** black lifted a little, white lowered a little, so the look adds no clipping or crushing.
- **Colour pushes stay off the face:** cool only below 30, warm only above 80; a face at 50 to 70 stays as corrected. `--skin-protect true` also keeps skin out of every colour change (colour curves, wheels' colour, a built-in look's or a LUT's colour), but not the luma curve, which is the look's contrast.
- **Strength:** to make a curve look lighter, move each point's output halfway back to its input (`0/2` becomes `0/1`). A built-in look has `--look-strength` (0 to 100). `--intensity` also fades your corrections, so leave it at 100.
- **A curve given replaces that channel's curve;** `--curve red:` clears one.

## The looks

| Look | When it suits | `grade` values |
|---|---|---|
| **None** | Screen-led videos; the person wants the footage as shot | nothing beyond correction |
| **Light** (the default) | Every kind: developer and founder videos, B2B explainers, product demos, talk clips | `--curve luma:0/2,12/10,41/41,80/83,100/97 --saturation -5` |
| **Warm studio** | Podcasts, founder stories, a home office that should feel welcoming | Light, plus `--curve red:41/41,80/80,95/97` |
| **Cool tech** | Developer content, when asked for a cooler feel | Light, plus `--curve blue:8/11,25/25,41/41` |
| **Cinematic** | Customer stories, launch films, only when asked | `--curve luma:0/2,12/9,41/41,80/84,100/97 --curve blue:10/12,30/30,41/41 --curve green:10/11,30/30,41/41 --curve red:41/41,80/80,95/98 --saturation -8` |
| **Low key** | A moody interview or a story told in a dark room, only when asked | No fixed values: `--exposure` down and `--blacks` down until the face reads 40 to 52, `--highlights` down until the brightest lamp is under 95; nothing clipped; skin within 3° of its corrected reading |
| **Muted** (built-in) | A faded, low-colour style, only when asked | `--look muted`; skin loses about 40% of its colour, so check a still |
| **Punchy** (built-in) | A loud short or a launch, only when asked | `--look punchy`; more contrast (black and white stay put) and much more colour, skin included: add `--saturation -10` or `--skin-protect true` if skin looks orange |
| **Film** (built-in) | When the person names it | `--look film`: cool shadows and warm highlights with no neutral middle, so measure skin before and after |

**A vignette** is an effect, added only when the person asks for darker edges. When asked, keep it unnoticeable: about `--vignette 15,60,50`, then check the face's level didn't move and the corners came down about 5 to 8 points, not more.

The built-in `warm` and `cool` turn the midtones only (white and black stay neutral), so faces move with them: check skin after. Use `--temperature` as a correction for a cold or warm room; for a warmer or cooler feel, Warm studio and Cool tech keep their push off the face.

A built-in look (`--look`) and the person's own creative LUT run after your corrections, like curves: correct first, then add them.

## Done when

Measured on a frame of every camera clip, before and after the look:
- `luma.mean` moved by less than 2; the face's level stayed in band.
- `clipped.highlights_pct` first, then `shadows_pct`: no higher than before (a contrast curve can re-clip a window the correction saved), and no single channel newly piled at the bottom of the parade.
- `skin.off_line_deg` moved under 2° (Low key: 3°); `saturation.mean` up under 15%.
- For Warm studio, Cool tech and Cinematic: the push shows where it should (warm in the brightest areas, cool in the darkest) and a neutral wall at face level stays within 2 points.
- A still of each camera looks like the same person, on a good day.

When a clip fails, lower the look's strength for every clip, not just that one. When a repeated fix is needed on most clips under the look (every face a little yellow), change the look, not each clip.

## Asked for something stronger

Apply it, measure it, and report the cost in one line: clipping or crushing in a channel, colour collapsing towards one hue (the vectorscope's trace becomes one long spoke), skin off the line, brand colours shifted. Offer the lighter version once. The person decides.

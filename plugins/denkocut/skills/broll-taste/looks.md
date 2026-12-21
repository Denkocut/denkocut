# Looks

The graphics style (`graphics-style`) is the look every graphic in a video is drawn in: its type, its colours by role (the ink for text, one accent, the surface behind the text), its corners, how it moves and the ground that fills the frame behind full-frame graphics. One look a video makes the graphics a set; varying the layout and the component by what each line holds keeps the set from becoming a template.

## Choose it

1. **The person's brand comes first.** When `brand-kit` shows a kit, `graphics-style --style brand`. Its display font goes on titles, numbers and names; when the kit has two near-identical fonts, the look uses one family and gets its contrast from weight and size.
2. **Otherwise make a look for this video:** `graphics-style --style video --type <type> --motion <motion> --reason "<why>"`. Its colours start as the video's own (a surface tinted like its shadows, a near-white ink, and an accent that stands out from its colour cast), so the graphics belong to the footage. Change one part at a time (`--accent "#rrggbb"`, `--ink`, `--surface`); give a part as `video` to take the video's own again.
3. **Write three words for the video's feel** from the brief, the person's audience, what the transcript says and how it's said (pace, warmth, jokes), and the picture: a `shots --sheet` of the opening and the middle shows the light, the setting and how much moves (for example "precise, calm, technical" or "warm, personal, confident"). Then pick each part from them:

   | Part | Choose | When the video is |
   |---|---|---|
   | `--type sans` | a crisp sans | a docs walkthrough, a product demo, a launch, B2B explainers: the safe default |
   | `--type serif` | a serif for titles, numbers and quotes over a sans | a founder's story, a customer story, an essay, a talk: warm, considered, quoted |
   | `--type bold` | a heavy sans | a launch, a short, an announcement: loud, quick |
   | `--type mono` | a monospace for titles and numbers | a video whose titles are themselves code: commands, APIs, versions, changelogs |
   | `--motion smooth` | even and quick | most explainers, tutorials and business videos |
   | `--motion calm` | slow, settling softly | stories, interviews, reflective or premium videos |
   | `--motion snappy` | fast, a little overshoot | launches, shorts, energetic and playful videos |
   | `--ground gradient` | soft fields of the accent drifting slowly, with grain | launches, product videos, most explainers: the default |
   | `--ground contour` | thin lines as on a map, slowly shifting | technical, data and engineering videos, on a light look |
   | `--ground paper` | a still, faint mottle | stories, essays, calm or premium videos |
   | `--ground rays` | light from above the frame, slowly turning | a launch or a reveal, on a dark look |
   | `--ground flat` | the surface alone | a brand that is flat, or graphics that are mostly screenshots |

   Money, security, health and anything about trust take `smooth` or `calm`: an overshoot reads as a toy there.
4. **The built-in looks** are ready-made combinations: `editorial` (serif, calm, gold on warm black paper), `punchy` (heavy sans, snappy, yellow on near-black with a gradient), `clean` (crisp sans, smooth, blue on white with contour lines). The brand look takes clean's contour lines in the brand's colours. `--ground` changes the ground of any of them and keeps the rest (`--style brand --ground gradient`). Use one when it fits the three words as it stands.
5. **Say the visible reason** in the change's `--reason` and in your first message: the quality you chose and the video it serves ("a crisp sans, smooth, the footage's own teal: a docs walkthrough for developers"). "Clean and modern" or "neutral" names nothing.

Done when one look is applied before the first graphic, and its reason names the video.

## Colour

- **One accent, for the answer.** The accent marks the number, the rule under a title, the highlighted word: small things that carry the point. Large areas are the surface or the ink.
- **Contrast from lightness.** The ink and the surface differ strongly in lightness; a dark surface takes a light, moderately saturated accent, a light surface a deeper one.
- **From the brand or the footage.** A colour you choose by hand comes from the brand kit or from the video's own frames, never picked because it looks "tasteful".
- **Light or dark ground** follows the brand, then the video's own colours. A subject that lives on a dark screen (a terminal, code, a night sky) suits a dark ground; a bright office or a white product UI often suits a light one (`clean`, or `--surface "#ffffff"` with a dark ink).

## Keep the look's character

A look's identity is its type pairing, its accent and its motion. Keep all three in every graphic of the video; vary the layout, the component, the size of the moment and what's under it. When graphics start to look alike, change what they show (`broll-taste` Showing), not the look.

## The banned list

These read as generic, machine-made graphics in any look. Choose a look and colours that have none of them, and keep them out of what you ask for:
- neon colours on black, cyan on near-black, purple-to-blue gradients;
- glows and light sources that come from nowhere (the `rays` ground is light from above the frame: one look's ground, not an effect on a graphic);
- frosted glass where nothing is layered behind it;
- gradient text, and several effects stacked on one plate (blur, glow, border, shadow and grain together);
- a different look, font or accent on one graphic;
- grain or texture that makes the letters read worse (`--blend grain` only on footage with visible grain of its own, and check the still);
- a monospace or a terminal frame around text that isn't code.

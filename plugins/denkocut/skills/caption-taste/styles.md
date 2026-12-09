# Caption styles

The looks for captions in videos led by a person talking, as `captions` values. Pick one per video at step 4 of `caption-taste`; the brand kit's `caption_style` comes first. Every look is white text on a dark edge or box, as spoken, on the word, with no motion: what changes is the edge, the size and the energy. Size, place and words per caption follow `caption-taste` step 5 and 7 unless the look says otherwise.

## The looks

| Look | `captions` values | Suits | Keep in mind |
|---|---|---|---|
| **Calm** (default) | `--style outline --case spoken` | Most talking heads in both shapes: launches, explainers, customer stories, talk clips, podcast clips | Bold, a thin dark outline and a soft shadow: reads on light walls and dark shirts alike |
| **Soft** | `--style shadow --case spoken` | Long 16:9 talks, courses and interviews; calm, even backgrounds | Bold with a wide soft shadow and no outline: check a finished still at the brightest background (window, white wall); switch to Calm or Boxed when the words sit on bright or busy picture |
| **Boxed** | `--style boxed` (box `#000000a6`, text `#ffffff`) | Screen recordings, docs walkthroughs, busy or bright backgrounds, any shape | Reads over anything. For the brand: `--box-color` the brand's dark colour with `a6` added (65% opaque) and `--box-text-color "#ffffff"`; keep the text at least as light against the box as white on 65% black |
| **Punchy short** | `--style highlight --case upper --max-words 3 --lines 1 --highlight-color yellow` | 9:16 teasers and launch shorts, when the person asks for energy | Only with short captions and no case-sensitive names in them. Still verbatim |
| **Highlight** | `--style highlight --highlight-color yellow` (or `white`, which greys the other words) | 9:16 shorts with a fast speaker, when chosen | The Calm look; the whole caption shows at once and only the colour moves, so the line stays still. Off on 16:9 |
| **Key words** | `--style keywords` | Explainers, launches and product videos full of numbers and names, when the person wants words to stand out without marking each one | The Calm look; picks a number (with its unit) or a name in a caption, about three a minute, in the emphasis colour. Read the picks (cue `emphasis`): take a wrong one away with `emphasis --words <id> --off`, add the right one with `emphasis --words` |

Older projects and brand kits may name `bold`, `clean` or `minimal`: they read as `outline` and `shadow`. `--highlight-word true` lights the spoken word on another style too; prefer the Highlight style.

## Lettering

- **Font:** the brand kit's font when it has one (`--font brand`); else the default sans. A display or script font is hard to read at caption size: when the kit's font is one, keep the default and tell the person.
- **Text** stays white: the brand's colour goes on the box (Boxed), the marked words or the highlight, never on every word.
- **Marked words** (`emphasis`): the brand kit's first colour, else yellow; `--emphasis-color` for another. It must stand out from white and read on the picture: a pale or very dark brand colour won't, so pick yellow, green or cyan instead.
- **Highlight colour:** yellow by default; the closest of `yellow`, `white`, `green` or `cyan` to the brand's accent when the brand kit has one, and not the marked words' colour.
- **No colour per caption or per speaker:** one look for the whole video.

## Changing the look on an existing video

When the person asks for another look, change only what the look's row lists: keep their words per caption, place, size and marked words unless they asked about those too. Say which look you set and what it changed (`--reason "Boxed: the walkthrough is mostly screen recording"`). When they like it, offer to keep it for their next videos: `brand-kit --caption-style <style>`.

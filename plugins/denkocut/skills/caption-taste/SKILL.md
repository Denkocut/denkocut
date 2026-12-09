---
name: caption-taste
description: Caption taste for videos led by a person talking, edited with denkocut: getting the words right, where captions break, how many words, timing, the style, case, size and place for 16:9 and 9:16, emphasis, the spoken-word highlight, and keeping captions off faces and screens, with default numbers. Use before turning captions on or changing them, and when reviewing a cut's captions.
license: Apache-2.0
---

# Caption taste

How to set captions so a viewer reads what the person says without effort: the right words, one phrase at a time, on the word, clear of the face and the screen, in one calm look. `editing-taste` decides whether a video runs captions (its Captions section); this skill decides how they read and look, and both apply. Every number is a default with its usual band; the person's words and editing preferences win. Every command is a `denkocut` command; the examples leave out the project folder and `--json`. This skill has two more parts, read with `skill --action show --name caption-taste --part <part>`: `styles` (the caption looks, as `captions` values) and `review` (the check before showing the cut).

## Who decides

1. What the person asks for on this video.
2. Their editing preferences (`editing-preferences`), brand kit (`brand-kit`: its `caption_style`) and their own skills.
3. `editing-taste`, for whether to caption and for key phrases on screen.
4. This skill.

## Words used here

- **Caption:** one block of text on screen (a cue in `timeline`'s `captions.cues`, with its `id`, `start`, `end`, `text`, `words`, and `emphasis`, `breaks`, `y` or `under_graphic` when they apply). **Line:** one row of it.
- **Phrase:** a group of words read as one thought: a clause, a name, a number with its unit, a command. A caption is one phrase, or two short ones.
- **Weak word:** a short word that leans on the next one: a, an, the, of, to, in, on, at, for, with, from, and, or, but, is, are, my, our, your. A caption that ends on one reads cut off.
- **Verbatim:** the caption's words are the words spoken, apart from spelling fixes and line breaks.
- **Spoken-word highlight:** the word being said is coloured inside a caption already on screen (`--style highlight`).
- **Emphasis:** words marked with `emphasis` show in one colour for the whole video (`--emphasis-color`, else the brand kit's first colour, else yellow).
- **Face box:** `timeline`'s `face` for a piece: `x`, `y`, `w`, `h` as fractions of its picture from the top left, so `y + h` is the chin's height as a fraction of the frame.

## How to work

1. **Read.** `editing-preferences`, `brand-kit`, `status` (`horizontal_captions_saved`), `timeline` (`captions_settings`, the cues, each piece's `face`; `--target 9x16` for the vertical cues). Run `faces` if no piece has a `face`. Sort the video: talking head, screen recording with a voice, two or more people, or a mix. Done when you know the shapes you deliver, the video's kind, and who chose the current caption settings.
2. **Words first.** Before transcribing, pass the brief's product names, people, API and command names with `transcription --terms "Name, Term"`. After, read `transcript` for every name, term, number and unit, and fix each misheard one with `word-text --word <id> --text "<spelling>"`: the fix stays with the word through re-transcribing and every later edit. Spelling goes through `word-text`, always. Done when every name, term and number in the transcript matches the brief or the person's spelling.
3. **Whether, per shape.** Follow `editing-taste` Captions 1: 9:16 always runs captions; 16:9 follows the person's saved answer. With 16:9 captions off, the SRT still carries every word and `editing-taste`'s key phrases go on screen. Done when `captions_settings.enabled` and `horizontal` match that.
4. **Style.** Start from the brand kit's `caption_style` when it has one, and `--font brand` when the kit has a font. Otherwise pick from `styles` for this video (default: `outline`, as spoken, no highlight). One look for the whole video; keep it for the person's next video too. Done when the style, case, font and highlight are set with a `--reason` that names where they came from.
5. **Phrases and length.** Keep `--max-words 4` (9:16 shows 4, 16:9 twice that). Use `--max-words 3` only for a fast, punchy short the person asked for; 5 when a 9:16 talk has long, careful sentences. On 9:16 keep `--lines 0`; set `--lines 1` when the face or a screen fills the middle and the captions must stay one short row. Captions break at sentence ends, pauses over 0.5 s, and a comma, colon or semicolon once they hold two words; a full caption gives back words rather than end on a weak word, a number or between two capitalised words. Read every cue's last word all the same (Targets):
   - a caption that still splits a phrase, a name, a number from its unit or a command: `caption-break --after <word>` ends it where the phrase ends; `caption-break --join <cue id> --target <shape>` keeps it with the next caption (up to twice the usual length). Both stay with the words through later edits; `--clear <word>` takes one away;
   - a two-line caption whose break falls badly: `caption-text --cue <id> --text "<same words, \n at the phrase>" --target <9x16|16x9>`, same words in the same order.
   Done when no cue splits a name, number or command, and at most a few end on a weak word.
6. **Verbatim.** Leave caption text as spoken. Use `caption-text` only for a line break or a change the person asked for, and keep the word count when the highlight is on (a caption with a different count loses its highlight and its marked words). Jokes, labels and asides go in a `graphic`, never in a caption. Done when every `edited` cue in `timeline` has the same words as its `words`, apart from line breaks and spelling.
7. **Size and place.** Keep `--size 100` (Targets); larger only for a hook-heavy short. Place by shape:
   - **9:16 talking head:** `--position under-face`, the default: each caption sits a little under the face (its `y`, between 50 and 65% down), at the bottom band where there's no face, and moves off a face it would cover. Leave `--place-vertical` at 0: a placed caption isn't moved off faces.
   - **9:16 with a screen recording, product shot or two faces:** `--position bottom`; on a screen-above, face-below layout, look at stills for where the gap is and place the caption there with `--place-vertical`.
   - **16:9:** the bottom (`under-face` reads as bottom on 16:9), 10% from the edge. Over a screen recording, set `--lines 1` and look at finished stills where the words name something on screen ("this button", a file, a line of code): when the caption band covers it, move the whole band with `--place-horizontal` or turn 16:9 captions to the SRT only, and tell the person.
   Done when no caption covers a face or the thing being shown, in every piece.
8. **Spoken-word highlight.** Off on 16:9. On 9:16 it's the person's choice, asked once with the other choices (`editing-taste` How to work 4); default off. When on: `--style highlight --highlight-color yellow` (or the colour nearest the brand's accent; `white` turns the other words grey). Done when it's on only where chosen.
9. **Emphasis.** Mark only the words that carry the point: a number, the product's name, the one claim of a sentence. `emphasis --words m1.w12..m1.w13` (`--off` takes it away). With `--style keywords` the engine picks a number or a name in a caption about three times a minute; read every pick and take the wrong ones away with `--off`. At most one marked phrase per caption and about three a minute; never whole sentences. Marked words show in the brand kit's first colour (else yellow) unless `captions --emphasis-color "#rrggbb"` sets another; one colour for the video, and not the spoken-word highlight's colour when that's on. The one line that carries the whole video's point can be `editing-taste`'s key phrase (`graphic --layout phrase`): while a phrase or quote graphic shows a caption's words, that caption isn't burned in (`under_graphic`), so nothing shows twice. Done when every marked phrase is a word or two the person would stress, and `check`'s `caption_notes` says nothing about emphasis.
10. **Second pass** with the `review` part. Fix what fails before showing anything.

## Targets

| Measure | Band | How to read it |
|---|---|---|
| Words per caption | 9:16: 3 to 5 (default 4); 16:9: up to 8, one line where the screen matters | `timeline`'s cues, both targets |
| Time on screen | most captions 1 to 3 s; median at least about 1 s on 9:16; none under 0.6 s | `end - start` per cue |
| Start against the word | within 100 ms of its first word | `check`'s `caption_timing` |
| Gaps inside a sentence | none (the engine bridges gaps under 0.3 s) | next `start` minus `end` |
| Text height | `--size 100`: about 3% of the frame's height for capital letters on 9:16, about 4% on 16:9; 90 to 120 is the usual band | the setting |
| Place on 9:16 | talking head: middle of the caption at 50 to 65% of the height, under the face box (`under-face`) | the cue's `y` against the face box |
| Marked phrases | at most one per caption; about three a minute or fewer | cue `emphasis` |
| Last word of a caption | a word that ends a phrase; never a weak word before a name, number or term | cue `text` |
| Lines of a two-line caption | neither shorter than a third of the other | cue `text` |
| Case | as spoken | `captions_settings.case` |

## What each kind of video needs

- **Talking-head short (9:16):** `outline`, as spoken, 4 words, under the face (step 7), a few marked words. A highlight only when chosen.
- **Long talk, explainer or course (16:9):** the person's saved answer; when on, `outline` or `shadow`, 4 (8 on 16:9), bottom; no highlight. When off, the SRT plus key phrases.
- **Screen recording or docs walkthrough:** `boxed` (the default see-through box reads over any screen), `--lines 1`, `--position bottom`; the box never on the part being explained.
- **Podcast or interview clip with two or more people:** `outline`, `--position bottom` (moves off faces); captions can't show who is speaking yet, so in a quick back-and-forth keep captions short (`--max-words 3`) so one caption rarely holds two voices.
- **Launch teaser or punchy short:** the person may ask for more energy: `styles`' punchy look (upper case, 3 words, highlight). Still verbatim and on the word.
- **Product names, code and commands on screen:** always as spoken in case; `--case upper` never when a caption holds a case-sensitive name (an API, a command, a camel-case product).

## Choices

| Choice | Default | When to change |
|---|---|---|
| Captions on 16:9 | the person's saved answer (Ask once) | `editing-taste` Captions 1 |
| Style | brand kit's, else `outline` | `styles` |
| Font | the brand kit's (`--font brand`) when it has one | the person asks for the default |
| Emphasis | a word or two that carry the point, now and then | none on a calm long talk the person wants plain |
| Spoken-word highlight | off | on for 9:16 when the person or brand kit wants it |
| Case | as spoken | upper only for a punchy 9:16 short, 4 words or fewer, no case-sensitive names |
| Words per caption | 4 | 3 for a punchy short; 5 for slow, careful 9:16 talk |
| Position | `under-face` | `bottom` for screens and two or more faces; the person drags it |
| Motion | none (captions cut in and out) | not available; keep it that way |

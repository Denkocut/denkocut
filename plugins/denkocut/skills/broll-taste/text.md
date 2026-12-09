# Words on pictures

The words in a graphic (`--main`, `--small`) and how they sit on the frame. The engine sets the type, sizes and motion from the look; the words, their length, the layout and what's under them are yours. Rules cited as "Showing 2" and so on are in `broll-taste`.

## What to write

1. **Add what the voice leaves out.** The exact figure, the name, the term and its definition, the source: never the sentence being said. Four or more words in a row that the voice says around the graphic is a repeat; cut to the few that add something. A key phrase (`--layout phrase`) is the exception: it shows the line's own words, on a few lines a video.
2. **The answer first.** Put the payload word at the start: "40% fewer builds", not "We saw a drop of 40% in builds". The viewer often reads only the first few words before looking back at the person.
3. **Specific and plain.** The exact number, version, command, product or customer name the person said or wrote in the brief. Words a person would use talking to a friend.
4. **Few words.** `--main`: a number, a name or a line of 1 to 5 words (a quote is the person's exact sentence; a list's points are 1 to 4 words each). `--small`: one short line that says something `--main` doesn't (a key phrase's `--small` is the words to mark instead). A full-frame title stays under about 8 words.
5. **Sentence case** for `--main`; capitals only for a label of one to three words. A `title`'s `--small` is set in capitals above it as a kicker: give one only when it carries information (the term, a count like "2 of 4", the source), and leave it empty otherwise.
6. **Real punctuation:** curly quotes (“ ” ’), an en dash in ranges (10–20), × between numbers (3×), the ellipsis character (…), and names with their accents.
7. **Write it the way a person writes,** in plain statements. Leave out stock filler words ("crucial", "comprehensive", "landscape"), contrasts built as "it isn't X, it's Y", runs of dashes, and claims that would fit any product.
8. **Numbers match the voice:** every number, date and comparison word on screen is said within about 2 s of it, with the same meaning and the qualifier said with it (`editing-taste` Captions 2).
9. **Quotes are exact.** A `quote` carries the person's or customer's own words from the transcript (`word-text` fixes a misheard word first), starting on the strong word rather than on "So basically".

Done when each graphic's words pass the paste test (`broll-taste` Words used here) and no two graphics say the same thing.

## Reading

- **Time:** at least 1 s plus 0.4 s a word of `--main` and `--small`, about 3 words a second at most. The first second goes to finding the text.
- **At phone size:** judge each still as a phone shows it: a 9:16 frame at about 390 pixels wide, a 16:9 frame at about 840. Text that reads only at full size is too small or too long.
- **Lines:** in 9:16 a line holds about 3 to 4 words. A `--main` that would stack into lines of one or two words is too long for the frame: cut words, or move the text to a picture that fills the frame.
- **Over the real frame:** the `stills` from `graphic-preview --item <id> --still` show the graphic over the main video where it lands. Check the text against the brightest part of the picture under it, not the average; a bright window or a white screen behind light text fails.

## Placing text on the frame

1. **Off the face.** The engine moves a stat or lower third to the side away from the face, and anything still on the face or the captions above or below it (`render.place`); it never fills the frame and hides the speaker. A big title or quote with no room beside the face goes over B-roll or a screen.
2. **In 9:16, clear of the platform's bands:** the top 13%, the bottom 19% (captions and buttons) and the right-hand edge from the middle down (the action buttons). The engine keeps graphics out of them and off the captions where it can; look at each 9:16 still, and when a graphic still sits in one, move it in time (`place --move`) or put it over B-roll.
3. **Over a calm picture.** Text over the person's own B-roll sits on a shot with a quiet area and no text of its own there; a busy screen recording under a title fights it. Put words over the speaker or a plain stretch instead, or let the screen recording carry the line without words.
4. **The muted start of a short:** many people start a 9:16 video with the sound off. When the opening line is a hook, a `title` with that line on the first words reads without sound (`--at 0`), over a stretch where the face isn't needed or over B-roll.

## Type

The look sets the faces; two at most in a video (a display face for titles, numbers, names and quotes, a text face for labels and small lines).
- A monospace (Geist Mono) only for text that is itself code: a command, a flag, a file name, a version. Ordinary titles in a monospace to look technical are the template showing.
- A high-contrast serif (the editorial look's Instrument Serif, or a brand's) only at display sizes: names, titles, numbers, quotes.
- With a brand font, check a still of the longest real name and of a stat: accents present, figures that line up, a weight heavy enough for titles.

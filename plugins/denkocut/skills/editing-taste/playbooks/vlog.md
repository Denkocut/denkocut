# Playbook: vlog

The person films their day, a trip or a project, talking to the camera as they go, with shots of what they see and do. These numbers come from a small sample, so every one is a starting point: adjust after the person's first review. Rules cited as "Pace 2" and so on are in `editing-taste`; the person's preferences and words come first.

## Shape

- **Opening:** optional brand cards, about 4 s in all, then straight into the talk on a frame where the person is already moving, the topic on screen or said within about 11 s; or a mood open: 20 to 40 s of the person's own views under calm music, the voice starting before the face (Choices).
- **Scenes,** each starting on the person's own line that says where they are or what time it is, and ending on a promise, a tease or a punchline. Hard cuts between them, 0.1 to 0.3 s after the last kept word.
- **Bridges** between scenes: runs of the person's own shots with music, showing what happened instead of describing it.
- **Jokes** get a real pause, a closer shot for about a second, or a two- or three-word aside; the biggest laugh gets all three.
- **Pace across the video,** for an event: ease in, tighten in the middle, race to the climax, then slow for the ending. Low moments stay whole and in order: they make the climax land.
- **Ending:** the last montage slows down, the last laugh or strong line, then the end card straight after.

## Numbers (starting points)

| | Default | Usual range |
|---|---|---|
| Air at a talk cut | about 0.06 s in total | most under 0.2 s; holds at jokes 0.9 to 2.6 s |
| Clean-up | `--max-pause 0.5 --keep-pause 0.03` | |
| Talk cuts a minute | 7 to 10; the opening talk about twice as fast | 6 to 23 (Choices) |
| Montage shots | 1.2 s | 0.4 to 3.7 s; about 34 cuts a minute |
| Bridges | 5 to 35 s each, about a fifth of the video | |
| Music | only in bridges, none under talk; at or a little under the talk's level | 0 to 9 LU under the talk |
| Transitions added | none: the camera's own moves do it | a dissolve where time passes on a fixed camera; black once before a reveal |
| Asides on screen | 2 or 3 words, one every 2 minutes or so, 1 s | |
| End card | about 4 s, 0.2 s after the last word | |

## Steps

1. **Read.** `editing-preferences`, `skill --action list`, the brief, then the First pass in `editing-taste`. Mark each scene's first line (where or when), each joke (a set-up and its short reply), and each tease with the line that pays it off. Done when every scene has a start and an end line.
2. **Ask once,** every open choice together (see Choices).
3. **Clean up the talk:** on a project not analysed yet, `transcribe`, then `clean --max-pause 0.5 --keep-pause 0.03`, then `faces`. In the first minute, cut the weakest sentences until there's a cut every 3 to 4 s.
4. **Scenes.** Cut from each scene's last strong line to the next scene's first line (`cut --words <ids>`, or `cut --media --from --to` for wordless footage), landing 0.1 to 0.3 s after the last kept word. Start each scene on a frame where the person is moving (check `shots --from <s> --to <s + 1> --sheet`). `marker add --word <first word> --label "<place or time>"`. Done when every scene starts on its own line.
5. **Jokes.** `restore` the pause before each reply (1 to 2.5 s; Pace 2). For the biggest one or two, also a closer shot for 0.6 to 1.3 s (`insert --at <s> --with-media <closer take> --with-from <s> --with-to <s>`, or `split` and `zoom --at <s> --kind punch --amount 130`), and an aside of two or three words that answers the line: `graphic --layout lower --main "<aside>" --seconds 1`.
6. **Real moments.** Keep a messy moment when its words carry it (dense, excited talk), even over an empty or shaky picture, and a false start that's part of the moment; `restore` it if the clean-up took it as a retake. Keep a silent action of 1.5 to 2.5 s inside a tight talk when the person is doing what they talk about. Keep low moments whole, each ending on its turn line.
7. **Bridges.** At each scene change, `insert` the person's own shots of what they did, one action or detail each, in the order it happened, about 1.2 s each (`insert --at <s> --with-media <m> --with-from <s> --with-to <s>`). Music across the bridge only: `place --media <music> --track a2 --at <bridge start> --length <bridge + 1.2>`, `gain --item <id> --fade-in 0.3 --fade-out 1.2`, no duck. Take the shots' own sound down (`gain --at <piece> --db -20`) unless it matters. Done when the only music under talk is a bridge's fade-out.
8. **Jump cuts.** Left visible in a casual vlog. When the person wants it polished, `zoom --jump-cuts --amount 130`.
9. **Climax** (an event): cut it to the music's pulse, one shot per beat (`music --item <id>` gives `beats` on the timeline), about 0.6 s a shot; every other montage is cut to the picture. A fixed-camera scene can end with the person walking out and the empty frame held 3 to 4 s, the next music fading in under it.
10. **Sound and look.** Talk at one level from scene to scene (`gain --at <piece> --db <change>`); a bridge's music at or a little under the talk's level, never well above it; lift a scene that's too dark (`grade --at <s> --exposure <stops>`, checked with `scopes`). Ask the person to listen to the levels.
11. **Ending.** The last bridge slows down: shot lengths growing from about 1.5 s to 6 to 9 s. Then the last strong line, and an end card about 4 s long, 0.2 s after the last word (`graphic --layout title --seconds 4` in the brand style).
12. **Review** with the `review` part.

## Choices to ask

| Choice | Default |
|---|---|
| Visible jump cuts | Visible |
| Music | Only in bridges, when the person gave music |
| The opening: brand cards and straight in, or a mood open | Straight in; brand cards only when the person uses them |
| Talk cutting: a cut every 3 to 6 s, or every 2 to 3 s | Every 3 to 6 s; tighter in a busy event |
| The ending: an end card, or credits and a short coda | An end card; credits when a team made it |
| Asides on screen | At the biggest jokes only |
| Running captions | As the project is set (Captions 1) |

# Playbook: interview or conversation

A conversation carries the video: a host and a guest, a table of two or three, two hosts, or guests on calls, filmed on one or more cameras or recordings. Rules cited as "Pace 2" and so on are in `editing-taste`; the person's preferences and words come first.

## Shape

- **Cold open:** the talk's strongest moments, lifted from later in it, then the title or the person's welcome.
- **Set-up,** in a long talk: the stakes, who the guests are through their work, and the question the talk will answer.
- **The talk,** in parts at each change of topic, place or people, each part opening on a question the viewer already has.
- **Pace** faster early, slower as the talk deepens; the most personal answer gets the most room.
- **Ending** on the last answer, held whole, then thanks and the end card.

## Numbers

| | Default | Usual range |
|---|---|---|
| Quiet between sentences | 0.22 s | 0.18 to 0.28 s |
| Clean-up | the defaults, `--max-pause 0.6 --keep-pause 0.15` | |
| Thinking pause after a hard question | kept whole | 1.5 to 3.5 s |
| Cut to a new speaker | 0.2 s before their first sound | 0.1 to 0.3 s before |
| The speaker on their own shot | three quarters of their talk (two people) | 30 to 85% |
| The wide, with three or more people | a quarter of each person's talk | a fifth to two fifths |
| Listening shots | 2 s, where the listener reacts | 1.5 to 3.5 s, about one a minute |
| Picture changes a minute | 8 early, 5 later | 3.5 (the last answer) to 17 |
| Pictures over answers | only what the guest names | 1% to a third of the answers |
| Cold open | 4 to 6 lines of 2 to 3 s, about 13 s in all | one passage of 40 to 60 s |
| Chapter cards (talks over 20 minutes) | about 4 s, every 5 to 15 minutes | 3.5 to 5 s |
| Voices | within 1 LU of each other | 2 LU at most |

## Steps

1. **Read.** `editing-preferences`, `skill --action list`, the brief, then the First pass in `editing-taste`. Also mark: who speaks when; each question followed by a pause of 1.5 s or more (`marker add --word <the answer's first word> --label "Hold: thinking"`); short lines of 2 to 3 s that stand alone (a claim, a surprise, a moment of friction, the thesis); passages read aloud; terms the viewer may not know; the last and most personal answer. Done when every change of speaker and every candidate line is marked.
2. **Ask once,** every open choice together (see Choices).
3. **The main video.** One recording is the main video, the one every cut away comes back to: the wide (or the shared view of a call) when there is one, else the host's camera. Each other camera or recording goes on V2 in sync: find the offset once (a clap, or a word heard in both: its time in each file), then `place --media <camera> --track v2 --at <s> --from <that moment's time in the camera's file> --length <s>` for each stretch. Pictures then go on V3 and graphics on V4, above the cameras: `track add --kind video` twice before placing anything there (with one camera, pictures on V2 and graphics on V3). A camera placed whole drifts as the talk is cut, so place it per stretch after the clean-up. Done when a sheet at each placed stretch's start shows lips matching the words.
4. **Clean up.** On a project not analysed yet: `transcribe`, then `clean` with the defaults, then `faces`. Then the retake pass (Cuts and framing 7), and cut the off-topic stretches the brief leaves out (`cut --words <ids> --reason "<why>"`). Once applied, `restore` each thinking pause the clean-up shortened (Pace 2). Done when every Hold marker has its pause back.
5. **Turns and joins.** At each change of speaker, cut to the new speaker 0.1 to 0.3 s before their first sound; the one who finished can stay as a listener for a second when they react. Never leave a jump cut on one face: across each join inside an answer, switch to another camera, the listener, the wide, or a picture (`place --at <cut - 1.5> --length 3`). With one camera only, `zoom --jump-cuts --amount 125`, or ask whether visible joins are fine. Done when no cut in `timeline` joins two moments of one take on the same framing without something across it.
6. **Who's on screen.** The speaker on their own shot for most of their talk; with three or more people the wide carries the listening; a listening shot of 1.5 to 3.5 s where someone visibly reacts (a laugh, a frown, a nod), about one a minute or less; the wide for laughs and the moments between people. For a hard question, the thinker's face 0.5 to 1.5 s into the pause, nothing over it.
7. **Names.** Each guest named once on their first words: `graphic --layout lower --main "<name>" --small "<role>" --at <0.2 to 1 s after the first word> --seconds 5 --track v4`. A guest everyone knows can be introduced in the set-up instead (Choices).
8. **Cold open.** Either:
   - **A run of short lines** (default when the talk has several): 4 to 6 lines of 2 to 3 s, speakers alternating, a moment of friction among them, the thesis line last, butted together with no pause: `insert --at 0 --with-words <ids>`, then the next at the end of the first (`status` gives the length), each trimmed to its words. The person's own detail shots between lines (`place --media <m> --track v3 --at <join - 0.3> --length 0.7`). Music under the cold open only: `place --media <music> --track a2 --at 0 --length <cold open> --gain-db -14`, `gain --item <id> --fade-out 0.3`.
   - **One passage** of 40 to 60 s from the second half that starts on a sentence and stands alone, lifted whole.

   Each line still plays in its place later (removing it there would remove the copy too). Done when the cold open ends on the line that says what the talk is about.
9. **Set-up** (optional, for a long talk): the person's own narration or a piece to camera before the talk: the stakes, each guest through one credential shown by their work (`moments --action add --words <the introduction> --kind clip --brief "<guest>'s work"`, `find --moment`, `place`), and the promise, with no picture change on the promise line. Ask the person to record it if it's missing; draft it from the transcript for them to read, never as words on screen in their name.
10. **Pictures.** Only for what the guest names, by default: a moment per thing (`moments --action add --kind clip`), `find --moment`, `place --media <m> --track v3 --word <the naming word> --length 6`; runs of 6 to 9 s with 10 s or more of faces between. Never stock. Leave the most personal answers bare.
11. **Words that must be read.** A passage read aloud: one `graphic --layout quote --main "<the sentence>" --small "<who>" --track v4` per sentence for its reading (Captions 3). A term the guest uses: a definition as they explain it (B-roll and graphics 7). A hard-to-follow voice: its words with who it is.
12. **Long talks.** At each change of place, people or topic, a chapter card phrased as the part's question: `graphic --layout title --main "<3 to 5 words>" --at <0.5 s after the part's last word> --seconds 4 --track v4`, with about 2.5 s of room sound restored around it, the next voice starting under its last second. Optional: a short narrated bridge before a new part (recap each guest in a word, the open question, the next place or person), recorded by the person, with pictures and a bed under it only.
13. **Pace.** Cut faster in the first minutes (about 8 changes a minute) and slower later (4 to 5); narration and bridges faster still (20 to 35); the last answer slowest.
14. **Sound.** The conversation stays dry: no music under it. Music only at the edges: the cold open, the set-up, bridges, the end card. Every voice within 1 LU of the others (`gain --at <piece> --db`), shown clips at the talk's level; ask the person to listen.
15. **Ending.** The last answer whole on one held shot, nothing over it (`unplace` anything there), the closing question first if there is one; thanks on the wide; the end card within 0.3 s of the last word (`graphic --layout title --seconds 4 --track v4` in the video's graphics style, or the person's own).
16. **Review** with the `review` part, plus: no jump cut on a face, the thinking pauses kept, the last answer bare.

## Choices to ask

| Choice | Default |
|---|---|
| Cold open: a run of short lines, or one passage | Short lines when the talk has several; one passage when one answer stands alone |
| Joins: hidden, or visible jump cuts | Hidden by another camera, a listener or a picture |
| Pictures over answers: only what's named, or about a third of each answer | Only what's named, when the person has the footage |
| Names: lower thirds, or an introduction in the set-up | Lower thirds on first words |
| Music under the conversation | None; music at the edges only |
| Running captions on a long 16:9 video | As the project is set (Captions 1) |

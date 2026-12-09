# Playbook: explainer to camera

The person talks to camera and explains something, and B-roll and graphics show what the words name. Rules cited as "Pace 2" and so on are in `editing-taste`; the person's preferences and words come first.

## Shape

- **Hook,** about the first 30 s (up to about 5% of a long video): the busiest stretch. The topic is clear by 10 to 40 s and the promise by about 30 s (up to a minute in a video over 20 minutes).
- **Body** in sections of about 15 s to 2 minutes (chapters of 1 to 7 minutes in a long video), each starting on a change (Cuts and framing 5). Fast over concrete things, slower while an idea is built, the voice at one speed.
- **Peak:** the moment that matters most gets what nothing else gets: a hold, the music out, the one strong punch-in.
- **Ending** on the last line, then the end card if the person uses one.

## Numbers

| | Default | Usual range |
|---|---|---|
| Quiet between sentences | 0.18 s | 0.14 to 0.28 s |
| Clean-up | `--max-pause 0.45 --keep-pause 0.08` | max-pause 0.35 to 0.6 |
| Holds | 3 in ten minutes, 1 to 2.5 s each | none to 1 a minute |
| Punch-in at jump cuts | 130% | 125 to 135% |
| Cuts and picture changes a minute | 15 to 20 | 7 (calm) to 30 |
| Hook against the rest | 2 times as busy | 1.5 to 2.6 |
| Pictures over the voice | 2 to 3 a minute, about 4 s each | 1.5 to 8.5 s |
| Speaker on screen | the face lines | 10% to 80% of the video |
| First word | 0.3 s | 0.06 to 0.7 s |
| Music bed, when used | half the video, about 16 dB under the voice in its pauses | a third to all of it; 13.5 to 24 dB under |
| Graphics over a long explanation | one picture that builds, a new part every 2 to 5 s | 15 to 65 s on one picture |

## Steps

1. **Read.** `editing-preferences`, `skill --action list`, the brief, then the First pass in `editing-taste`. Done when every hold has a marker and you can name the topic line, the promise line, the turn and the peak.
2. **Ask once,** every open choice together, each with its default (see Choices). Under `--auto-apply all`, take the defaults and say which.
3. **Clean up.** On a project not analysed yet: `transcribe`, then `clean --max-pause 0.45 --keep-pause 0.08`, then `faces`. On one already analysed, keep its clean-up. Then the retake pass (Cuts and framing 7). Done when no run of six or more words appears twice and no filler word or restart is left in a kept sentence.
4. **Holds.** Once the clean-up is applied, `restore` each marked hold it cut (Pace 2). Done when every hold marker has its pause back.
5. **Opening.** Cut to the first word (within 0.3 s), then build the chosen opening:
   - **Payoff first:** show the result or the most striking moment, one picture per noun of the opening lines, about one a second (0.7 to 1.4 s each); keep the face for the claim, the turn and the verdict. Then the stakes, the promise, and the topic named.
   - **A question to camera:** the face holds the question for 8 to 12 s; the key word on screen beside the face as it's said (`graphic --layout lower --main "<word>" --seconds 2`: a title would fill the frame and hide the face); music, if any, in the breath after the question; the first picture after that.
   - **The problem shown:** the person's own footage of the problem, a hard cut to the person talking, the thesis within about 35 s.

   Done when the topic and the promise land inside the times above.
6. **Framing.** `zoom --jump-cuts --amount 130`. One punch-in of about 140% on the payoff line (Cuts and framing 2). Done when every jump cut changes framing, or the person chose visible jump cuts.
7. **Pictures.** A moment for each thing worth showing (B-roll and graphics 1 and 3), the person's own clips placed on their words, graphics in one style. For a list, one picture per item on its word. An idea built clause by clause holds one picture that builds (B-roll and graphics 12); a term gets its definition, a rounded figure its exact value (B-roll and graphics 7); two options weighed go side by side (B-roll and graphics 11). A lower third for each new speaker. Done when every how-it-works sentence has a picture or a reason not to, and every face line, joke and gesture is uncovered.
8. **Pace by section.** Read the picture changes per 30 s from `timeline`: faster over concrete things, slower while an idea is built. Where one take runs over 20 to 30 s with nothing changing, add a picture, a graphic or a punch-in.
9. **Music,** only from the person's files: a bed per section (`gain --duck -12`), changing on section starts, cut out for holds, the peak, jokes, demos and real events (Sound and music 2). Done when no hold has music under it.
10. **Real moments.** A demo or event on camera: build-up, the event, the reaction, the result held 3 to 8 s, the room's sound up, a J-cut of about 0.5 s into the reaction (Cuts and framing 6).
11. **Long explainers** (over about 15 minutes): a chapter card phrased as each part's question, or a term title as each idea is named (see `--part playbooks/documentary` step 6); a hook of up to 3 minutes that teases with 0.75 to 1.4 s pieces of the body's own best pictures; the face back for the human moments between long pictures; a list promised in the hook that returns at each step with its count.
12. **Ending.** Close every thread the opening raised (Openings and endings 7), then cut within 0.2 to 1 s of the last word; an end card straight after if the person uses one. Optional: a callback to a picture from the opening in the last seconds.
13. **Review** with the `review` part.

## Choices to ask

| Choice | Default |
|---|---|
| The opening: payoff first, a question to camera, or the problem shown | Payoff first when the footage holds a striking result; otherwise the question |
| Music under the talk | A quiet bed when the person gave music; otherwise none |
| Turns: a breath with music under, or a dead stop | A breath; a dead stop at the few marked turns |
| Visible jump cuts | Hidden by punch-ins |
| Running captions on a long 16:9 video | As the project is set (Captions 1) |
| How much of the video shows the speaker | The face lines on camera; pictures over the explaining |
| What the viewer should feel at the end, and the peak | Your reading of the transcript, named in the question |

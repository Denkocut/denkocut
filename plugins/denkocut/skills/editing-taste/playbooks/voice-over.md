# Playbook: voice-over on the person's own clips

The person's voice runs over their own clips, and the clips get room to play on their own. The face shows rarely or never. Most numbers here come from one style of voice-over, so treat them as starting points and adjust after the person's first review. Rules cited as "Pace 2" and so on are in `editing-taste`; the person's preferences and words come first.

## Shape

- **Opening:** either 3 to 8 s of the strongest clips (each cut on a beat of the music or a word heard in the clips) before the voice starts, or the voice at once over pictures. The subject named within about 20 s.
- **Body:** the voice sets a clip up, the clip plays alone with its own sound, the voice comes back to say what it showed. Tight narration between the clips.
- **Silences:** one or two moments where everything stops, music included, so a line or a picture lands.
- **Ending:** the last line, then one callback clip of 2 to 5 s.

## Numbers (starting points)

| | Default | Usual range |
|---|---|---|
| Quiet between sentences | 0.2 s | 0.14 to 0.3 s |
| Clean-up | `--max-pause 0.5 --keep-pause 0.12` | |
| Clips playing alone | a quarter to a half of the video | stretches of 3 to 10 s, up to about 20 s |
| Voice back after a clip's payoff | 1.2 to 1.6 s | 0.3 to 0.5 s when the words give its number |
| Picture changes while the voice runs | every 2 to 3 s | 2 to 4 s |
| Picture changes while a clip plays alone | about half as often | |
| A clip cut onto the word that names it | 0 to 0.3 s before the word | within 0.5 s |
| Music bed, when used | a third to half of the video, dipped 12 to 18 dB under the voice | |
| A deliberate silence | 2 to 4 s, music fully out | 1.4 to 13 s |

## Steps

1. **The voice is the main video.** DenkoCut cuts the main video by its words, and the main video takes only videos. A narration recorded with a picture (a phone, a webcam or a screen recording, whatever the picture shows) works; a sound-only narration can only sit on a sound track, where its words can't be cut. When the narration is sound-only, tell the person and ask for it as a video recording. Done when the narration is the main video and transcribed.
2. **Read.** `editing-preferences`, `skill --action list`, the brief, then the First pass in `editing-taste`: mark every thing named, each clip's payoff, and one or two places for a silence. Done when every sentence has a picture planned or is marked as a face line.
3. **Ask once,** every open choice together (see Choices).
4. **Clean up the narration:** on a project not analysed yet, `transcribe`, then `clean --max-pause 0.5 --keep-pause 0.12`, then `faces`. Then the retake pass (Cuts and framing 7).
5. **Cover the voice.** A moment per thing named (`moments --action add --words <ids> --kind clip --brief "<what to show>"`), then `find --moment <id>` and `place --media <m> --track v2 --word <id> --from <s> --length <s>`, cut onto the naming word or up to 0.3 s before it. A new picture every 2 to 3 s while the voice runs. Done when the narration has a picture over every stretch except the face lines you chose to keep.
6. **Let the clips play.** At each payoff, `insert --at <the end of the setting-up line> --with-media <m> --with-from <s> --with-to <s>` so the clip plays with its own sound while the voice waits (clips placed on V2 play silent). 3 to 10 s each; the voice comes back 1.2 to 1.6 s after the result lands. Done when each payoff the transcript sets up has its clip heard.
7. **Silences.** For each chosen silence: the picture that carries it arrives about 0.7 s (0.3 to 1.2) before the last word ends; the music stops within 0.25 s after that word (`split --item <music> --at <s>` at both ends, `unplace` the middle) and comes back on a hard cut; nothing else plays there (Sound and music 2).
8. **Music,** only from the person's files: a bed under the narrated stretches (`gain --duck -12` to -18), out for the clips that play alone when their sound matters, and out for the silences. An energetic part starts on a hard cut after a calm beat.
9. **Comparisons and runs of examples** (optional): the usual way, then the question that bridges, then the better way, cut within 0.3 s of the question's first word; a run of the person's clips of 0.8 to 1.3 s each to show a pattern (B-roll and graphics 10, 11).
10. **Main sections** of a long video can open on a short title card of 3 to 6 s; everything else starts on a change (Cuts and framing 5). A still held over 4 s moves slowly (Pace 6); a borrowed picture carries its source (`--part playbooks/documentary` step 7). At the few turns that matter, a breath or a dead stop (Sound and music 8).
11. **Ending.** The last line, then one callback clip of 2 to 5 s from earlier in the video (`place` the same clip `--from` the same point, or `insert` it to be heard).
12. **Review** with the `review` part.

## Choices to ask

| Choice | Default |
|---|---|
| The opening: clips first, or the voice at once | The voice at once, unless the clips hold a striking moment |
| Music under the narration | A dipped bed when the person gave music |
| The face | Only for asides and reactions, if it's recorded at all |
| Running captions | As the project is set (Captions 1) |
| Where the silences go | The one or two lines you marked, named in the question |

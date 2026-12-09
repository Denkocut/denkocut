---
name: sound-taste
description: Sound taste for videos led by a person talking, mixed with denkocut: cleaning voices, levelling takes and speakers, crossfades and J and L cuts, music and sound effects under speech, and loudness for export, with target numbers and what to measure. Use before any change to sound (volume, voice clean-up, music, sound effects, crossfades, J and L cuts) and when reviewing a cut's sound.
license: Apache-2.0
---

# Sound taste

How to clean, level and mix the sound of a video led by a person talking: a voice that is clear, even and comfortable on a phone speaker, the same in every take and from every speaker, with music that never fights the words and no clicks or dropouts at cuts. Every number is a default with its usual band; the person's words and editing preferences win. Every command is a `denkocut` command; the examples leave out the project folder and `--json`, and the `denkocut` skill has every input.

`editing-taste` ("Sound and music") decides whether there is music and where it goes in and out; this skill decides how clean and how loud everything is, and the two agree. This skill has two more parts, read with `skill --action show --name sound-taste --part <part>`: `music` (music and sound effects under speech: levels, dips, fades, effects) and `review` (the check before showing the cut).

## Who decides

1. What the person asks for on this video, and the video's `notes`.
2. Their editing preferences (`editing-preferences`) and their own skills.
3. This skill.

Correction is not a choice: every video gets a clear, even voice, no holes in the room and loudness right for where it goes. Sound design (effects, ambience, anything done to the voice beyond correction) is the person's choice; the default is little or none.

## Words used here

- **Room tone:** the sound of the room between words (air, hum, a fan, traffic). **Hole:** a stretch where it drops out to silence.
- **Source:** one microphone in one place: every clip recorded with it there. Two takes on the same USB mic at the same desk are one source; the camera's mic and a lav are two.
- **Clean-up:** taking noise out (`voice`). **Levelling:** making the voice's loudness even, with `gain`.
- **dB:** a change in level; about 10 dB more sounds twice as loud. **LUFS:** loudness as heard; **LU** is a difference in LUFS, about 1 dB. **Integrated loudness:** the loudness of a whole file. **True peak (dBTP):** the highest point of the waveform; at 0 it clips.
- **Clipping:** a level too high for the recording, heard as crackly distortion; it can't be undone.
- **Bed:** music low under the talk. **Dip:** the bed going down while words play (`gain --duck`).
- **Crossfade:** the sound of two pieces overlapping briefly at a cut, one fading out as the other fades in.
- **Mid-range:** roughly 300 Hz to 4 kHz, the part a phone speaker plays well. Deep booms below it barely play on phones and laptops.

## Measuring when you can't hear

You decide from numbers and words. DenkoCut can't yet tell you a clip's background noise, echo or clicks, and it judges tone and harsh s sounds only inside `voice --tone` and `--even` (`result.shaped` says what each chose), so read what it can:
- **Where the words are:** `transcript --format words` (word times in each clip's file); `timeline`'s `speech` (where words play in the finished video), its `cuts`, gaps, freezes and `audio_settings`, and each piece's and placed sound's `gain_db`, fades and dip.
- **Each clip's clean-up:** `status`, each clip's `voice`.
- **How it was recorded:** `probe <file>` (sound channels, sample rate, warnings), and look: `shots --from <s> --to <s> --sheet` over each setup shows a mic in shot, a lav on a shirt, a laptop, a phone, a big bare room.
- **The loudness of any file:** `check <file>` gives `integrated_lufs` and `true_peak_dbtp` for a clip, a song or an effect. A raw clip fails the loudness check (it exits 3); ignore that and read the two numbers. Long files take a while: run it in the background.
- **A song's or sound's shape:** `music --media <m>` or `--item <id>`.
- **The finished mix:** the export's `loudness` and `true_peak` checks. Before exporting, `sound --mix` measures the edit as the export mixes it and lists `flags`: a quiet line, music close to the voice, a loud stretch without words, a hole in the room, the background jumping at a cut, each with its times. Fix what you can, then name the rest with their times for the person to listen to.

**Measure each clip with `sound`:** `speech_lufs` (the voice), `room_lufs` (the pauses), `voice_over_room_db`, `may_clip`, and for two channels `stereo.differ`. **Work levels out by arithmetic.** What a voice plays at is its clip's `speech_lufs` plus its `level_db` (`status`) plus the piece's `gain_db`; a placed sound is its file's integrated loudness plus its `gain_db`. A bed under a voice is (the song's loudness + the item's gain) minus (the voice's loudness + the piece's gain). A song's quiet sections sit several dB under its integrated loudness, so read its `sections` and treat the figure as good to about 3 dB.

**What you can't measure, ask about.** The kind of recording (Recordings below) says what to expect; the person's words say the rest. In your hand-over, ask them to listen to the one or two things that matter, with times.

## How to work

Work in stages, in order. At each stage change something only when it is outside its band; "checked, no change" is a result.

1. **Read and sort.** `editing-preferences`, `notes`, `status`, `timeline`; `probe` every clip with sound and a sheet of each setup. Give each clip a source and a kind (Recordings). `check` one clip of each source (the longest one with talk) for its loudness and true peak. Done when every clip with sound has a source, a kind and a loudness.
2. **Ask once,** in the editor's one message (`editing-taste` How to work 4): whether anything in the sound bothers them (noise, echo, one speaker too quiet), and the open choices (Choices). Under `--auto-apply all`, take the defaults and say which.
3. **Cut first.** Sound decisions wait until the cut is settled (clean-up, retakes, holds, J and L cuts), because clean-up and levels are judged on what stays. Done when `editing-taste`'s clean-up and holds are done.
4. **Clean, by source.** Default: as recorded. `voice --media <m> --clean noise` on every clip of a source when the person hears noise, when its kind says so (a camera, laptop or phone mic with a fan, traffic or hiss), or when it stands out from the other sources. `--clean voice` also quiets everything between the words, the room included: use it only when the pauses carry something distracting that isn't the room (typing, clicks, chatter), and nothing in them is wanted. Cleaning is `--strength light` unless you say otherwise: a few dB of the noise out and the room kept, which is what a voice usually needs. Use `--strength strong` only when light leaves the noise distracting (a loud fan, traffic, a crowd), and say so in the reason. Every clip of one source gets the same mode and strength. Judge with the music in: a bed hides faint hiss, so a clip that only hisses a little under a bed stays as recorded. Done when every source has a decision, named in its reason. A two-channel clip whose `sound` says `stereo.differ` is likely two mics (a lav on one side, the camera's on the other): play the closer one with `gain --media <m> --channel left` or `right` (the one with the higher `left_db` or `right_db` is usually the lav), before cleaning.
5. **Level.** Every voice at one level: compare each source's loudness (plus its gain) with the main speaker's. Compare `sound`'s `speech_lufs` across clips; move a source with `gain --media <m> --db <dB>` on each of its clips (the clip's own level wherever it plays; 0 is as recorded). Level whole clips and sources, not single pieces of one take: one piece raised alone lifts its room, which then steps at its cuts. Change a single phrase (a shout, a mumble) only when it is a piece of its own, between cuts that sit in pauses; otherwise leave it and name it. A clip shown with its own sound (a demo, an event) sits at the talk's level. Done when every source is in band (Targets) and each change is named.
5b. **Tone and Even out, by source.** `voice --media <m> --tone auto` on every clip of a voice source: it always takes out rumble and cuts or lifts only what measures out of the speech spectrum, so it's safe on any voice; leave it off a remote guest from a call (thin by nature) and on sound that is the point (a demo, music). `--even light` when a voice jumps between soft and loud phrases (an excited founder, someone moving off the mic) or its s sounds are harsh; `medium` only when the person hears it still jumping. Read `result.shaped`: no cuts means the voice was already in band. Done when every voice source has its Tone and Even out set once, the same across its clips.
6. **Joins.** Keep the crossfade at every cut at 2 frames (`audio --crossfade-frames 2`; 3 or 4 where the room differs either side of the cuts; longer ones smear syllables across a jump cut). J and L cuts as `editing-taste` says: `audio-cut --at <cut> --kind j --seconds 0.5` into a reaction or a new place; between speakers, no two people's words overlap unless they really talked over each other. Make no holes: to remove a cough, a bump or a stray word inside a pause, cut it (`cut --media <m> --from <s> --to <s>`) when the picture can lose it. `side --side sound`, a freeze frame and a gap left by `delete --gap true` play the clip's room tone, taken from its own quietest pauses (on unless `audio --room-tone off`); a clip without measured pauses, with a silent room, or with music under its talk has none, and its holes play silence: use them there only where music plays, or keep them short. Done when no hole drops to silence under talk without music over it.
7. **Music and effects:** the `music` part. Done as it says.
8. **Loudness.** The export brings the whole video to -14 LUFS (sound on its own to -16) with a true-peak ceiling: leave it to the export, and don't raise everything with `gain`. Keep stretches without speech (an intro, an outro, a music-only bridge) no louder than the talk: a loud one makes the export turn the whole video down, voice included, and `speech_loudness` warns. Read `render.loudness` in the results: `plain_gain` false means the leveller rode the volume and lifted quiet stretches; bring the loudest stretch without speech down and render again. Done when the export passes `loudness`, `true_peak` and `speech_loudness`.
9. **Second pass** with the `review` part. Fix what fails before showing anything.

## Targets

| Measure | Band | How to read it |
|---|---|---|
| Voices against each other | within 1 LU (2 at most) | `check` on a clip of each source, plus its pieces' `gain_db` |
| A clip shown with its own sound | at the talk's level, within 2 LU | the same |
| Bed under the voice | 16 to 20 dB under it in the pauses (13.5 to 24); 15 dB or more under it while words play | arithmetic (Measuring); the dip adds its dB under words |
| Dip under speech | -12 dB (-10 to -18) | `timeline`, the item's dip |
| Effects and ambience while words play | 15 dB or more under the voice, or dipped | arithmetic |
| A stretch without speech, a second or more | near the talk's level (within about 3 LU under) or at least 8 LU under it; never louder for more than a moment | arithmetic |
| Crossfade at cuts | 2 frames (2 to 4) | `timeline`, `audio_settings` |
| Fades on placed sound | both ends, 0.01 s at least; beds and music as the `music` part says | `timeline`, each item's fades |
| A raw clip's true peak | under -0.5 dBTP; at or above it, words may be clipped | `check <file>` |
| Export | -14 LUFS within 1 (sound only: -16); true peak at or under -1 dBTP; the speech within 2 LU of the whole mix | the export's checks |

These numbers prove the mix is in band; they can't prove it sounds good. Once the person approves the sound, bands don't reopen it; report a check that fails, once.

## Recordings

| Kind | How to tell | What it needs |
|---|---|---|
| USB or lav mic, home office | a mic in shot or on a shirt; close, dry voice | Usually nothing: level it. On a lav, ask about rustle or crackle |
| Camera, laptop or webcam mic | no mic in shot; the person a metre or more away; often a bare room | Expect room, hiss and echo. `--clean noise` when noise is heard or the room is busy; never lift it far, as the room rises with the voice. Echo can't be taken out: name it |
| Phone | a phone's file, often with variable frame rate (`probe` warns) | Often cleaned by the phone already: level it, leave the rest |
| Podcast or interview, a mic each | two or three people, a clip or file per mic | Each mic a source, all within 1 LU; the same clean-up on mics of the same kind; no music under the conversation (`editing-taste`) |
| Two people on one mic | two voices in one clip | The farther one is quieter: lift their lines only where they are pieces of their own; name the rest |
| A remote guest from a call | thin, narrow sound, small dropouts | Match its level to the host's; leave its tone; keep the host as recorded rather than making both sound alike |
| Screen recording with a voice | the screen is the main video | Typing and clicks between words: `--clean voice` when they distract and no demo sound matters; a sound that is the point of the demo stays |
| Two channels from two mics | `probe` shows 2 channels and a lav is in shot on a camera clip | DenkoCut plays both channels. Ask the person whether one channel is the camera's own mic, and say it can't play one channel alone yet |

## Rules that hold everywhere

- **By source.** Every clip from one source gets the same clean-up and the same level, set once; then fix only what stands out.
- **Light touch.** Clean-up takes out noise, not the room. A recording that sounds fine gets nothing.
- **The room never drops out under talk.** Prefer cutting to silencing; keep silences where music plays.
- **Voice first, then music, then effects,** and judge the voice again with the music in.
- **One change, then read again** (`timeline`, `check`); predict nothing from flags alone.
- **The voice stays the person's.** No effects on a voice (echo, a phone or radio sound, pitch) unless the person asks; then apply it and say in one line what it costs.
- **Effects and music come from the person's own files** (`editing-taste` Footage).
- **Name what you can't fix,** one line each, with what fixes it next time: hum or hiss left after clean-up, echo, harsh s sounds, a muddy or boxy voice, clipped words, crackle, a phrase that jumps in level (a closer mic, a quieter room, a lower recording level, a pop filter).

## Choices

The person's preferences settle these. When they don't, use the default and name it in the change's `--reason` ("Default: no clean-up on the USB mic").

| Choice | Default |
|---|---|
| Clean-up (Ask when a source is from a camera, laptop or phone mic) | As recorded; `--clean noise` on sources that need it; `--clean voice` only for distracting sound between words |
| An even voice, or the performance's ups and downs | Even out only what stands out |
| Music under the talk | As `editing-taste` and its playbook say |
| The bed's level | 16 to 20 dB under the voice in the pauses, dipped -12 under words |
| Sound effects (Ask when the brief asks for energy) | None; when chosen, only on the few planned moments (`music` part) |
| Ambience under pictures without speech | None |
| Stereo or mono export | Stereo; mono (`export --preset <id> --set <id>.channels=1`) when the person asks, such as for a voice-only podcast file |

## Before showing it

Work through the `review` part. Done when every item is checked or marked as not applying, and your message says what you changed per source, what you left as recorded on purpose, what you couldn't fix, and which choices were defaults.

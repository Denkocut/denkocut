# Review the sound before showing it

The check on the sound, after the last sound change and before telling the person the cut is ready. It runs with `editing-taste`'s `review` part, which also asks the person to listen. Rules cited as "stage 5" and so on are in `sound-taste`'s SKILL.md; "music, Before a key moment" names a heading in the `music` part.

## Measure

Read `status`, `timeline` and `transcript --format words`; `check <file>` on one clip of each source and on each song or effect file, unless you did after their last change; `music --item <id>` for each bed. Then `export`: its `loudness` and `true_peak` checks are the only measure of the finished mix.

| Check | Passes when | Kind |
|---|---|---|
| Export loudness | `loudness` passed: -14 LUFS within 1 (sound only: -16); `speech_loudness` passed; `render.loudness.plain_gain` true | check |
| True peak | `true_peak` at or under -1 dBTP | check |
| Clean-up by source | every clip of one source has the same `voice` (`status`); `voice` mode only where its reason names a distracting sound between words | check |
| Voices | every source within 1 LU of the main speaker by arithmetic (2 at most) | band |
| Level by source | every piece of one clip has the same `gain_db`, apart from a piece whose reason names a phrase; no `gain` changed on a piece that meets its neighbour inside a sentence | check |
| Clipping | no source with a raw true peak at or above -0.5 dBTP, unless its clipped words were replaced or named | check |
| Holes | no gap, freeze frame or silenced stretch (`side --side sound`) under talk without a bed playing over it | check |
| Crossfade | `audio_settings.crossfade_frames` 2 to 4 | band |
| J and L cuts | at a cut between two speakers, the J or L cut's seconds are no longer than the pause on that side, so no words overlap | check |
| Bed level | every bed 16 to 20 dB under the voice in the pauses by arithmetic, dipped (-10 to -18) or steady by choice | band |
| Music where it's wanted | none under holds, conversation or testimony; changes on section starts (`editing-taste` review) | check |
| Edges | every placed sound has a fade in and a fade out of 0.01 s or more; none runs past `plays_to` without a fade out ending there | check |
| Stretches without speech | each a second or more is near the talk's level or 8 LU or more under it, never louder than the talk (arithmetic) | band |
| Key moments | each planned moment has the song's own drop, a stepped-down bed or a stop before it (music, Before a key moment) | check |
| Effects | only when chosen; each on a planned moment, within a frame; dipped or 15 dB under the voice while words play; at most two on a moment | check |
| Effects on a phone | each effect chosen for its mid-range sound, not a deep boom alone | check |
| Ambience | none under talk unless the person chose it; under pictures, at least 15 dB under any voice over it | check |
| No effects on the voice | no change to how the voice itself sounds that the person didn't ask for | check |

A check that fails is fixed, or named in the hand-over with its reason. A band that fails is fixed unless the person chose otherwise. Every "arithmetic" row is an estimate: say so when it is close to its edge.

## Ask the person to listen

Numbers can't hear the mix. In the hand-over message, ask the person to listen, on a phone speaker at low volume first, then on earbuds, to:
- the first 10 seconds (the bed's entrance, the first words);
- one sentence from each speaker or source, back to back: the same loudness, a similar tone;
- each clip you cleaned: the room still there, the words not thinned;
- each cut between sources, each silenced stretch, freeze frame or gap: no jump, click or drop to silence;
- the loudest stretch of music and each effect: no word lost under it;
- what you couldn't measure and suspect (echo, hiss, harsh s sounds, crackle), with times.

Give times in the finished video for each.

## Hand over

In the message to the person, one line each:
- per source: its clean-up and level change, with the reason ("camera mic: noise taken out, +3 dB to match the USB mic");
- what you left as recorded on purpose, and why;
- the music: its level against the voice, the dip, and how each key moment is set up;
- effects and ambience, only if used: how many and where;
- what can't be fixed here, and what would fix it next time (a closer mic, a quieter room, a lower recording level, a pop filter);
- which choices were defaults, named, so the next video can differ.

When a note from the person would apply to every video ("never clean my podcast mic", "music quieter"), offer to add it to their editing preferences.

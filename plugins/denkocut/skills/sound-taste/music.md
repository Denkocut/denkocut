# Music and sound effects under speech

How loud music and effects sit against the voice, how they dip, fade, start and stop. Whether there is music at all, and where it goes in and out (holds, section starts, dead stops, music out for what matters), is `editing-taste`'s "Sound and music"; follow it first, then this. Work on the music only once the voice is cleaned and levelled.

## The bed

1. **Pick the quiet part for talk.** `music --media <m>`: under talking, use stretches whose `sections[].level` is `quiet` or `medium` with low `intensity`; keep `full` sections for stretches nobody speaks over. A song with a singer is for stretches without speech; ask when you can't tell.
2. **Place and set its level.** `place --media <m> --track a2 --at <s> --length <s>` starts it at -18 dB. Work out where it sits against the voice (SKILL.md, Measuring) and set `gain --item <id> --db <level>` so the bed is 16 to 20 dB under the voice in the pauses (13.5 to 24). Then `gain --item <id> --duck -12` (-10 to -18), which takes it further under while words play and brings it back up in pauses of a second or more. A steady bed with no dip stays 16 to 20 dB under throughout, never closer than 15. Done when every bed under talk is in band and dipped, or steady by choice.
3. **A deep voice and a bass-heavy song** compete in the lows: take the bed 2 to 3 dB further down, or a lighter section.
4. **Fades on every edge.** In and out as `editing-taste` says (in 0.3 s, out 1.2 s: `gain --item <id> --fade-in 0.3 --fade-out 1.2`). A bed that opens the video fades in over 0.5 to 1 s, unless it starts on a downbeat with the picture. A song that ends with the video ends on a downbeat with a fade out of 1 to 1.5 s; `music --item <id>`'s `on_timeline.plays_to` says where the export will stop it.
5. **Stretches without speech.** An intro, an outro or a bridge of music alone is full or empty: near the talk's level (within about 3 LU under) or at least 8 LU under it, never louder than the talk for more than a moment. For a full one, `split --item <id> --at <where talk starts>` and give the wordless part its own `--db`, with the split on a downbeat (`on_timeline.downbeats`) so the change falls with the music.

## Before a key moment

The moments come from `editing-taste` (the peak, a reveal, the key number, the call to action), at most one to three a video. For each, make room so the moment lands from something quieter:
1. **Let the song do it.** Line the song up so a drop or a quiet stretch comes just before the moment and the song takes off on it: place it with `--from <takes_off - seconds of build-up>` as the agent guide's "Land the takeoff on a moment" says, then check `music --item <id>`'s `on_timeline.takes_off` and `drops`.
2. **Or step the bed down.** `split --item <id> --at <moment - 2>` and `--at <moment>`, then `gain --item <the middle part> --db <its level minus the step>` (a step of about 10 dB before a reveal in a launch video, 3 to 6 in a calm one), each split on a downbeat (`on_timeline.downbeats`) so the step falls with the music.
3. **Or stop it,** as `editing-taste` Sound and music 2 and 8 say (a hole or a dead stop).
Done when each moment has one of the three, named in its reason, and the moment itself is at least about 15 dB above what plays just before it (arithmetic).

## Sound effects, only when chosen

The default is none. When the brief or the person asks for them:
1. **Moments first.** Effects go only on the planned moments: a title, a logo, a reveal, a stat landing, a run of shots without speech. Read the song first: where `on_timeline.rises`, `drops` or `takes_off` already falls on the moment (within about half a second), add nothing; the music is doing it.
2. **One effects track:** `place --media <sound> --track new --at <s>` for the first, then `--track <that track's id>`, apart from the music.
3. **Land it on the frame.** A hit's file usually starts on its attack: `--at <the moment>`. A riser usually peaks at its end: `--at <the moment - its length>`, with the hit as a second item on the moment. A whoosh over a cut peaks on the cut. You can't see where a file peaks, so name each moment for the person to listen to. Within one frame.
4. **Set it against the voice.** Start from the default -18 dB. While words play, 15 dB or more under the voice, or `gain --item <id> --duck -12`. In a stretch without speech, its peak no louder than the voice. Lower an effect that carries its own background noise (`--db -6` more, or a shorter `--length`) so two rooms don't pile up.
5. **Fade both ends without eating the hit:** `gain --item <id> --fade-in 0.01 --fade-out <its tail>`; a riser or ambience can fade in longer.
6. **Heard on a phone.** Choose sounds with mid-range in them (a click, a knock, a swish), not only a deep boom, which a phone barely plays. At most two sounds on one moment, only one of them deep. One sound per event: where the footage has its own sound, use it (`insert` with its sound, `editing-taste` Pace 3) instead of adding another.
7. **Sparing.** A few a video; whooshes on no more than about one cut in three of a run of shots without speech.
Done when each effect sits on a planned moment, within a frame, in band, faded at both ends.

## Ambience, only when chosen

The voice's own room is the only background under talk. Under a stretch of pictures without speech, an ambience that belongs to the shot (a street, an office, a workshop) can come in with the shot and leave with it: `place --media <m> --track <its track> --at <shot start - 0.5> --length <shot + 1>`, `gain --item <id> --fade-in 0.5 --fade-out 1 --duck -12`. `music --media <m>`'s `energy_per_second` shows whether it moves or is a flat loop. Done when every added ambience stays at least 15 dB under the voice wherever words play over it.

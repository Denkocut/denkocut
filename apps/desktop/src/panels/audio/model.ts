// SPDX-License-Identifier: AGPL-3.0-only

import { z } from "zod";
import type { Clip } from "../../engine";
import type { MixFlag } from "../../engine/mix";
import type { TimelineV2 } from "../../engine/timeline";
import { baseName, clockShort } from "../../lib/format";
import { pieceOf } from "../../state/selection";
import type { Selection } from "../../state/store";

const MeasuredSchema = z.object({
  speech_lufs: z.number().nullish(),
  room_lufs: z.number().nullish(),
  voice_over_room_db: z.number().nullish(),
  loudness_lufs: z.number().nullish(),
});

const ClipSoundSchema = MeasuredSchema.extend({
  media: z.string(),
  true_peak_dbtp: z.number().nullish(),
  may_clip: z.boolean().catch(false),
  channels: z.number().nullish(),
  stereo: z.object({ left_db: z.number(), right_db: z.number(), alike: z.number(), differ: z.boolean() }).nullish(),
  cleaned: MeasuredSchema.nullish(),
});

export const SoundReportSchema = z.object({ clips: z.array(ClipSoundSchema) });
export type ClipSound = z.infer<typeof ClipSoundSchema>;

export type Clean = "off" | "light" | "strong";
export type Tone = "off" | "auto";
export type Even = "off" | "light" | "medium";

export interface Voice {
  media: string;
  file: string;
  clean: Clean;
  /** The kind of cleanup to keep when only the strength changes. */
  mode: "noise" | "voice";
  level: number;
  channel: "left" | "right" | null;
  tone: Tone;
  even: Even;
}

export function voices(clips: readonly Clip[], order: readonly string[]): Voice[] {
  const rank = (id: string) => {
    const i = order.indexOf(id);
    return i < 0 ? order.length : i;
  };
  return clips
    .filter((c) => c.in_edit && c.kind !== "image" && (c.words ?? 0) > 0)
    .sort((a, b) => rank(a.id) - rank(b.id))
    .map((c) => ({
      media: c.id,
      file: baseName(c.file),
      clean: c.voice ? (c.voice_strength ?? "strong") : "off",
      mode: c.voice ?? "noise",
      level: c.level_db ?? 0,
      channel: c.channel ?? null,
      tone: c.voice_tone ?? "off",
      even: c.voice_even ?? "off",
    }));
}

/** Rooms quieter than this are digital silence: a noise gate or a generated voice. */
const SILENT = -90;
/** A voice less than this far above its room (dB) sounds noisy: Clean helps. */
const NOISY = 20;

const MINUS = "−";
const num = (v: number, digits = 1) => {
  const n = Number(v.toFixed(digits));
  return `${n < 0 ? MINUS : ""}${Math.abs(n).toFixed(digits)}`;
};
export const lufs = (v: number) => `${num(v)} LUFS`;
export const decibels = (v: number) => `${v > 0 ? "+" : ""}${num(v)} dB`;

export function summary(sound: ClipSound | undefined): string | null {
  if (!sound) return null;
  const speech = sound.cleaned?.speech_lufs ?? sound.speech_lufs;
  return speech == null ? "No speech measured" : `Voice ${lufs(speech)}`;
}

export function details(sound: ClipSound): { label: string; value: string; warn?: boolean }[] {
  const out: { label: string; value: string; warn?: boolean }[] = [];
  const shown = sound.cleaned ?? sound;
  if (shown.speech_lufs != null) out.push({ label: "Voice", value: lufs(shown.speech_lufs) });
  if (shown.room_lufs != null) out.push({ label: "Room, between words", value: shown.room_lufs < SILENT ? "Silent" : lufs(shown.room_lufs) });
  if (shown.voice_over_room_db != null && shown.room_lufs != null && shown.room_lufs >= SILENT) {
    const noisy = shown.voice_over_room_db < NOISY;
    out.push({ label: "Voice above the room", value: `${num(shown.voice_over_room_db, 0)} dB${noisy ? ", noisy" : ""}`, warn: noisy });
  }
  if (sound.true_peak_dbtp != null) out.push({ label: "Loudest peak", value: sound.may_clip ? `${decibels(sound.true_peak_dbtp)}, may clip` : decibels(sound.true_peak_dbtp), warn: sound.may_clip });
  if (sound.stereo) out.push({ label: "Left and right", value: `${decibels(sound.stereo.left_db)}, ${decibels(sound.stereo.right_db)}` });
  return out;
}

export const twoMics = (sound: ClipSound | undefined) => sound?.stereo?.differ === true;

/** Quietest to loudest voice in dB, each with its own level added. */
export function spread(list: readonly Voice[], sounds: ReadonlyMap<string, ClipSound>): number | null {
  const levels = list.flatMap((v) => {
    const s = sounds.get(v.media);
    const speech = s?.cleaned?.speech_lufs ?? s?.speech_lufs;
    return speech == null ? [] : [speech + v.level];
  });
  if (levels.length < 2) return null;
  return Math.max(...levels) - Math.min(...levels);
}

export interface PlacedSound {
  id: string;
  file: string;
  track: string;
  gain: number;
  dips: boolean;
}

export function placedSounds(timeline: TimelineV2): PlacedSound[] {
  return timeline.tracks
    .filter((t) => !t.main)
    .flatMap((t) =>
      t.items
        .filter((i) => i.media_kind === "audio")
        .sort((a, b) => a.out_start - b.out_start)
        .map((i) => ({ id: i.id, file: baseName(i.file), track: t.name, gain: i.gain_db + i.level_db, dips: i.duck_db < 0 })),
    );
}

export interface Spot {
  start: number;
  end: number;
  select: Selection;
}

export function placesOf(timeline: TimelineV2, media: string): Spot[] {
  const pieces = timeline.segments
    .filter((s) => s.kind !== "gap" && s.media_id === media)
    .map((s) => ({ start: s.out_start, end: s.out_end, select: pieceOf(s) }));
  const placed = timeline.tracks
    .filter((t) => !t.main)
    .flatMap((t) => t.items.filter((i) => i.media_id === media).map((i): Spot => ({ start: i.out_start, end: i.plays_to ?? i.out_end, select: { kind: "placed", id: i.id } })));
  return [...pieces, ...placed].sort((a, b) => a.start - b.start);
}

/** "6 pieces · 0:00–0:11" */
export function whereText(places: readonly Spot[]): string | null {
  if (places.length === 0) return null;
  const from = clockShort(places[0]!.start);
  const to = clockShort(Math.max(...places.map((p) => p.end)));
  const count = new Intl.PluralRules("en").select(places.length) === "one" ? "1 piece" : `${places.length} pieces`;
  return from === to ? `${count} · ${from}` : `${count} · ${from}–${to}`;
}

export function nextPlace(places: readonly Spot[], now: number): Spot | null {
  return places.find((p) => p.start > now + 0.01) ?? places[0] ?? null;
}

export function flagText(flag: MixFlag): { title: string; meta: string } {
  const at = flag.to - flag.from < 0.5 ? clockShort(flag.from) : `${clockShort(flag.from)}–${clockShort(flag.to)}`;
  const db = `${num(flag.db)} dB`;
  switch (flag.kind) {
    case "quiet_words":
      return { title: "Quiet line", meta: `${at} · ${db} under the talk` };
    case "music_close":
      return { title: "Music close to the voice", meta: `${at} · ${db} under the voice` };
    case "loud_stretch":
      return { title: "Louder than the talk", meta: `${at} · ${db} over the talk` };
    case "hole":
      return { title: "Background drops out", meta: `${at} · ${db} under the room` };
    case "jump_at_cut":
      return { title: "Background jumps at a cut", meta: `${at} · ${db} step` };
    default:
      return { title: "Worth a listen", meta: at };
  }
}

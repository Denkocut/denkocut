// SPDX-License-Identifier: AGPL-3.0-only

import { z } from "zod";
import { run, type Target as Shape } from "../engine";

/** A clip's look (`transform`): percent of the frame, degrees, percent, a blend mode. */
const TransformValuesSchema = z.object({
  x: z.number().nullish(),
  y: z.number().nullish(),
  scale: z.number().nullish(),
  rotation: z.number().nullish(),
  opacity: z.number().nullish(),
  crop: z.object({ left: z.number().nullish(), right: z.number().nullish(), top: z.number().nullish(), bottom: z.number().nullish() }).nullish(),
  blend: z.string().nullish(),
});
/** Keyframes are in output seconds. */
const transformFields = {
  transform: TransformValuesSchema.nullish().catch(null),
  keyframes: z.array(z.object({ at: z.number(), values: TransformValuesSchema })).nullish().catch(null),
  /** `grade` is read loosely by panels/color/model.ts. */
  graded: z.boolean().nullish().catch(null),
  grade: z.unknown().optional(),
};

const PlacedSchema = z.object({
  ...transformFields,
  reverse: z.boolean().nullish(),
  ramp: z.object({ from: z.number(), to: z.number() }).nullish(),
  smooth: z.boolean().nullish(),
  keep_pitch: z.boolean().nullish(),
  id: z.string(),
  track: z.string(),
  /** A graphic (`kind: "graphic"`) has no media: these arrive null, and it reads as a still on its video track. */
  media_id: z.string().nullish().transform((v) => v ?? ""),
  file: z.string().nullish().transform((v) => v ?? ""),
  media_kind: z.enum(["video", "audio", "image"]).nullish().transform((v) => v ?? "image"),
  /** "graphic" for a graphic the engine draws. Its `graphic` is read by src/graphics and the B-roll panel. */
  kind: z.string().nullish(),
  graphic: z.unknown().optional(),
  src_in: z.number(),
  length: z.number(),
  gain_db: z.number(),
  /** Its clip's own level in dB (`gain --media`), played on top of `gain_db`. */
  level_db: z.number().default(0),
  /** A sound's fade up from silence at its start, and down before it stops playing, in seconds. */
  fade_in: z.number().default(0),
  fade_out: z.number().default(0),
  /** How far it dips while the main video's words play, in dB (negative; 0 doesn't). */
  duck_db: z.number().default(0),
  speed: z.number().default(1),
  out_start: z.number(),
  /** Where its whole length ends, past the end of the main video if it runs on. */
  out_end: z.number(),
  /** Where it stops playing when that's before `out_end`: the end of the main video. */
  plays_to: z.number().nullish(),
  status: z.enum(["applied", "proposed"]),
  levels: z.array(z.number()).optional(),
});

const TrackSchema = z.object({
  id: z.string(),
  kind: z.enum(["video", "audio"]),
  name: z.string(),
  label: z.string(),
  main: z.boolean(),
  hidden: z.boolean(),
  muted: z.boolean(),
  locked: z.boolean(),
  accepts: z.array(z.enum(["video", "audio", "image"])),
  items: z.array(PlacedSchema),
});

/** Tracks every project starts with, for recordings made before tracks existed. */
const DEFAULT_TRACKS: z.infer<typeof TrackSchema>[] = [
  { id: "v2", kind: "video", name: "V2", label: "Overlay", main: false, hidden: false, muted: false, locked: false, accepts: ["video", "image"], items: [] },
  { id: "v1", kind: "video", name: "V1", label: "Main", main: true, hidden: false, muted: false, locked: false, accepts: ["video"], items: [] },
  { id: "a1", kind: "audio", name: "A1", label: "Voice", main: true, hidden: false, muted: false, locked: false, accepts: [], items: [] },
  { id: "a2", kind: "audio", name: "A2", label: "Music", main: false, hidden: false, muted: false, locked: false, accepts: ["audio"], items: [] },
];

/** The boxed style's colours until someone picks others: 65% black, white. */
export const BOX_COLOR = "#000000a6";
export const BOX_TEXT_COLOR = "#ffffff";

const OLD_STYLES: Record<string, string> = { bold: "outline", clean: "shadow", minimal: "shadow" };

const CaptionSettingsSchema = z.object({
  enabled: z.boolean(),
  style: z.preprocess((v) => OLD_STYLES[String(v)] ?? v, z.enum(["outline", "shadow", "boxed", "highlight", "keywords"]).catch("outline")),
  /** "middle" is only kept from older projects; the panel offers the others. */
  position: z.enum(["under-face", "top", "middle", "bottom"]).catch("under-face"),
  /** 0: lines wrap as needed (the default). */
  lines: z.union([z.literal(0), z.literal(1), z.literal(2)]).catch(0),
  case: z.enum(["spoken", "upper"]).catch("spoken"),
  size: z.number().catch(100),
  highlight_word: z.boolean().catch(false),
  highlight_color: z.enum(["yellow", "white", "green", "cyan"]).catch("yellow"),
  follow_transcript: z.boolean().catch(true),
  /** Burned into 16:9 video too; 9:16 shows them whenever they're on. */
  horizontal: z.boolean().catch(true),
  /** Where captions sit on 16:9 and on vertical video, set by dragging them in the preview: their middle, in percent of the frame's height from the top. 0 follows `position`. */
  place_horizontal: z.number().catch(0),
  place_vertical: z.number().catch(0),
  /** The boxed style's box and text: "#rrggbb", or "#rrggbbaa" to see through. */
  box_color: z.string().catch(BOX_COLOR),
  box_text_color: z.string().catch(BOX_TEXT_COLOR),
  /** Words marked for emphasis: "#rrggbb", or "" for the brand kit's first colour. */
  emphasis_color: z.string().catch(""),
  font: z.enum(["default", "brand"]).catch("default"),
  max_words: z.number(),
});
export type CaptionSettings = z.infer<typeof CaptionSettingsSchema>;
export type CaptionStyle = CaptionSettings["style"];

export const TimelineV2Schema = z.object({
  duration: z.number(),
  fps: z.number(),
  levels_per_second: z.number(),
  segments: z.array(
    z.object({
      /** "piece" (footage), "gap" (black and silence, left by Delete) or "freeze" (one frame held for `seconds`). */
      kind: z.enum(["piece", "gap", "freeze"]).catch("piece").default("piece"),
      /** A gap has no media: these arrive empty or not at all. */
      media_id: z.string().default(""),
      file: z.string().default(""),
      src_start: z.number().default(0),
      src_end: z.number().default(0),
      out_start: z.number(),
      out_end: z.number(),
      speed: z.number().default(1),
      /** Freeze frames: how long the frame is held. */
      seconds: z.number().nullish(),
      reverse: z.boolean().nullish(),
      ramp: z.object({ from: z.number(), to: z.number() }).nullish(),
      smooth: z.boolean().nullish(),
      keep_pitch: z.boolean().nullish(),
      /** Volume change in dB (`gain` command). */
      gain_db: z.number().nullish(),
      /** Its clip's own level in dB (`gain --media`), played on top of `gain_db`. */
      level_db: z.number().nullish(),
      ...transformFields,
      /** Output-time stretches with the picture blanked or the sound silenced. */
      picture_off: z.array(z.tuple([z.number(), z.number()])).default([]),
      sound_off: z.array(z.tuple([z.number(), z.number()])).default([]),
      levels: z.array(z.number()).default([]),
      /** False for a video with no sound track: nothing of it shows on A1. */
      has_audio: z.boolean().default(true),
      /** Its main face, as fractions of its picture, where `faces` found one: a fill (9:16) export frames the piece on it. */
      face: z.object({ x: z.number(), y: z.number(), w: z.number(), h: z.number() }).nullish(),
    }),
  ),
  cuts: z.array(
    z.object({
      at: z.number(),
      media_id: z.string(),
      removed_by: z.array(z.string()),
      /** The same footage carries on (a split): not a real cut. */
      continuous: z.boolean().default(false),
      /** Seconds of gap before the piece after this cut (black and silence); such a cut takes no transition or J/L cut. */
      gap: z.number().default(0),
      /**
       * `dips`: it renders as a dip to black (asked for, or a dissolve with no footage past the cut).
       * Kinds: "dissolve", "black", "white", "wipe", "push" ("dip" from older engines means "black").
       */
      transition: z
        .object({ kind: z.enum(["dissolve", "dip", "black", "white", "wipe", "push"]).catch("dissolve"), duration: z.number(), dips: z.boolean().default(false) })
        .nullish(),
      audio: z.object({ kind: z.enum(["straight", "j", "l"]).catch("straight"), seconds: z.number().default(0) }).nullish(),
    }),
  ),
  audio_settings: z
    .object({ crossfade_frames: z.number().nullish(), room_tone: z.boolean().nullish() })
    .nullish(),
  markers: z.array(z.object({ id: z.string(), label: z.string(), at: z.number() })).default([]),
  captions: z.object({
    enabled: z.boolean(),
    cues: z.array(
      z.object({
        start: z.number(),
        end: z.number(),
        text: z.string(),
        /** Stable id ("c-m1.w12"), the transcript words it shows, and whether its text was typed by hand. */
        id: z.string().nullish(),
        words: z.array(z.string()).nullish(),
        edited: z.boolean().nullish(),
        /** Moved off a face it would cover: "bottom" or "top" instead of the settings' position. */
        position: z.enum(["bottom", "top"]).nullish(),
        /** Its own place under the speaker's face: its middle, in percent of the frame's height from the top. */
        y: z.number().nullish(),
        /** Which of its shown words are marked for emphasis (0 is the first). */
        emphasis: z.array(z.number()).nullish(),
        /** A phrase graphic shows its words, so the export leaves it out. */
        under_graphic: z.boolean().nullish(),
        /** Breaks set by hand (`caption-break`): a join inside it, or its end after its last word. */
        breaks: z.array(z.object({ word: z.string(), join: z.boolean() })).nullish(),
      }),
    ),
  }),
  captions_settings: CaptionSettingsSchema.nullish(),
  tracks: z.array(TrackSchema).default(DEFAULT_TRACKS),
  hidden: z.array(z.object({ id: z.string(), track: z.string(), reason: z.string(), file: z.string().nullish() })).default([]),
  /** Read by the B-roll panel and the player's graphics. */
  graphics_style: z.unknown().optional(),
  /** Where the main video's words play, for sound that dips under them (`gain --duck`). */
  speech: z.array(z.tuple([z.number(), z.number()])).default([]),
});

export type TimelineV2 = z.infer<typeof TimelineV2Schema>;
export type TrackV2 = z.infer<typeof TrackSchema>;
export type PlacedItem = z.infer<typeof PlacedSchema>;
export type MediaKindName = PlacedItem["media_kind"];

/** The edit as the export of `target` draws it: the shapes differ in their captions' lines and positions and their graphics. */
export async function getTimelineV2(project: string, target: Shape = "16x9"): Promise<TimelineV2> {
  return TimelineV2Schema.parse(await run("timeline", { project, target }));
}

/** `shortened_to`: for `place`, how far the clip was shortened to fit before the next item on its track. */
const EditResult = z.object({
  proposal: z.object({ id: z.string(), summary: z.string(), reason: z.string() }),
  shortened_to: z.number().nullish(),
  /** `transition`: the length it got, and why it's shorter than asked (not enough footage past the cut). */
  seconds_used: z.number().nullish(),
  shortened_because: z.string().nullish(),
});

export type Change = { id: string; reason: string; note?: string };

/** What the edit did that its summary doesn't say. */
export function changeNote(result: z.infer<typeof EditResult>): string | undefined {
  if (result.shortened_to != null) return `It plays ${result.shortened_to.toFixed(1)} s, up to the next item on the track.`;
  if (result.shortened_because) return `Only ${(result.seconds_used ?? 0).toFixed(2)} s of it fits: ${result.shortened_because}.`;
  return undefined;
}

/** Run an engine command as the person's own edit (`--apply`). */
async function edit(name: string, input: Record<string, unknown>): Promise<Change> {
  const result = EditResult.parse(await run(name, { ...input, apply: true }));
  return { id: result.proposal.id, reason: result.proposal.reason, note: changeNote(result) };
}

/** Which clip a tool works on: a piece of the main video (any time inside it) or a placed item. */
export type Target = { at: number } | { item: string };

export const place = (project: string, input: { media?: string; move?: string; track: string; at: number; from?: number; length?: number; reason?: string }) =>
  edit("place", { project, ...input });
export const cutRange = (project: string, input: { media: string; from: number; to: number; reason: string }) => edit("cut", { project, ...input });
export const leaveOut = (project: string, media: string, reason: string) => edit("clip", { project, media, leave_out: true, reason });
export const unplace = (project: string, id: string, closeGap = false) => edit("unplace", { project, id, close_gap: closeGap });
export const split = (project: string, at: number, item?: string) => edit("split", { project, at, item });
export const trim = (project: string, target: Target, edge: "start" | "end", by: number, ripple = false) => edit("trim", { project, ...target, edge, by, ripple });
export const slip = (project: string, target: Target, by: number) => edit("slip", { project, ...target, by });
export const speed = (project: string, target: Target, percent: number) => edit("speed", { project, ...target, percent });
export type TransitionKind = "dissolve" | "black" | "white" | "wipe" | "push";
export const transition = (project: string, input: { action: "add" | "remove"; at: number; kind?: TransitionKind; duration?: number }) =>
  edit("transition", { project, ...input });
export const audioCut = (project: string, input: { at: number; kind: "straight" | "j" | "l"; seconds?: number }) => edit("audio-cut", { project, ...input });
/**
 * `gap` leaves black and silence of the same length (Delete); without it the
 * edit closes up (Shift+Delete). `at` inside a gap closes that gap.
 */
export const deleteEdit = (project: string, input: ({ at: number } | { item: string } | { from: number; to: number }) & { gap?: boolean; reason?: string }) =>
  edit("delete", { project, ...input });
/** `with_words`: a run of transcript words ("m3.w40..m3.w48"). */
export type WithFootage = { with_media: string; with_from: number; with_to: number } | { with_words: string };
export const insert = (project: string, input: { at: number; reason?: string } & WithFootage) => edit("insert", { project, ...input });
export const replace = (project: string, input: { at: number; from?: number; to?: number; reason?: string } & WithFootage) => edit("replace", { project, ...input });
export const freeze = (project: string, at: number, seconds: number) => edit("freeze", { project, at, seconds });
export const marker = (project: string, input: { action: "add"; at: number; label?: string } | { action: "remove"; id: string } | { action: "clear" }) =>
  edit("marker", { project, ...input });
export const side = (project: string, input: { side: "sound" | "picture" | "both"; at: number; off: boolean }) => edit("side", { project, ...input });
export const layout = (project: string, kind: "pip" | "split" | "grid" | "full", items: string[]) => edit("layout", { project, kind, item: items });
/** Clean up a clip's sound: "noise" takes steady noise out, "voice" also quiets it between words, "off" plays it as recorded. */
export const voice = (project: string, media: string, clean: "off" | "noise" | "voice") => edit("voice", { project, media, clean });
/** Punch in or zoom slowly on the piece at `at`, or punch in on every other shot between jump cuts. */
export const zoom = (project: string, input: { at: number; kind: "punch" | "push" | "pull" | "reset" } | { jump_cuts: true }) => edit("zoom", { project, ...input });
/** A placed sound dips `db` (negative) while the main video's words play; 0 stops it. */
export const duck = (project: string, item: string, db: number) => edit("gain", { project, item, duck: db });
export const closeGaps = (project: string, track: string) => edit("close-gaps", { project, track });
export const trackCommand = (
  project: string,
  input: { action: "add"; kind: "video" | "audio" } | { action: "remove"; id: string } | { action: "set"; id: string; hidden?: boolean; muted?: boolean; locked?: boolean },
) => edit("track", { project, ...(input.action === "remove" ? { ...input, with_items: true } : input) });

export async function undoChange(project: string, ids?: string[]): Promise<void> {
  await run("undo", { project, ids: ids ?? [] });
}

export async function redoChange(project: string): Promise<void> {
  await run("redo", { project });
}

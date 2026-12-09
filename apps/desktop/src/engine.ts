// SPDX-License-Identifier: AGPL-3.0-only

import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { z } from "zod";
import { allowProjectFiles, call, inTauri } from "./lib/bridge";

/** Who is acting: recorded in the project history. */
export type Author = "human" | `agent:${string}`;

/** A frame the edit is shown in: the project's two targets, and the Square and Instagram feed presets' shapes. */
export type Target = "16x9" | "9x16" | "1x1" | "4x5";

/** With `autoApply`, the changes it covers are applied as they're made (an agent's mode). */
export async function run(name: string, args: Record<string, unknown>, author: Author = "human", autoApply?: "small" | "all"): Promise<unknown> {
  return call("engine", { name, args, author, autoApply });
}

/** Run an engine command beside the task queue, as the person; its progress lines don't reach the running task's status. */
export async function runInBackground(name: string, args: Record<string, unknown>): Promise<unknown> {
  return call("engine", { name, args, author: "human", background: true });
}

export const ClipSchema = z.object({
  id: z.string(),
  /** As the project records it: relative to the folder, or absolute for a clip from elsewhere. */
  file: z.string(),
  path: z.string(),
  outside_folder: z.boolean(),
  kind: z.enum(["video", "audio", "image"]),
  duration: z.number(),
  size: z.string().nullish(),
  fps: z.number().nullish(),
  in_edit: z.boolean(),
  transcribed: z.boolean(),
  words: z.number().nullish(),
  language: z.string().nullish(),
  /** Seconds of speech the speech check heard (`transcribe --speech-only`); null until checked. Older engines leave it out. */
  speech_seconds: z.number().nullish(),
  warnings: z.array(z.string()),
  /** Its sound plays cleaned up (`voice`): "noise" or "voice". Older engines leave it out. */
  voice: z.enum(["noise", "voice"]).nullish(),
  /** How strongly it's cleaned up, when it is. Older engines leave it out. */
  voice_strength: z.enum(["light", "strong"]).nullish(),
  /** Its voice's Tone and Even out (`voice --tone`, `--even`), when on. Older engines leave them out. */
  voice_tone: z.enum(["auto"]).nullish().catch(null),
  voice_even: z.enum(["light", "medium"]).nullish().catch(null),
  /** Its own level in dB wherever it plays (`gain --media`), and the one mic channel it keeps. Older engines leave them out. */
  level_db: z.number().nullish(),
  channel: z.enum(["left", "right"]).nullish(),
});

const CaptionSettingsSchema = z.object({ enabled: z.boolean(), style: z.string(), max_words: z.number() });

export const StatusSchema = z.object({
  project: z.string(),
  name: z.string(),
  clips: z.array(ClipSchema),
  edit: z.object({
    planned_duration: z.number(),
    segments: z.number(),
    applied_proposals: z.array(z.string()),
    captions: CaptionSettingsSchema,
    clip_order: z.array(z.string()),
    undo: z.string().nullish(),
    redo: z.string().nullish(),
  }),
  pending_proposals: z.number(),
  /** Whether DenkoCut may send stills from this video to agents' AI services. */
  stills_allowed: z.boolean().default(true),
});

const RangeSchema = z.object({ media_id: z.string(), start: z.number(), end: z.number() });

export const ProposalSchema = z.object({
  id: z.string(),
  status: z.enum(["proposed", "applied", "rejected", "undone"]),
  author: z.object({ kind: z.string(), name: z.string() }),
  reason: z.string(),
  summary: z.string(),
  seconds_removed: z.number(),
  proposed_at: z.string(),
  // Optional fields arrive as null when unset (e.g. a captions change that
  // only sets the style).
  operation: z.object({
    type: z.string(),
    ranges: z.array(RangeSchema).nullish(),
    label: z.string().nullish(),
    media_id: z.string().nullish(),
    enabled: z.boolean().nullish(),
    /** `set_word_text`: where the word starts, seconds of its clip. */
    start: z.number().nullish(),
  }),
});

export const WordSchema = z.object({
  id: z.string(),
  start: z.number(),
  end: z.number(),
  text: z.string(),
  kept: z.boolean(),
});

export const MediaWordsSchema = z.object({
  id: z.string(),
  language: z.string().nullish(),
  words: z.array(WordSchema),
});

export const TimelineSchema = z.object({
  duration: z.number(),
  fps: z.number(),
  levels_per_second: z.number(),
  segments: z.array(
    z.object({
      media_id: z.string(),
      file: z.string(),
      src_start: z.number(),
      src_end: z.number(),
      out_start: z.number(),
      out_end: z.number(),
      levels: z.array(z.number()),
    }),
  ),
  cuts: z.array(z.object({ at: z.number(), media_id: z.string(), removed_by: z.array(z.string()) })),
  captions: CaptionSettingsSchema.extend({
    cues: z.array(z.object({ start: z.number(), end: z.number(), text: z.string() })),
  }),
  warnings: z.array(z.string()),
});

export const RenderSchema = z.object({
  output: z.string(),
  srt: z.string().nullish(),
  target: z.string(),
  width: z.number(),
  height: z.number(),
  planned_duration: z.number(),
  seconds_taken: z.number(),
});

export const CheckSchema = z.object({
  passed: z.boolean(),
  integrated_lufs: z.number().nullish(),
  checks: z.array(z.object({ name: z.string(), passed: z.boolean(), severity: z.string(), detail: z.string() })),
});

export type Clip = z.infer<typeof ClipSchema>;
export type Status = z.infer<typeof StatusSchema>;
export type Proposal = z.infer<typeof ProposalSchema>;
export type Word = z.infer<typeof WordSchema>;
export type MediaWords = z.infer<typeof MediaWordsSchema>;
export type Timeline = z.infer<typeof TimelineSchema>;
export type RenderResult = z.infer<typeof RenderSchema>;
export type CheckReport = z.infer<typeof CheckSchema>;

const InitSchema = z.object({ status: StatusSchema });

/** Folders inside it are left alone, and new videos stay out of the main video until someone places them. `fresh` fails on a folder that has anything in it. */
export async function initProject(folder: string, fresh = false): Promise<Status> {
  return InitSchema.parse(await run("init", { folder, new: fresh, leave_out: true })).status;
}

/** The copy refers to the same footage. */
export async function copyProject(project: string, to: string): Promise<{ project: string; status: Status }> {
  return z.object({ project: z.string(), status: StatusSchema }).parse(await run("copy", { project, to }));
}

/** File types the engine reads (its lists in project.rs). */
export const MEDIA_EXTENSIONS = [
  "mp4", "mov", "m4v", "mkv", "webm", "avi", "mts", "m2ts", "wmv",
  "mp3", "wav", "m4a", "aac", "flac", "ogg", "opus",
  "png", "jpg", "jpeg", "webp", "heic",
];

export const AddOutcomeSchema = z.object({ added: z.array(z.string()), skipped: z.array(z.string()) });
export type AddOutcome = z.infer<typeof AddOutcomeSchema>;

export async function getPoster(project: string, media: string): Promise<string> {
  return z.object({ path: z.string() }).parse(await run("poster", { project, media })).path;
}

/** Files are referenced where they are, never copied, and videos stay out of the main video until someone places them. */
export async function addMedia(project: string, paths: string[]): Promise<AddOutcome> {
  return z.object({ outcome: AddOutcomeSchema }).parse(await run("add", { project, paths, leave_out: true })).outcome;
}

/** In the desktop app this also lets the preview load the project's files (see allowProjectFiles), before anything shows them. */
export async function getStatus(project: string): Promise<Status> {
  const status = StatusSchema.parse(await run("status", { project }));
  await allowProjectFiles(status.project, status.clips.map((c) => c.path));
  return status;
}

export async function getProposals(project: string): Promise<Proposal[]> {
  return z.object({ proposals: z.array(ProposalSchema) }).parse(await run("proposals", { project, all: true })).proposals;
}

export async function getWords(project: string): Promise<MediaWords[]> {
  return z.object({ media: z.array(MediaWordsSchema) }).parse(await run("transcript", { project, format: "words" })).media;
}

export async function analyze(project: string): Promise<void> {
  await run("analyze", { project });
}

export async function decide(project: string, verb: "apply" | "reject" | "undo", ids: string[]): Promise<void> {
  await run(verb, { project, ids });
}

export async function revealPath(path: string): Promise<void> {
  await call("reveal_path", { path });
}

export async function onProgress(handler: (line: string) => void): Promise<UnlistenFn> {
  if (inTauri) return listen<string>("engine-progress", (event) => handler(event.payload));
  if (import.meta.env.DEV) return (await import("./dev/mock")).onMockEngineProgress(handler);
  return () => undefined;
}

export async function onBackgroundProgress(handler: (line: string) => void): Promise<UnlistenFn> {
  if (inTauri) return listen<string>("background-progress", (event) => handler(event.payload));
  if (import.meta.env.DEV) return (await import("./dev/mock")).onMockProgress(handler);
  return () => undefined;
}

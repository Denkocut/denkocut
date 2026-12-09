// SPDX-License-Identifier: AGPL-3.0-only
// The run lives here, not in a screen, so it carries on while the person starts
// editing.

import { z } from "zod";
import { create } from "zustand";
import { EditorAgent } from "../agent";
import { isCliChat } from "../agent/agents";
import { runCliAgent, stopCliAgent } from "../agent/cli";
import type { ConvEntry } from "../agent/thread";
import { agentForStudy, connectionFor, useAgent } from "../agent/store";
import { onBackgroundProgress, runInBackground } from "../engine";
import { downloadModel, getTranscription, stopDownload, useTranscription } from "../engine/transcription";
import { call, inTauri } from "../lib/bridge";
import { errorText } from "../state/tasks";
import { toast } from "../ui/Toast";

export type Step =
  | { kind: "waiting" }
  | { kind: "adding"; percent: number | null }
  | { kind: "measuring"; doing: string }
  | { kind: "done" }
  | { kind: "failed"; reason: string };

export interface StudyVideo {
  source: string;
  title: string | null;
  media: string | null;
  step: Step;
}

export type Phase = "idle" | "videos" | "writing" | "done" | "failed" | "stopped";

interface StudyState {
  videos: StudyVideo[];
  phase: Phase;
  writingSince: number | null;
  doing: string | null;
  writer: string | null;
  problem: string | null;
  /** yt-dlp and Deno downloading, in MB, before the first YouTube link. */
  linkTools: { done: number; total: number } | null;
}

export const useStudy = create<StudyState>(() => ({ videos: [], phase: "idle", writingSince: null, doing: null, writer: null, problem: null, linkTools: null }));

const PreferencesSchema = z.object({ set_up: z.boolean(), path: z.string(), body: z.string() });
export type Preferences = z.infer<typeof PreferencesSchema>;

const AddedSchema = z.object({ project: z.string(), added: z.array(z.object({ media: z.string(), title: z.string() })) });
const StudiedSchema = z.object({ project: z.string(), videos: z.array(z.record(z.string(), z.unknown())) });
const FoundSchema = z.object({ found: z.boolean() });
const DoctorSchema = z.object({ yt_dlp: FoundSchema, deno: FoundSchema });

/** The tools the studying agent gets: enough to look and to save, nothing that edits a video. */
const STUDY_TOOLS = ["reference", "shots", "transcript", "editing-preferences"] as const;
const SLUG = "taste-study";

export async function readPreferences(): Promise<Preferences> {
  return PreferencesSchema.parse(await runInBackground("editing-preferences", {}));
}

export async function savePreferences(body: string): Promise<Preferences> {
  return PreferencesSchema.parse(await runInBackground("editing-preferences", { body }));
}

export function splitLinks(text: string): string[] {
  const found = text
    .split(/\s+/)
    .map((t) => t.trim())
    .filter((t) => /^https?:\/\/\S+$/i.test(t));
  return [...new Set(found)];
}

/** The sites a link may be on: YouTube, for now (the engine checks the same). A video anywhere else is added as a file. */
const LINK_HOSTS = new Set(["youtube.com", "www.youtube.com", "m.youtube.com", "youtu.be"]);

/** The engine checks again. */
export function linkProblem(link: string): string | null {
  if (!link.trim()) return null;
  try {
    const url = new URL(link.trim());
    if (url.protocol !== "http:" && url.protocol !== "https:") return "Use a link that starts with https://.";
    if (!LINK_HOSTS.has(url.hostname.toLowerCase())) return "Only YouTube links for now. For a video from anywhere else, choose its file below.";
    return null;
  } catch {
    return "That isn't a link. Copy the video's address from YouTube.";
  }
}

const isLink = (source: string) => /^https?:\/\//i.test(source);

function setVideo(source: string, change: Partial<StudyVideo>): void {
  useStudy.setState((s) => ({ videos: s.videos.map((v) => (v.source === source ? { ...v, ...change } : v)) }));
}

function readProgress(line: string): void {
  const { videos } = useStudy.getState();
  const current = videos.find((v) => v.step.kind === "adding" || v.step.kind === "measuring");
  if (!current) return;
  const download = /^Downloading (\S+) (\d+)%$/.exec(line);
  if (download && download[1] === current.source) {
    setVideo(current.source, { step: { kind: "adding", percent: Number(download[2]) } });
    return;
  }
  if (current.step.kind !== "measuring") return;
  const doing = /^(Finding the cuts|Transcribing|Looking for faces|Measuring the sound)/.exec(line)?.[1];
  if (doing) setVideo(current.source, { step: { kind: "measuring", doing } });
}

/** What was measured, by source: kept so studying again only redoes the ones that failed. */
const measured = new Map<string, Record<string, unknown>>();
let stopWriting: (() => void) | null = null;
/** The run going now, even a stopped one whose engine call hasn't returned: the next waits for it. */
let running: Promise<void> | null = null;
/** Counts runs: a run that isn't the latest, or was stopped, ends at its next step. */
let latest = 0;
let referencesProject: string | null = null;

/** Ones already measured aren't measured again. */
export async function study(sources: string[]): Promise<void> {
  const phase = useStudy.getState().phase;
  if (phase === "videos" || phase === "writing") return;
  const before = running;
  const run = studyAfter(before, sources);
  running = run;
  try {
    await run;
  } finally {
    if (running === run) running = null;
  }
}

async function studyAfter(previous: Promise<void> | null, sources: string[]): Promise<void> {
  const id = ++latest;
  const over = () => id !== latest || useStudy.getState().phase === "stopped";
  const known = new Map(useStudy.getState().videos.map((v) => [v.source, v]));
  useStudy.setState({
    phase: "videos",
    problem: null,
    doing: null,
    writingSince: null,
    videos: sources.map((source) => {
      const before = known.get(source);
      return before && measured.has(source) ? before : { source, title: before?.title ?? null, media: null, step: { kind: "waiting" } };
    }),
  });

  // A stopped run may still be adding a video: let it finish first, so a video is never added twice at once.
  await previous;
  if (over()) return;
  const agent = await agentForStudy();
  if (!agent) {
    useStudy.setState({ phase: "failed", problem: "Connect an AI agent first: it writes your preferences from what DenkoCut measures." });
    return;
  }

  // The videos are transcribed with the person's speech engine: its model first, if it isn't downloaded yet.
  const missingModel = await speechModel();
  if (over()) return;
  if (missingModel) {
    useStudy.setState({ phase: "failed", problem: missingModel });
    return;
  }

  // YouTube links need yt-dlp and Deno: downloaded the first time. If they can't be, each link says why and the files go on.
  const linksBlocked = sources.some((s) => isLink(s) && !measured.has(s)) ? await linkTools() : null;
  if (over()) return;
  if (linksBlocked) {
    for (const source of sources) if (isLink(source) && !measured.has(source)) setVideo(source, { step: { kind: "failed", reason: linksBlocked } });
  }

  const unlisten = await onBackgroundProgress(readProgress);
  try {
    for (const source of sources) {
      if (measured.has(source) || (linksBlocked && isLink(source))) continue;
      if (over()) return;
      try {
        setVideo(source, { step: { kind: "adding", percent: null } });
        const added = AddedSchema.parse(await runInBackground("reference", { action: "add", ...(isLink(source) ? { url: [source] } : { file: [source] }) }));
        const video = added.added[0];
        if (!video) throw new Error("It wasn't added. Try again.");
        referencesProject = added.project;
        setVideo(source, { media: video.media, title: video.title, step: { kind: "measuring", doing: "Finding the cuts" } });
        const studied = StudiedSchema.parse(await runInBackground("reference", { action: "study", media: video.media }));
        const result = studied.videos[0];
        if (!result) throw new Error("It couldn't be measured. Try again.");
        measured.set(source, result);
        setVideo(source, { step: { kind: "done" } });
      } catch (error) {
        setVideo(source, { step: { kind: "failed", reason: errorText(error) } });
      }
    }
  } finally {
    unlisten();
  }
  if (over()) return;

  const results = sources.flatMap((s): Record<string, unknown>[] => {
    const found = measured.get(s);
    return found ? [found] : [];
  });
  if (results.length === 0 || !referencesProject) {
    useStudy.setState({ phase: "failed", problem: "None of the videos could be studied. Each one says why." });
    return;
  }
  await write(agent, referencesProject, results);
}

/**
 * A cloud service with no key isn't stopped here: the videos are measured
 * without their words, and each says so.
 */
async function speechModel(): Promise<string | null> {
  const settings = await getTranscription().catch(() => null);
  const engine = settings?.engines.find((e) => e.id === settings.engine);
  if (!engine?.model || engine.model.found) return null;
  await downloadModel(engine.id, engine.model.bytes);
  const failed = useTranscription.getState().failed;
  if (failed?.engine !== engine.id) return null;
  return failed.stopped ? `The ${engine.name} download was stopped at ${failed.stopped}. Try again to carry on.` : `Couldn't download ${engine.name}: ${failed.error}`;
}

async function linkTools(): Promise<string | null> {
  const found = DoctorSchema.safeParse(await runInBackground("doctor", {}).catch(() => null));
  if (found.success && found.data.yt_dlp.found && found.data.deno.found) return null;
  useStudy.setState({ linkTools: { done: 0, total: 0 } });
  const unlisten = await onBackgroundProgress((line) => {
    const mb = /^Downloading (?:yt-dlp|Deno): (\d+) of (\d+) MB$/.exec(line);
    if (mb) useStudy.setState({ linkTools: { done: Number(mb[1]), total: Number(mb[2]) } });
  });
  try {
    await runInBackground("reference", { action: "setup" });
    return null;
  } catch (error) {
    return `Couldn't download the programs for YouTube links: ${errorText(error)}`;
  } finally {
    unlisten();
    useStudy.setState({ linkTools: null });
  }
}

/** The videos measured so far are kept. */
export function stopStudy(): void {
  const phase = useStudy.getState().phase;
  if (phase !== "videos" && phase !== "writing") return;
  stopWriting?.();
  if (useTranscription.getState().downloading) void stopDownload();
  if (useStudy.getState().linkTools) void call("speech_download_stop");
  useStudy.setState({ phase: "stopped", doing: null });
}

export function toastWhenDone(open: () => void): void {
  const stop = useStudy.subscribe((s) => {
    if (s.phase === "done") {
      stop();
      toast({ text: "Your editing preferences are ready.", action: { label: "Open", run: open } });
    } else if (s.phase === "failed") {
      stop();
      toast({ text: s.problem ?? "Your videos couldn't be studied.", action: { label: "Open", run: open }, sticky: true });
    } else if (s.phase === "stopped" || s.phase === "idle") {
      stop();
    }
  });
}

/** Study the same videos again: the ones measured are kept, the failed ones are tried again, and the agent writes again. */
export function studyAgain(): void {
  void study(useStudy.getState().videos.map((v) => v.source));
}

/** Start over with no videos (measurements of the ones before are kept for this session). */
export function resetStudy(): void {
  if (useStudy.getState().phase === "videos" || useStudy.getState().phase === "writing") return;
  useStudy.setState({ videos: [], phase: "idle", problem: null, doing: null, writingSince: null });
}

export function studyPrompt(project: string, results: Record<string, unknown>[], before: string | null): string {
  return [
    `Write the person's editing preferences from their own videos. They're the reference videos in the DenkoCut project at ${project}; DenkoCut measured how each one is edited:`,
    `<measurements>\n${JSON.stringify(results)}\n</measurements>`,
    `1. Look at the picture: for each video, run \`shots\` with project="${project}" and sheet=true over the opening (its first 30 s in the main video, from in_main_video), a stretch in the middle and the last 20 s. Use \`transcript\` where the words help (how it opens, how it ends).`,
    "2. Write the preferences in plain Markdown under these headings: Pace, Cuts and framing, Captions, B-roll and graphics, Sound and music, Look, Openings and endings, Notes. Each line is a rule another editor could follow, with the number behind it (for example: Cut about every 4 s, faster in the first 30 s). Write only what these videos show, leave out a heading you have nothing for, and say where the videos disagree. Don't name the videos, the person, their channel or any brand.",
    before
      ? `3. They already have preferences:\n<editing-preferences>\n${before}\n</editing-preferences>\nKeep what's there unless these videos clearly show otherwise, and add what's new.`
      : "3. They have no preferences yet.",
    "4. Save them with `editing-preferences`, body set to the whole text. Don't change any video project. Then say in two plain sentences what stands out about how they edit.",
  ].join("\n\n");
}

async function write(agent: NonNullable<Awaited<ReturnType<typeof agentForStudy>>>, project: string, results: Record<string, unknown>[]): Promise<void> {
  useStudy.setState({ phase: "writing", writingSince: Date.now(), doing: null, writer: agent.name, problem: null });
  const before = await readPreferences().catch(() => null);
  const prompt = studyPrompt(project, results, before?.set_up ? before.body : null);
  let failure: string | null = null;
  const onEntry = (entry: ConvEntry) => {
    if (entry.kind === "error") failure = entry.text;
  };
  const onWorking = (label: string | null) => useStudy.setState({ doing: label });

  try {
    if (import.meta.env.DEV && !inTauri) {
      // The browser preview has no agent to run: a recorded one writes sample preferences.
      await (await import("../dev/mock")).mockStudyAgent(onWorking);
    } else if (isCliChat(agent.runtime)) {
      stopWriting = () => stopCliAgent({ project, slug: SLUG });
      const run = await runCliAgent({ slug: SLUG, runtime: agent.runtime, model: agent.model, project }, prompt, onEntry, { onWorking, mode: "review" });
      // eslint-disable-next-line @typescript-eslint/no-unnecessary-condition -- onEntry sets failure while the run awaits, which TypeScript does not follow
      if (run.outcome === "failed" && !failure) failure = "The agent stopped with an error.";
    } else {
      const connection = connectionFor(agent, useAgent.getState().settings);
      if (!connection) throw new Error("Choose a model for your agent first.");
      const controller = new AbortController();
      stopWriting = () => controller.abort();
      const editor = new EditorAgent(project, {
        mode: () => "review",
        author: `agent:${SLUG}`,
        role: () => "Your one job here is to study the person's own videos and save their editing preferences.",
        tools: STUDY_TOOLS,
        onProjectChanged: () => undefined,
        onPreview: () => undefined,
        onEntry,
        onUsage: () => undefined,
        onWorking,
      });
      await editor.send(prompt, connection, false, controller.signal);
    }
  } catch (error) {
    failure = errorText(error);
  } finally {
    stopWriting = null;
  }

  if (useStudy.getState().phase === "stopped") return;
  const after = await readPreferences().catch(() => null);
  const saved = after?.set_up === true && after.body !== (before?.set_up ? before.body : "");
  if (saved) {
    useStudy.setState({ phase: "done", doing: null });
  } else {
    useStudy.setState({
      phase: "failed",
      doing: null,
      problem: failure ? `${agent.name} couldn't finish: ${failure}` : `${agent.name} finished without saving your preferences. Try again.`,
    });
  }
}

// Nothing edits the project locally; every change is an engine command (the
// same ones the CLI and MCP run), then a refresh.

import { getStatus, onProgress, runInBackground, type Status, type Target } from "../engine";
import { ensureSpeechModel, getTranscription, useTranscription } from "../engine/transcription";
import { lookThrough } from "../engine/find";
import { measureMix } from "../engine/mix";
import { findFaces, makeProxies } from "../engine/proxy";
import { getTimelineV2, type Change } from "../engine/timeline";
import { shapeIn } from "../player/shape";
import { call } from "../lib/bridge";
import { toast } from "../ui/Toast";
import { lastFrame, playback } from "./playback";
import { followSelection } from "./selection";
import { useApp } from "./store";
import { transcribeOrder } from "./transcribeOrder";

export function errorText(error: unknown): string {
  const text = (error instanceof Error ? error.message : String(error)).trim();
  if (!text) return "Something went wrong.";
  const first = text.charAt(0).toUpperCase() + text.slice(1);
  return /[.!?:]$/.test(first) || first.includes("\n") ? first : `${first}.`;
}

let queue: Promise<unknown> = Promise.resolve();

/** With `rethrow` the error goes back to the caller instead (a form shows it). */
export function task<T>(label: string, work: () => Promise<T>, options: { rethrow?: boolean } = {}): Promise<T | undefined> {
  const run = async () => {
    useApp.setState({ busy: label, progress: "", error: null });
    try {
      return await work();
    } catch (e) {
      if (options.rethrow) throw e;
      useApp.setState({ error: errorText(e) });
      return undefined;
    } finally {
      useApp.setState({ busy: null, progress: "" });
    }
  };
  const next = queue.then(run, run);
  queue = next.catch(() => undefined);
  return next;
}

let listening = false;

export function listenForProgress(): void {
  if (listening) {
    return;
  }
  listening = true;
  void onProgress((line) => useApp.setState({ progress: line }));
}

/** With their voice cleanup ("m1:noise"), so none is asked twice. */
let proxiesAsked = new Set<string>();

export const TRANSCRIBING = "Transcribing";

/** So a clip it can't transcribe isn't tried again and again. */
let transcribeAsked = new Set<string>();

export function forgetBackgroundJobs(): void {
  proxiesAsked = new Set();
  transcribeAsked = new Set();
  coming = [];
  useApp.setState({ transcriptsPaused: false });
}

let transcribing = false;

let coming: string[] = [];

export const transcriptsComing = (): readonly string[] => coming;

/**
 * The video isn't playing, no task is running, and the person hasn't paused
 * transcripts. Or `stale` says the work isn't wanted any more.
 */
const freeNow = (stale: () => boolean) => stale() || (!playback.playing && !useApp.getState().busy && !useApp.getState().transcriptsPaused);

function free(stale: () => boolean): Promise<void> {
  const ready = () => freeNow(stale);
  if (ready()) return Promise.resolve();
  return new Promise((resume) => {
    const check = () => {
      if (!ready()) return;
      stopApp();
      stopPlayback();
      resume();
    };
    const stopApp = useApp.subscribe(check);
    const stopPlayback = playback.subscribe(check);
  });
}

/**
 * One clip at a time, below normal priority, waiting while the video plays, a
 * task runs or the person paused it, so it never slows editing. Only with an
 * engine on this computer: a cloud service sends nothing until someone asks
 * (Transcribe).
 */
async function ensureTranscripts(): Promise<void> {
  const { project, status, timeline, busy } = useApp.getState();
  if (!project || !status || transcribing || busy === TRANSCRIBING) return;
  const asked = transcribeAsked;
  const wanted = transcribeOrder(status.clips, timeline).filter((c) => !asked.has(c.id));
  if (wanted.length === 0) return;
  for (const c of wanted) asked.add(c.id);
  const settings = await getTranscription().catch(() => null);
  let engine = settings?.engines.find((e) => e.id === settings.engine);
  if (!engine || engine.cloud || asked !== transcribeAsked) return;
  if (engine.model && !engine.model.found) {
    transcribing = true;
    // On failure the Transcript panel's Transcribe tries again and says why.
    const problem = await ensureSpeechModel().finally(() => (transcribing = false));
    const after = useTranscription.getState().settings;
    engine = after?.engines.find((e) => e.id === after.engine);
    if (problem || !engine) return;
  }
  if (!engine.ready || asked !== transcribeAsked) return;
  const stale = () => asked !== transcribeAsked || useApp.getState().project?.path !== project.path;
  transcribing = true;
  coming = wanted.map((c) => c.id);
  try {
    for (const c of wanted) {
      // The pill says "Transcribing" from one clip to the next, without
      // blinking, and only while it really waits does it stop.
      if (!freeNow(stale)) {
        useApp.setState({ transcribingInBackground: false });
        await free(stale);
      }
      if (stale()) return;
      useApp.setState({ transcribingInBackground: true });
      try {
        await runInBackground("transcribe", { project: project.path, media: c.id, speech_only: true, low_priority: true });
      } catch {
        // The Transcript panel offers Transcribe, which shows why.
      }
      coming = coming.filter((id) => id !== c.id);
      // Each transcript shows as soon as it's made.
      if (!stale()) await refresh();
    }
  } finally {
    transcribing = false;
    coming = [];
    useApp.setState({ transcribingInBackground: false });
  }
  // Clips added meanwhile.
  if (!stale()) void ensureTranscripts();
}

/**
 * Each video is asked about once per project, whatever the engine answers;
 * media added while a job runs is picked up when it finishes.
 */
async function ensureProxies(): Promise<void> {
  const { project, status, makingProxies } = useApp.getState();
  if (!project || !status || makingProxies) return;
  const asked = proxiesAsked;
  // A clip whose voice cleanup changed is asked again: its copy carries the cleaned sound.
  const key = (c: (typeof status.clips)[number]) => `${c.id}:${c.voice ?? ""}`;
  const wanted = status.clips.filter((c) => c.kind === "video" && !asked.has(key(c)));
  if (wanted.length === 0) return;
  for (const c of wanted) asked.add(key(c));
  useApp.setState({ makingProxies: true, backgroundStep: "Making preview copies" });
  try {
    const made = await makeProxies(project.path);
    if (asked === proxiesAsked && useApp.getState().project?.path === project.path) {
      useApp.setState({ proxies: { ...useApp.getState().proxies, ...made } });
    }
    // Faces too, on this computer (looked for once per video): a 9:16 export
    // frames each shot on its face, and captions move off a face they'd cover.
    useApp.setState({ backgroundStep: "Finding faces" });
    const faces = await findFaces(project.path).catch(() => false);
    if (faces && asked === proxiesAsked) void refresh();
    // And what's in each shot, so "Find a shot" answers at once.
    useApp.setState({ backgroundStep: "Looking through the shots" });
    await lookThrough(project.path).catch(() => undefined);
  } catch {
    // Playback falls back to the original files.
  } finally {
    useApp.setState({ makingProxies: false, backgroundStep: null });
    void ensureProxies();
  }
}

const MIX_SETTLE = 1500;
let mixTimer: ReturnType<typeof setTimeout> | null = null;
/** The measure running now, and whether a change came in meanwhile. */
let mixRunning = false;
let mixAgain = false;

/**
 * Waits while the video plays or a task runs, like the transcripts, so it
 * never slows editing. The engine keeps each result until the mix changes, so
 * an edit that doesn't touch the sound costs a moment.
 */
function ensureMix(): void {
  if (mixTimer) clearTimeout(mixTimer);
  mixTimer = setTimeout(() => {
    mixTimer = null;
    void measureNow();
  }, MIX_SETTLE);
}

async function measureNow(): Promise<void> {
  if (mixRunning) {
    mixAgain = true;
    return;
  }
  const project = useApp.getState().project;
  if (!project) return;
  const stale = () => useApp.getState().project?.path !== project.path;
  mixRunning = true;
  try {
    await free(stale);
    if (stale()) return;
    useApp.setState({ measuringMix: true });
    const mix = await measureMix(project.path);
    if (!stale()) useApp.setState({ mix });
  } catch {
    // An older engine, or nothing to measure: the preview plays as recorded.
  } finally {
    mixRunning = false;
    useApp.setState({ measuringMix: false });
    if (mixAgain) {
      mixAgain = false;
      void measureNow();
    }
  }
}

// While a pointer is pressed (a drag on the timeline, a scrub in the
// inspector, a colour wheel), a refresh waits for its release, so what's
// being dragged never jumps or disappears under the pointer when an agent
// changes the project meanwhile. Refreshes asked for during the press run
// once, on release.
const pressed = new Set<number>();
let afterRelease: (() => void)[] = [];
let waitingRefresh: Promise<void> | null = null;

function released(): void {
  if (pressed.size > 0) return;
  const waiting = afterRelease;
  afterRelease = [];
  waiting.forEach((resume) => resume());
}

if (typeof window !== "undefined") {
  window.addEventListener("pointerdown", (e) => pressed.add(e.pointerId), true);
  for (const type of ["pointerup", "pointercancel"] as const) {
    window.addEventListener(
      type,
      (e) => {
        pressed.delete(e.pointerId);
        released();
      },
      true,
    );
  }
  // A release outside a window that lost focus never arrives.
  window.addEventListener("blur", () => {
    pressed.clear();
    released();
  });
}

/**
 * If the timeline can't be read, the last one stays on screen and the error
 * shows. During a press it waits for the release.
 */
export function refresh(): Promise<void> {
  if (pressed.size === 0) return refreshNow();
  waitingRefresh ??= new Promise<void>((resume) => afterRelease.push(resume)).then(() => {
    waitingRefresh = null;
    return refreshNow();
  });
  return waitingRefresh;
}

async function refreshNow(): Promise<void> {
  const project = useApp.getState().project;
  if (!project) {
    return;
  }
  // The timeline of the preview's shape. One that follows the footage is
  // known for sure only with this status, so a first look may read it twice.
  const shapeWith = (status: Status | null) => shapeIn({ previewShape: useApp.getState().previewShape, status });
  const timelineOf = (target: Target) =>
    getTimelineV2(project.path, target).then(
      (timeline) => ({ timeline, error: null }),
      (error: unknown) => ({ timeline: null, error }),
    );
  const asked = shapeWith(useApp.getState().status);
  const [status, first] = await Promise.all([getStatus(project.path), timelineOf(asked)]);
  const read = shapeWith(status) === asked ? first : await timelineOf(shapeWith(status));
  const { project: current, playhead, selected, selectedMore, timeline: previous } = useApp.getState();
  const timeline = read.timeline ?? previous;
  const same = current?.path === status.project && current.name === status.name;
  useApp.setState({
    status,
    timeline,
    project: same ? current : { path: status.project, name: status.name },
    selected: timeline ? followSelection(selected, timeline) : null,
    selectedMore: timeline ? selectedMore.flatMap((s) => followSelection(s, timeline) ?? []) : [],
    // A shorter edit pulls the playhead back inside it.
    playhead: timeline ? Math.min(playhead, lastFrame(timeline)) : playhead,
    ...(read.error ? { error: `Couldn't read the timeline. ${errorText(read.error)}` } : {}),
  });
  void ensureProxies();
  void ensureTranscripts();
  ensureMix();
}

/**
 * Notices changes made outside the app (an agent over MCP or the CLI). Every
 * 1.5 s, while the window is visible and no task is running, it compares a
 * cheap fingerprint of the project's files (sizes and modified times, no
 * reading).
 */
export function watchProject(): () => void {
  let last: { path: string; stamp: string } | null = null;
  let checking = false;
  const check = async () => {
    const { project, busy } = useApp.getState();
    if (!project || busy || checking || document.hidden) return;
    checking = true;
    try {
      const stamp = await call<string>("project_stamp", { project: project.path });
      const changed = last !== null && last.path === project.path && last.stamp !== stamp;
      last = { path: project.path, stamp };
      if (changed) await refresh();
    } catch {
      // Best effort: the next check tries again.
    } finally {
      checking = false;
    }
  };
  const timer = window.setInterval(() => void check(), 1500);
  return () => window.clearInterval(timer);
}

/**
 * The edit shows on the timeline and Ctrl+Z undoes it, so there's no toast,
 * unless it did something you couldn't see (a clip shortened to fit).
 */
export async function change(label: string, work: (project: string) => Promise<Change>): Promise<string | undefined> {
  const project = useApp.getState().project;
  if (!project) {
    return undefined;
  }
  return task(label, async () => {
    const done = await work(project.path);
    await refresh();
    if (done.note) {
      toast({ text: `${done.reason}.`.replace(/\.\.$/, ".") + ` ${done.note}` });
    }
    return done.id;
  });
}

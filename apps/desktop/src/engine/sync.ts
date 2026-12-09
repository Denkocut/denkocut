// SPDX-License-Identifier: AGPL-3.0-only
// Syncs run beside the task queue so editing goes on. The version being edited
// is held only while someone works in this window, so an app left open doesn't
// keep others out. Footage moves in a run of its own (`--footage`), so a long
// upload never holds up the edit or lets the hold lapse.

import { z } from "zod";
import { create } from "zustand";
import { onBackgroundProgress, run, runInBackground } from "../engine";
import { makeCopy, useVersions } from "../panels/review/store";
import { useApp } from "../state/store";
import { errorText, refresh } from "../state/tasks";
import { toast } from "../ui/Toast";
import { changedHere, heldBy, SyncStatusSchema, transferLine, UploadPreviewSchema, type SyncStatus, type UploadPreview } from "./syncModel";

export { heldBy, storageLine, syncedLine, uploadAsk, type Hold, type SyncStatus, type UploadPreview } from "./syncModel";

interface SyncState {
  status: SyncStatus | null;
  running: boolean;
  error: string | null;
  /** Why footage didn't move on the last try (storage full, say), until it does. */
  footage: string | null;
}

export const useSync = create<SyncState>(() => ({ status: null, running: false, error: null, footage: null }));

const projectPath = () => useApp.getState().project?.path ?? null;

let lastActive = 0;
const HOLD_WHILE_IDLE_MS = 5 * 60_000;
if (typeof window !== "undefined") {
  for (const type of ["keydown", "pointerdown"] as const) window.addEventListener(type, () => (lastActive = Date.now()), true);
}

async function read(project: string, input: Record<string, unknown> = {}, background = false): Promise<SyncStatus> {
  const args = { project, ...input };
  const status = SyncStatusSchema.parse(await (background ? runInBackground("sync", args) : run("sync", args)));
  if (projectPath() === project) {
    useSync.setState({ status });
    sayWhoHolds(status);
  }
  return status;
}

/** The hold last told about, so each one is said once. */
let toldHold: string | null = null;

function sayWhoHolds(status: SyncStatus): void {
  const { versions, current } = useVersions.getState();
  const hold = heldBy(status, current);
  const key = hold ? `${hold.version}:${hold.user.name}` : null;
  if (!hold || key === toldHold) {
    toldHold = key;
    return;
  }
  toldHold = key;
  const name = versions.find((v) => v.id === hold.version)?.name ?? "this version";
  const taken = new Set(versions.map((v) => v.name.toLowerCase()));
  const base = `${name}, your changes`;
  const copy = [base, ...[2, 3, 4, 5, 6, 7, 8, 9].map((n) => `${base} ${n}`)].find((n) => !taken.has(n.toLowerCase())) ?? `${base} ${Date.now()}`;
  toast({
    text: `${hold.user.name} is editing ${name} on another computer, so changes to it wait until they’re done.`,
    action: { label: "Make my own version", run: () => void makeCopy(copy).catch(() => undefined) },
    sticky: true,
  });
}

let lastSync = 0;

export async function syncNow(): Promise<void> {
  const project = projectPath();
  if (!project || useSync.getState().running) return;
  useSync.setState({ running: true });
  lastSync = Date.now();
  try {
    const version = useVersions.getState().current;
    const working = Date.now() - lastActive < HOLD_WHILE_IDLE_MS;
    const status = await read(project, { now: true, ...(version && working ? { hold: version } : {}) }, true);
    useSync.setState({ error: null });
    const report = status.synced;
    if (report && changedHere(report) && projectPath() === project) await refresh();
    if (report?.moved.length) {
      toast({ text: "Another computer changed this version first, so your changes are in a version of their own now. Nothing was lost.", sticky: true });
    }
    if (report && report.footage_pending > 0) void moveFootage(project);
  } catch (e) {
    useSync.setState({ error: errorText(e) });
  } finally {
    useSync.setState({ running: false });
  }
}

/** After a run that moved nothing (storage full, say), the next waits until footageRestUntil. */
let footageRunning = false;
let footageRestUntil = 0;
const FOOTAGE_REST_MS = 5 * 60_000;

async function moveFootage(project: string): Promise<void> {
  if (footageRunning || Date.now() < footageRestUntil) return;
  footageRunning = true;
  const stop = await onBackgroundProgress((line) => {
    const transfer = transferLine(line);
    if (transfer && projectPath() === project) useApp.setState({ syncing: transfer });
  });
  try {
    const status = await read(project, { footage: true }, true);
    const report = status.synced;
    const moved = (report?.footage_sent.length ?? 0) + (report?.footage_received.length ?? 0);
    if (moved === 0) footageRestUntil = Date.now() + FOOTAGE_REST_MS;
    if (projectPath() === project) {
      useSync.setState({ footage: null });
      if (report?.footage_received.length) await refresh();
    }
  } catch (e) {
    footageRestUntil = Date.now() + FOOTAGE_REST_MS;
    if (projectPath() === project) useSync.setState({ footage: errorText(e) });
  } finally {
    stop();
    footageRunning = false;
    if (projectPath() === project) useApp.setState({ syncing: null });
  }
}

export async function uploadPreview(): Promise<UploadPreview> {
  const project = projectPath();
  if (!project) throw new Error("Open a project first.");
  return UploadPreviewSchema.parse(await run("sync", { project, on: true, dry_run: true }));
}

export async function turnOn(): Promise<void> {
  const project = projectPath();
  if (!project) return;
  await read(project, { on: true });
  void syncNow();
}

export async function removalPreview(): Promise<{ footage_files: number }> {
  const project = projectPath();
  if (!project) throw new Error("Open a project first.");
  const out = z.object({ would_remove: z.object({ footage_files: z.number() }) }).parse(await run("sync", { project, remove: true, dry_run: true }));
  return out.would_remove;
}

/** Takes the project out of the cloud for every computer; this copy stays. */
export async function takeOut(): Promise<void> {
  const project = projectPath();
  if (!project) return;
  await run("sync", { project, remove: true });
  await read(project);
}

let timer: number | null = null;

function stopTimer(): void {
  if (timer !== null) window.clearInterval(timer);
  timer = null;
}

const HIDDEN_EVERY_MS = 2 * 60_000;

function startTimer(): void {
  stopTimer();
  void syncNow();
  timer = window.setInterval(() => {
    if (document.hidden && Date.now() - lastSync < HIDDEN_EVERY_MS) return;
    void syncNow();
  }, 30_000);
}

useSync.subscribe((s, prev) => {
  const on = s.status?.sync != null;
  if (on !== (prev.status?.sync != null)) {
    if (on) startTimer();
    else stopTimer();
  }
});

// Switching versions gives the last one back, so another computer can edit it.
useVersions.subscribe((s, prev) => {
  const project = projectPath();
  if (!project || !useSync.getState().status?.sync || !prev.current || s.current === prev.current) return;
  runInBackground("sync", { project, release: prev.current }).catch(() => undefined);
});

useApp.subscribe((s, prev) => {
  if (s.project?.path === prev.project?.path) return;
  stopTimer();
  toldHold = null;
  footageRestUntil = 0;
  useSync.setState({ status: null, running: false, error: null, footage: null });
  const project = s.project?.path;
  if (project) read(project).catch(() => undefined);
});

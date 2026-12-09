// SPDX-License-Identifier: AGPL-3.0-only
// Read again whenever the project's status changes, so a switch or a copy made
// from the CLI or MCP shows here too. A switch or a copy re-reads everything,
// because every other command acts on the current version.

import { create } from "zustand";
import { run } from "../../engine";
import { useApp } from "../../state/store";
import { errorText, refresh, task } from "../../state/tasks";
import { toast } from "../../ui/Toast";
import { isMissingCommand, VersionsSchema, type Version, type Versions } from "./model";

interface VersionsState {
  versions: Version[];
  current: string | null;
  /** Read for the open project at least once. */
  read: boolean;
  missing: boolean;
  error: string | null;
}

export const useVersions = create<VersionsState>(() => ({ versions: [], current: null, read: false, missing: false, error: null }));

async function version(input: Record<string, unknown>): Promise<Versions> {
  const project = useApp.getState().project;
  if (!project) throw new Error("Open a project first.");
  return VersionsSchema.parse(await run("version", { project: project.path, ...input }));
}

function show(read: Versions): void {
  useVersions.setState({ versions: read.versions, current: read.current, read: true, missing: false, error: null });
}

let seq = 0;

async function load(): Promise<void> {
  if (!useApp.getState().project) return;
  const mine = ++seq;
  try {
    const read = await version({ action: "list" });
    if (mine === seq) show(read);
  } catch (e) {
    if (mine !== seq) return;
    if (isMissingCommand(e)) useVersions.setState({ missing: true, error: null });
    else useVersions.setState({ error: errorText(e) });
  }
}

export function reloadVersions(): void {
  void load();
}

useApp.subscribe((s, prev) => {
  if (s.project?.path !== prev.project?.path) {
    seq += 1;
    useVersions.setState({ versions: [], current: null, read: false, missing: false, error: null });
  }
  if (s.project && s.status && s.status !== prev.status) void load();
});
if (useApp.getState().status) void load();

export function switchVersion(target: Version): Promise<unknown> {
  return task(`Switching to ${target.name}`, async () => {
    show(await version({ action: "switch", id: target.id }));
    await refresh();
    toast({ text: `Switched to ${target.name}. Nothing was lost.` });
  });
}

/** Switches to the copy. Errors go back to the form. */
export async function makeCopy(name: string): Promise<void> {
  const from = useVersions.getState().versions.find((x) => x.current)?.name;
  await task(
    "Making a copy",
    async () => {
      show(await version({ action: "new", name }));
      await refresh();
      toast({ text: from ? `Made a copy of ${from}. You’re working on ${name} now.` : `You’re working on ${name} now.` });
    },
    { rethrow: true },
  );
}

/** Errors go back to the field. */
export async function renameVersion(id: string, name: string): Promise<void> {
  await task("Renaming the version", async () => show(await version({ action: "rename", id, name })), { rethrow: true });
}

// SPDX-License-Identifier: AGPL-3.0-only
// Which change is selected lives here so the panel, the timeline's bands and
// the transport agree. Every decision is an engine command, then a refresh;
// nothing is decided locally.

import { z } from "zod";
import { create } from "zustand";
import { getWords, run, type MediaWords } from "../../engine";
import { movePlayhead, playheadNow } from "../../state/playback";
import { useApp } from "../../state/store";
import { errorText, refresh, task } from "../../state/tasks";
import { toast } from "../../ui/Toast";
import { useAgent } from "../../agent/store";
import { buildRows, ChangeProposalSchema, jumpTarget, type ChangeAuthor, type ChangeProposal, type ChangeRow } from "./model";

interface ChangesState {
  proposals: ChangeProposal[];
  media: MediaWords[];
  read: boolean;
  loading: boolean;
  error: string | null;
  selected: string | null;
  /** A row to focus once it renders. */
  focus: string | null;
  /** A job still running that will land here as a change ("Styling captions"). */
  work: string | null;
  /** "human" or "agent:<slug>"; null for every change. */
  author: string | null;
}

export const useChanges = create<ChangesState>(() => ({
  proposals: [],
  media: [],
  read: false,
  loading: false,
  error: null,
  selected: null,
  focus: null,
  work: null,
  author: null,
}));

export function authorOf(row: ChangeRow): string {
  return row.proposal.author.kind === "human" ? "human" : `agent:${row.proposal.author.name}`;
}

export function filterByAuthor(author: string | null): void {
  useChanges.setState({ author });
}

const ProposalsSchema = z.object({ proposals: z.array(ChangeProposalSchema) });

let seq = 0;
/** So the words are read again only when a transcript changes. */
let wordsFor = "";

async function load(): Promise<void> {
  const { project, status } = useApp.getState();
  if (!project) return;
  const mine = ++seq;
  const key = JSON.stringify([project.path, status?.clips.map((c) => [c.id, c.transcribed, c.words])]);
  useChanges.setState({ loading: true });
  try {
    const [read, media] = await Promise.all([
      run("proposals", { project: project.path, all: true }),
      // Without words the rows still work, just without quotes.
      key !== wordsFor ? getWords(project.path).catch(() => null) : Promise.resolve(null),
    ]);
    if (mine !== seq) return;
    if (media) wordsFor = key;
    useChanges.setState((s) => ({ proposals: ProposalsSchema.parse(read).proposals, media: media ?? s.media, read: true, loading: false, error: null }));
  } catch (e) {
    if (mine === seq) useChanges.setState({ loading: false, error: errorText(e) });
  }
}

export function reloadChanges(): void {
  void load();
}

useApp.subscribe((s, prev) => {
  if (s.project?.path !== prev.project?.path) {
    seq += 1;
    wordsFor = "";
    useChanges.setState({ proposals: [], media: [], read: false, loading: false, error: null, selected: null, focus: null });
  }
  if (s.project && s.status && s.status !== prev.status) void load();
});
// A project already open when this module loads (a dev reload of it) is read now.
if (useApp.getState().status) void load();

let cached: { proposals: ChangeProposal[]; timeline: unknown; rows: ChangeRow[] } | null = null;

function agentName(a: ChangeAuthor): string {
  return useAgent.getState().agents?.find((x) => x.author === `agent:${a.name}`)?.name ?? a.name;
}

function rowsOf(proposals: ChangeProposal[], timeline = useApp.getState().timeline): ChangeRow[] {
  if (cached && cached.proposals === proposals && cached.timeline === timeline) return cached.rows;
  const rows = buildRows(proposals, timeline, agentName);
  cached = { proposals, timeline, rows };
  return rows;
}

export function useChangeRows(): ChangeRow[] {
  const proposals = useChanges((s) => s.proposals);
  const timeline = useApp((s) => s.timeline);
  return rowsOf(proposals, timeline);
}

export function currentRows(): ChangeRow[] {
  return rowsOf(useChanges.getState().proposals);
}

export function selectChange(id: string, options: { seek?: boolean; focus?: boolean } = {}): void {
  useChanges.setState({ selected: id, ...(options.focus ? { focus: id } : {}) });
  const at = currentRows().find((r) => r.id === id)?.at;
  if (options.seek !== false && at != null) movePlayhead(at);
}

export function showChange(id: string): void {
  useApp.getState().setView({ tab: "changes" });
  selectChange(id, { focus: true });
}

export function jumpChange(direction: 1 | -1): void {
  const target = jumpTarget(currentRows(), playheadNow(), direction, useChanges.getState().selected);
  if (target) selectChange(target.id);
  else toast({ text: direction > 0 ? "No change after the playhead." : "No change before the playhead." });
}

export function setChangeWork(label: string | null): void {
  useChanges.setState({ work: label });
}

export type Verb = "apply" | "reject" | "undo";

const LABELS: Record<Verb, string> = { apply: "Accepting the change", reject: "Reverting the change", undo: "Undoing the change" };

export function decide(verb: Verb, id: string): Promise<void> {
  const project = useApp.getState().project;
  if (!project) return Promise.resolve();
  return task(LABELS[verb], async () => {
    await run(verb, { project: project.path, ids: [id] });
    await refresh();
    // The rows (and where each change now sits) are current when this resolves.
    await load();
  }).then(() => undefined);
}

const ApplyAllSchema = z.object({ stale: z.array(z.string()).optional() });

/**
 * Some can stay waiting: one worked out from an edit that has moved on since
 * (the engine won't let it undo a later change), or one the engine turns away.
 */
export function acceptAll(ids?: string[]): Promise<void> {
  const project = useApp.getState().project;
  if (!project) return Promise.resolve();
  return task("Accepting every waiting change", async () => {
    let left = 0;
    let why = "the edit changed after they were made. Ask for them again.";
    if (ids) {
      for (const id of ids) {
        try {
          await run("apply", { project: project.path, ids: [id] });
        } catch (error) {
          if (left === 0) why = errorText(error);
          left += 1;
        }
      }
    } else {
      left = (ApplyAllSchema.parse(await run("apply", { project: project.path, all: true })).stale ?? []).length;
    }
    await refresh();
    if (left > 0) toast({ text: `${left === 1 ? "1 change is" : `${left} changes are`} still waiting: ${why}` });
  }).then(() => undefined);
}

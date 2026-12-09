// SPDX-License-Identifier: AGPL-3.0-only
// What's copied is a reference to a stretch of a file, never footage.

import { place } from "../engine/timeline";
import { baseName, clockShort } from "../lib/format";
import { pastePlan, type Copied } from "../timeline/editPlans";
import { toast } from "../ui/Toast";
import { deleteSelected, insertFootage } from "./edits";
import { playheadNow } from "./playback";
import { findItem } from "./selection";
import { useApp } from "./store";
import { change } from "./tasks";

let copied: Copied | null = null;

export function hasCopied(): boolean {
  return copied !== null;
}

export function copySelection(): void {
  const { selected, timeline } = useApp.getState();
  if (!timeline || !selected) return;
  if (selected.kind === "piece") {
    copied = { media: selected.media, name: baseName(selected.file), kind: "video", track: null, from: selected.from, length: selected.to - selected.from };
  } else if (selected.kind === "placed") {
    const found = findItem(timeline, selected.id);
    if (!found) return;
    const { track, item } = found;
    copied = { media: item.media_id, name: baseName(item.file), kind: item.media_kind, track: track.id, from: item.src_in, length: item.out_end - item.out_start };
  } else {
    return;
  }
  toast({ text: `Copied ${copied.name}. Paste puts it at the playhead.` });
}

/** A main-video piece leaves a gap, as Delete does. */
export function cutSelection() {
  copySelection();
  return copied ? deleteSelected() : Promise.resolve(undefined);
}

/**
 * A placed clip goes back on its own track when it can take it, otherwise on
 * V2 or A2 (see pastePlan).
 */
export async function pasteAtPlayhead(): Promise<void> {
  const { timeline } = useApp.getState();
  if (!copied || !timeline) return;
  const c = copied;
  const plan = pastePlan(c, playheadNow(), timeline);
  if (plan.run === "insert") {
    await insertFootage(plan.at, plan.media, plan.from, plan.to, c.name);
    return;
  }
  const id = await change("Pasting", (project) =>
    place(project, { media: plan.media, track: plan.track, at: plan.at, from: plan.from, length: plan.length, reason: `Pasted ${c.name} at ${clockShort(plan.at)}` }),
  );
  const now = useApp.getState().timeline;
  if (id && now && findItem(now, id)) {
    useApp.setState({ selected: { kind: "placed", id } });
  }
}

// SPDX-License-Identifier: AGPL-3.0-only
// Each runs one engine command as the person's own edit (see change() in
// tasks.ts); the timeline is read back from the engine afterwards.

import {
  audioCut,
  closeGaps,
  deleteEdit,
  duck,
  freeze,
  insert,
  layout,
  marker,
  place,
  redoChange,
  replace,
  side,
  slip,
  speed,
  split,
  trackCommand,
  transition,
  trim,
  undoChange,
  unplace,
  voice,
  zoom,
  type Target,
  type TransitionKind,
  type WithFootage,
} from "../engine/timeline";
import { baseName, clockShort } from "../lib/format";
import { deletePlan } from "../timeline/editPlans";
import { toast, useToasts } from "../ui/Toast";
import { playheadNow } from "./playback";
import { findItem, pieceOf, segmentOf, spanOf, targetOf } from "./selection";
import { useApp } from "./store";
import { change, refresh, task } from "./tasks";

/** Placing is the person's own decision, applied at once. */
export function placeMedia(media: string, track: string, at: number, range?: { from: number; length: number }) {
  return change("Placing", (project) => place(project, { media, track, at, ...range }));
}

export function movePlaced(id: string, track: string, at: number) {
  return change("Moving", (project) => place(project, { move: id, track, at }));
}

/** The rules are in deletePlan (timeline/editPlans.ts). */
export function deleteSelected(close = false) {
  const { selected, timeline: tl } = useApp.getState();
  const plan = deletePlan(selected, close);
  if (!plan) return Promise.resolve(undefined);
  switch (plan.run) {
    case "unplace":
      return plan.closeGap ? unplaceAndCloseGap(plan.id) : unplaceItem(plan.id);
    case "removeMarker":
      return removeMarker(plan.id);
    case "removeTransition":
      return removeTransitionNear(plan.at);
    case "side": {
      const which = plan.side;
      return change(which === "sound" ? "Silencing" : "Blanking", (project) => side(project, { side: which, at: plan.at, off: true }));
    }
    case "delete": {
      if ("from" in plan) {
        const reason = `Closed the gap at ${clockShort(plan.from)}`;
        // Delete at a moment inside a gap closes that gap.
        return change("Closing the gap", (project) => deleteEdit(project, { at: (plan.from + plan.to) / 2, reason }));
      }
      const seg = tl ? segmentOf(tl, selected) : null;
      const name = seg ? baseName(seg.file) : "the clip";
      const where = seg ? ` from ${clockShort(seg.out_start)} to ${clockShort(seg.out_end)}` : "";
      const reason = `Deleted ${name}${where}${plan.gap ? ", leaving a gap" : ""}`;
      return change("Deleting", (project) => deleteEdit(project, { at: plan.at, gap: plan.gap, reason }));
    }
  }
}

/** Its picture goes black and its sound silent, and it keeps its place. Again enables it. */
export function toggleClipEnabled() {
  const { selected, timeline } = useApp.getState();
  if (selected?.kind === "placed") {
    toast({ text: "Only clips in the main video can be disabled. Hide or mute the track, or delete the clip." });
    return Promise.resolve(undefined);
  }
  const seg = timeline ? segmentOf(timeline, selected) : null;
  if (selected?.kind !== "piece" || !seg) return Promise.resolve(undefined);
  const covers = (ranges: [number, number][]) => ranges.reduce((sum, [a, b]) => sum + (b - a), 0) >= seg.out_end - seg.out_start - 0.05;
  const disabled = covers(seg.picture_off) && covers(seg.sound_off);
  return change(disabled ? "Enabling" : "Disabling", (project) => side(project, { side: "both", at: selected.at, off: !disabled }));
}

export function restoreSide(which: "sound" | "picture") {
  const selected = useApp.getState().selected;
  if (selected?.kind !== "piece") return Promise.resolve(undefined);
  return change("Bringing it back", (project) => side(project, { side: which, at: selected.at, off: false }));
}

export function deleteAndCloseGap() {
  return deleteSelected(true);
}

export function dipUnderSpeech(id: string, on: boolean) {
  return change(on ? "Dipping under speech" : "Stopping the dip", (project) => duck(project, id, on ? -12 : 0));
}

export function arrange(kind: "pip" | "split" | "grid" | "full", items: string[]) {
  return change(kind === "full" ? "Back to full frame" : "Laying out", (project) => layout(project, kind, items));
}

export function cleanVoice(media: string, clean: "off" | "noise" | "voice") {
  return change(clean === "off" ? "Putting the sound back" : "Cleaning up the voice", (project) => voice(project, media, clean));
}

export function zoomPiece(at: number, kind: "punch" | "push" | "pull" | "reset") {
  return change("Zooming", (project) => zoom(project, { at, kind }));
}

export function punchInAtJumpCuts() {
  return change("Punching in at jump cuts", (project) => zoom(project, { jump_cuts: true }));
}

export function unplaceAndCloseGap(id: string) {
  return change("Removing", (project) => unplace(project, id, true));
}

export function unplaceItem(id: string) {
  return change("Removing", (project) => unplace(project, id));
}

/** The selected clip's, then V1 (gaps left by Delete), then the first other one that has any. */
export function trackWithGaps(): string | null {
  const { timeline: tl, selected } = useApp.getState();
  if (!tl) return null;
  const mainGaps = tl.segments.some((s) => s.kind === "gap") && !tl.tracks.some((t) => t.id === "v1" && t.locked);
  if (mainGaps && (selected?.kind === "piece" || selected?.kind === "gap" || selected?.kind === "transition")) return "v1";
  const has = (id: string) => {
    const items = (tl.tracks.find((t) => t.id === id)?.items ?? []).filter((i) => i.status === "applied").sort((a, b) => a.out_start - b.out_start);
    let end = items[0]?.out_end ?? 0;
    for (const i of items.slice(1)) {
      if (i.out_start > end + 0.02) return true;
      end = Math.max(end, i.out_end);
    }
    return false;
  };
  const sel = spanOf(tl, selected);
  if (sel && sel.track !== "v1" && has(sel.track)) return sel.track;
  if (mainGaps) return "v1";
  return tl.tracks.find((t) => !t.main && !t.locked && has(t.id))?.id ?? null;
}

export function closeAllGaps() {
  const track = trackWithGaps();
  if (!track) return Promise.resolve(undefined);
  return change("Closing gaps", (project) => closeGaps(project, track));
}

export function splitAt(t: number, item?: string) {
  return change("Splitting", (project) => split(project, t, item));
}

export function splitAtPlayhead() {
  const { selected, timeline } = useApp.getState();
  const playhead = playheadNow();
  const span = spanOf(timeline, selected);
  const item = selected?.kind === "placed" && span && playhead > span.start && playhead < span.end ? selected.id : undefined;
  return splitAt(playhead, item);
}

export function trimClip(target: Target, edge: "start" | "end", by: number, ripple = false) {
  return change("Trimming", (project) => trim(project, target, edge, by, ripple));
}

/** The single-pointer path for dragging an edge. */
export function trimToPlayhead(edge: "start" | "end") {
  const { selected, tool, timeline } = useApp.getState();
  const playhead = playheadNow();
  const target = targetOf(selected);
  const span = spanOf(timeline, selected);
  if (!target || !span) return Promise.resolve(undefined);
  if (playhead <= span.start + 0.001 || playhead >= span.end - 0.001) {
    toast({ text: `Put the playhead inside the clip to trim its ${edge} there.` });
    return Promise.resolve(undefined);
  }
  const by = playhead - (edge === "start" ? span.start : span.end);
  return trimClip(target, edge, by, tool === "ripple");
}

export function slipClip(target: Target, by: number) {
  return change("Slipping", (project) => slip(project, target, by));
}

/** The single-pointer path for slipping. */
export function slipFrames(frames: number) {
  const { selected, timeline } = useApp.getState();
  const target = targetOf(selected);
  if (!target || !timeline) return Promise.resolve(undefined);
  return slipClip(target, frames / timeline.fps);
}

export function openSpeed(): void {
  const { selected, timeline } = useApp.getState();
  const target = targetOf(selected);
  const span = spanOf(timeline, selected);
  if (!target || !span || span.still || !timeline) return;
  const placed = selected?.kind === "placed" ? findItem(timeline, selected.id) : null;
  const label = selected?.kind === "piece" ? baseName(selected.file) : placed ? baseName(placed.item.file) : "the clip";
  useApp.setState({ speedTarget: { label, percent: Math.round(span.speed * 100), length: span.end - span.start, target }, dialog: "speed" });
}

export function setSpeed(target: Target, percent: number) {
  return change("Changing speed", (project) => speed(project, target, percent));
}

export function addTransitionNear(at: number, kind: TransitionKind = "dissolve", duration = 0.5) {
  return change("Adding a transition", (project) => transition(project, { action: "add", at, kind, duration }));
}

export function removeTransitionNear(at: number) {
  return change("Removing the transition", (project) => transition(project, { action: "remove", at }));
}

export function setTransitionNear(at: number, kind: TransitionKind | "none", duration: number) {
  return kind === "none" ? removeTransitionNear(at) : addTransitionNear(at, kind, duration);
}

export function setAudioCutNear(at: number, kind: "straight" | "j" | "l", seconds: number) {
  return change(kind === "straight" ? "Straightening the cut" : kind === "j" ? "Making a J cut" : "Making an L cut", (project) =>
    audioCut(project, { at, kind, ...(kind === "straight" ? {} : { seconds }) }),
  );
}

/** After an insert or replace lands at `at`; the one starting at source time `from` when given. */
function selectPieceAt(media: string, at: number, from?: number): void {
  const segs = (useApp.getState().timeline?.segments ?? []).filter((s) => s.kind !== "gap" && s.media_id === media);
  const seg =
    segs.find((s) => Math.abs(s.out_start - at) < 0.05 && (from === undefined || Math.abs(s.src_start - from) < 0.05)) ??
    (from === undefined ? undefined : segs.find((s) => Math.abs(s.src_start - from) < 0.05));
  if (seg) useApp.setState({ selected: pieceOf(seg) });
}

export async function insertFootage(at: number, media: string, from: number, to: number, name: string) {
  const reason = `Inserted ${name} at ${clockShort(at)}`;
  const id = await change("Inserting", (project) => insert(project, { at, with_media: media, with_from: from, with_to: to, reason }));
  if (id) selectPieceAt(media, at, from);
  return id;
}

export async function replacePiece(at: number, start: number, footage: WithFootage & { media: string }, takeName: string) {
  const { media, ...withFootage } = footage;
  const id = await change("Swapping the take", (project) => replace(project, { at, reason: `Swapped to ${takeName}`, ...withFootage }));
  if (id) selectPieceAt(media, start);
  return id;
}

export function freezeFrame(at: number, seconds = 2) {
  return change("Adding a freeze frame", (project) => freeze(project, at, seconds));
}

export function inspect(): void {
  useApp.getState().setView({ tab: "inspector" });
}

/** Main-video clips play end to end, so they don't nudge. */
export function nudgeSelected(seconds: number) {
  const { selected, timeline: tl } = useApp.getState();
  if (selected?.kind === "piece") {
    toast({ text: "Main-video clips play end to end, so they don't nudge. Drag a clip along V1 to change the order." });
    return Promise.resolve(undefined);
  }
  const span = spanOf(tl, selected);
  if (selected?.kind !== "placed" || !span || !tl) return Promise.resolve(undefined);
  const found = findItem(tl, selected.id);
  const frames = Math.round(Math.abs(seconds) * tl.fps);
  const amount = frames === tl.fps ? "1 second" : frames === 1 ? "1 frame" : `${frames} frames`;
  const reason = `Nudged ${found ? baseName(found.item.file) : "the clip"} ${amount} ${seconds < 0 ? "earlier" : "later"}`;
  const at = Math.max(0, span.start + seconds);
  return change("Nudging", (project) => place(project, { move: selected.id, track: span.track, at, reason }));
}

export function deselect(): void {
  useApp.setState({ selected: null });
}

export function addMarkerAtPlayhead() {
  const at = playheadNow();
  return change("Adding a marker", (project) => marker(project, { action: "add", at }));
}

export function removeMarker(id: string) {
  return change("Removing the marker", (project) => marker(project, { action: "remove", id }));
}

export function clearMarkers() {
  return change("Clearing markers", (project) => marker(project, { action: "clear" }));
}

export function addTrack(kind: "video" | "audio") {
  return change("Adding a track", (project) => trackCommand(project, { action: "add", kind }));
}

export function removeTrack(id: string) {
  return change("Removing a track", (project) => trackCommand(project, { action: "remove", id }));
}

export function setTrack(id: string, flags: { hidden?: boolean; muted?: boolean; locked?: boolean }) {
  return change("Changing a track", (project) => trackCommand(project, { action: "set", id, ...flags }));
}

export async function undo(): Promise<void> {
  const project = useApp.getState().project;
  if (!project || !useApp.getState().status?.edit.undo) return;
  useToasts.getState().dismiss();
  await task("Undoing", async () => {
    await undoChange(project.path);
    await refresh();
  });
}

export async function redo(): Promise<void> {
  const project = useApp.getState().project;
  if (!project || !useApp.getState().status?.edit.redo) return;
  useToasts.getState().dismiss();
  await task("Redoing", async () => {
    await redoChange(project.path);
    await refresh();
  });
}

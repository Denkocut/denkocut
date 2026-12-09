// SPDX-License-Identifier: AGPL-3.0-only
// A slider shows its value while it's dragged (the draft, and the player's
// preview of it) and runs one command when it's let go.

import { create } from "zustand";
import { run, type Author } from "../../engine";
import type { Target } from "../../engine/timeline";
import { previewLook } from "../../player/clipTransforms";
import type { Blend, TransformProp, TransformValues } from "../../player/transform";
import { errorText, refresh, task } from "../../state/tasks";
import { useApp } from "../../state/store";

export type Section = "clip" | "transform" | "speed" | "cut" | "sound";

interface InspectorState {
  /** By control ("x", "percent", "audio_seconds"…), for the clip or cut in `draftFor`. */
  draft: Record<string, number>;
  draftFor: string | null;
  /** Commands this engine doesn't have (an older engine than the app). */
  missing: string[];
  error: { section: Section; text: string } | null;
  cropOpen: boolean;
  /** Move later clips when a speed change makes this one longer or shorter. */
  ripple: boolean;
}

export const useInspector = create<InspectorState>(() => ({ draft: {}, draftFor: null, missing: [], error: null, cropOpen: false, ripple: true }));

const AUTHOR: Author = "human";

const MISSING = /unknown command|isn't available in the browser view/i;

async function act(label: string, section: Section, name: string, input: Record<string, unknown>): Promise<boolean> {
  const project = useApp.getState().project;
  if (!project) return false;
  useInspector.setState({ error: null });
  try {
    await task(
      label,
      async () => {
        await run(name, { project: project.path, ...input, apply: true }, AUTHOR);
        await refresh();
      },
      { rethrow: true },
    );
    return true;
  } catch (e) {
    const text = errorText(e);
    if (MISSING.test(text)) {
      useInspector.setState((s) => ({ missing: s.missing.includes(name) ? s.missing : [...s.missing, name] }));
    } else {
      useInspector.setState({ error: { section, text } });
    }
    return false;
  }
}

export function drag(owner: string, control: string, value: number, look?: { key: string; prop: TransformProp }): void {
  const s = useInspector.getState();
  const draft = s.draftFor === owner ? { ...s.draft, [control]: value } : { [control]: value };
  useInspector.setState({ draft, draftFor: owner });
  if (look) {
    const values: Partial<TransformValues> = {};
    for (const [k, v] of Object.entries(draft)) if (k in LOOK_PROPS) values[k as TransformProp] = v;
    previewLook({ key: look.key, values });
  }
}

const LOOK_PROPS: Record<TransformProp, true> = {
  x: true,
  y: true,
  scale: true,
  rotation: true,
  opacity: true,
  crop_left: true,
  crop_right: true,
  crop_top: true,
  crop_bottom: true,
};

export function settle(control: string): void {
  const s = useInspector.getState();
  const draft = { ...s.draft };
  delete draft[control];
  useInspector.setState({ draft, draftFor: Object.keys(draft).length ? s.draftFor : null });
  if (!Object.keys(draft).some((k) => k in LOOK_PROPS)) previewLook(null);
}

/** With `key`, a keyframe at that output time. */
export async function setLook(target: Target, prop: TransformProp, value: number, key?: number): Promise<void> {
  await act(key === undefined ? "Changing the clip" : "Setting a keyframe", "transform", "transform", { ...target, [prop]: value, key });
  settle(prop);
}

export function setBlend(target: Target, look: string, blend: Blend) {
  previewLook({ key: look, values: {}, blend });
  return act("Changing the blend mode", "transform", "transform", { ...target, blend }).finally(() => previewLook(null));
}

export function toggleKey(target: Target, prop: TransformProp, at: number, value: number, remove: boolean) {
  return remove
    ? act("Removing a keyframe", "transform", "transform", { ...target, remove_key: at, only: [prop] })
    : act("Adding a keyframe", "transform", "transform", { ...target, [prop]: value, key: at });
}

/** `at` is any time inside the clip. */
export async function resetClip(target: Target, at: number, look: boolean, speed: boolean): Promise<void> {
  // With `key`, a reset takes every keyframe away too (the time itself doesn't matter).
  if (look && !(await act("Resetting the clip", "clip", "transform", { ...target, reset: true, key: at }))) return;
  if (speed) await act("Resetting the speed", "clip", "speed", { ...target, percent: 100, ramp_to: 0, reverse: false, smooth: false, keep_pitch: true, ripple: useInspector.getState().ripple });
}

export interface SpeedSettings {
  percent: number;
  rampTo: number | null;
  reverse: boolean;
  smooth: boolean;
  keepPitch: boolean;
}

/** Every setting goes each time, so nothing depends on what the engine keeps. */
export async function setSpeed(target: Target, s: SpeedSettings, control?: string): Promise<void> {
  await act("Changing speed", "speed", "speed", {
    ...target,
    percent: s.percent,
    // 0 takes a ramp away; left out, the engine would keep it.
    ramp_to: s.rampTo ?? 0,
    reverse: s.reverse,
    smooth: s.smooth,
    keep_pitch: s.keepPitch,
    ripple: useInspector.getState().ripple,
  });
  if (control) settle(control);
}

/** `input` is the gain command's: db, fade_in, fade_out or duck. */
export async function setSound(target: Target, input: Record<string, number>, label: string, control?: string): Promise<void> {
  await act(label, "sound", "gain", { ...target, ...input });
  if (control) settle(control);
}

export function addFreeze(at: number) {
  return act("Adding a freeze frame", "speed", "freeze", { at, seconds: 2 });
}

export function setTransition(at: number, kind: "none" | "dissolve" | "black" | "white" | "wipe" | "push", duration: number) {
  // `action` is for engines from before the kinds; newer ones take kind "none" to remove it.
  return act(kind === "none" ? "Removing the transition" : "Changing the transition", "cut", "transition", { at, kind, duration, action: kind === "none" ? "remove" : "add" });
}

export async function setAudioCut(at: number, kind: "straight" | "j" | "l", seconds: number): Promise<void> {
  await act("Changing the sound at the cut", "cut", "audio-cut", { at, kind, seconds: kind === "straight" ? undefined : seconds });
  settle("audio_seconds");
}

export function setCrossfade(frames: number | null) {
  return act("Changing crossfades", "cut", "audio", frames === null ? { no_crossfade: true } : { crossfade_frames: frames });
}

/** One command, so one change in Changes that Ctrl+Z undoes. */
export async function changeTrack(command: string, track: string, input: Record<string, unknown>, label: string, section: Section, control?: string): Promise<void> {
  await act(label, section, command, { track, ...input });
  if (control) settle(control);
}

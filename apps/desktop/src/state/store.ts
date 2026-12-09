// SPDX-License-Identifier: AGPL-3.0-only
// Two kinds of state live here: what the engine says, never edited locally
// (every change is an engine command, then a refresh), and this window's view.
// Playback time is deliberately not here (see playback.ts).

import type { Mix } from "../engine/mix";
import { create } from "zustand";
import type { Status, Target } from "../engine";
import type { TimelineV2 } from "../engine/timeline";
import { loadRecent, type RecentProject } from "../lib/prefs";
import { loadView, saveView, type Sizes, type Tab, type ThemeChoice, type View } from "./prefs";

export type DialogId = "settings" | "shortcuts" | "about" | "newProject" | "saveCopy" | "speed" | "export" | "brandKit" | "share" | "signIn" | "billing" | "editingPreferences" | "invite";

export interface Project {
  path: string;
  name: string;
}

/**
 * A piece of the main video is a kept stretch of one source clip, shown on V1
 * with its sound on A1; `side` is set when only its picture or only its sound
 * is picked.
 */
export type Selection =
  | { kind: "placed"; id: string }
  | { kind: "piece"; media: string; from: number; to: number; file: string; at: number; side?: "picture" | "sound" }
  | { kind: "marker"; id: string; label: string }
  | { kind: "transition"; at: number }
  /** A gap in the main video (black and silence left by Delete), by its output start and end. */
  | { kind: "gap"; from: number; to: number }
  /** Every clip on a track (its header clicked): Color and the Inspector change them all at once. */
  | { kind: "track"; id: string };

export type TimelineTool = "select" | "cut" | "ripple" | "slip";

export type NewProjectStart = { kind: "blank" } | { kind: "folder"; folder: string };

export type SpeedTarget = { label: string; percent: number; length: number; target: { at: number } | { item: string } };

export interface AppState {
  project: Project | null;
  status: Status | null;
  timeline: TimelineV2 | null;
  /** As a sentence ("Opening the folder"). */
  busy: string | null;
  progress: string;
  sharing: string | null;
  syncing: string | null;
  error: string | null;
  recent: RecentProject[];
  /** Media id to file path. */
  proxies: Record<string, string>;
  makingProxies: boolean;
  transcribingInBackground: boolean;
  /** None starts until the person resumes. */
  transcriptsPaused: boolean;
  backgroundStep: string | null;
  /** As an export levels it (engine/mix.ts); null until measured. */
  mix: Mix | null;
  measuringMix: boolean;

  theme: ThemeChoice;
  tab: Tab;
  sizes: Sizes;
  trackHeights: Record<string, number>;
  agentHidden: boolean;
  dialog: DialogId | null;
  /** Timeline view: playhead (output seconds), zoom (1× fits the whole project), snapping, the selected clip. */
  playhead: number;
  zoom: number;
  zoomMax: number;
  snap: boolean;
  selected: Selection | null;
  /** More clips Shift-clicked while Color is open, graded with `selected` (see multiSelect.ts). */
  selectedMore: Selection[];
  tool: TimelineTool;
  linked: boolean;
  speedTarget: SpeedTarget | null;
  /** Null follows the footage (player/shape.ts). */
  previewShape: Target | null;
  /** 1 is normal. Only the preview: the edit and its exports never change. */
  previewSpeed: number;
  /** The New project dialog's start, waiting for the projects folder to be chosen (the first time only); null shows the choice. */
  newProjectStart: NewProjectStart | null;

  /** Also remembered for next time. */
  setView: (view: Partial<View>) => void;
  openDialog: (dialog: DialogId) => void;
  closeDialog: () => void;
}

const initial = loadView();

export const useApp = create<AppState>((set, get) => ({
  project: null,
  status: null,
  timeline: null,
  busy: null,
  sharing: null,
  syncing: null,
  progress: "",
  error: null,
  recent: loadRecent(),
  proxies: {},
  makingProxies: false,
  transcribingInBackground: false,
  transcriptsPaused: false,
  backgroundStep: null,
  mix: null,
  measuringMix: false,

  theme: initial.theme,
  tab: initial.tab,
  sizes: initial.sizes,
  trackHeights: initial.trackHeights,
  agentHidden: initial.agentHidden,
  dialog: null,
  playhead: 0,
  zoom: 1,
  zoomMax: 8,
  snap: initial.snap,
  selected: null,
  selectedMore: [],
  tool: "select",
  linked: initial.linked,
  speedTarget: null,
  previewShape: null,
  previewSpeed: 1,
  newProjectStart: null,

  setView: (view) => {
    set(view);
    saveView(viewOf(get()));
  },
  openDialog: (dialog) => set({ dialog }),
  closeDialog: () => set({ dialog: null }),
}));

function viewOf(s: AppState): View {
  return { theme: s.theme, tab: s.tab, sizes: s.sizes, trackHeights: s.trackHeights, agentHidden: s.agentHidden, linked: s.linked, snap: s.snap };
}

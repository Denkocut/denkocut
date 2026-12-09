// SPDX-License-Identifier: AGPL-3.0-only
// The menu bar, the keyboard and the Keyboard shortcuts dialog all read this
// table, so they can never disagree.

import type { Unavailable } from "../ui/Button";
import type { MenuBarMenu, MenuEntry } from "../ui/Menu";
import { isTyping, matches } from "../ui/keys";
import { toast } from "../ui/Toast";
import { copySelection, cutSelection, hasCopied, pasteAtPlayhead } from "../state/clipboard";
import {
  addMarkerAtPlayhead,
  addTrack,
  addTransitionNear,
  clearMarkers,
  closeAllGaps,
  deleteAndCloseGap,
  deleteSelected,
  deselect,
  nudgeSelected,
  openSpeed,
  redo,
  restoreSide,
  slipFrames,
  splitAtPlayhead,
  toggleClipEnabled,
  trackWithGaps,
  trimToPlayhead,
  undo,
} from "../state/edits";
import { chooseFolder, closeProject, importMedia, openNewProject, openProject, saveProject } from "../state/project";
import { findItem, segmentOf, spanOf } from "../state/selection";
import { zoomStep } from "../timeline/geometry";
import { setZoom } from "../timeline/zoom";
import { TAB_IDS, type Tab } from "../state/prefs";
import { useApp, type AppState } from "../state/store";
import { jumpEdit, jumpMarker, jumpToEnd, jumpToStart, playback, playheadNow, stepFrames } from "../state/playback";
import { toggleFullscreen } from "./StageFrame";
import { TAB_LABELS } from "./tabs";

export interface Command {
  id: string;
  label: string;
  /** "Mod+Shift+S": Mod is Ctrl on Windows and ⌘ on macOS. */
  keys?: string;
  /** Runs even while typing in a text field (only for Mod shortcuts that don't edit text). */
  global?: boolean;
  group: "File" | "Edit" | "Playback" | "Timeline" | "Markers" | "View" | "Help";
  /** Arrow, Home and End shortcuts stand aside while a control that moves with those keys has focus. */
  arrows?: boolean;
  /** Leave this key press to the page (a text selection to copy, say). */
  skip?: () => boolean;
  /** Runs again while the key is held (moving the playhead). Edits never repeat. */
  repeat?: boolean;
  /** No toast when it can't run (Escape with nothing selected). */
  quiet?: boolean;
  /** Other keys for the same command: the defaults people know from Premiere Pro and DaVinci Resolve. */
  also?: string[];
  /** Left out of the Keyboard shortcuts dialog (a second key for the same thing). */
  unlisted?: boolean;
  kind?: "check" | "radio";
  checked?: (s: AppState) => boolean;
  /** false when available, otherwise why not. */
  unavailable?: (s: AppState) => Unavailable;
  run: () => void;
}

const needsProject = (s: AppState): Unavailable => (s.project ? false : "Open a project first");

const needsEdit = (s: AppState): Unavailable => (s.timeline?.segments.length ? false : "Put a video on V1 first");
export const exportUnavailable = (s: AppState): Unavailable => needsProject(s) || needsEdit(s);
const needsClip = (s: AppState): Unavailable => {
  const sel = s.selected;
  if (sel?.kind !== "placed" && sel?.kind !== "piece") return "Select a clip on the timeline first";
  const tl = s.timeline;
  if (sel.kind === "placed") {
    const found = tl ? findItem(tl, sel.id) : null;
    const track = found?.track;
    if (found?.item.status === "proposed") return "That clip is an agent's proposal. Accept or reject it in Changes first";
    if (track?.locked) return `${track.name} is locked. Unlock it first`;
  } else if (tl?.tracks.some((t) => (t.id === "v1" || t.id === "a1") && t.locked)) {
    return "The main video is locked. Unlock V1 and A1 first";
  }
  return false;
};

/** Copy only reads the clip, so a locked or waiting one copies too. */
const needsPicked = (s: AppState): Unavailable => (s.selected?.kind === "placed" || s.selected?.kind === "piece" ? false : "Select a clip on the timeline first");

const needsGapOrClip = (s: AppState): Unavailable =>
  s.selected?.kind === "gap" ? (s.timeline?.tracks.some((t) => t.id === "v1" && t.locked) ? "The main video is locked. Unlock V1 first" : false) : needsClip(s);

const needsDeletable = (s: AppState): Unavailable => (s.selected?.kind === "marker" || s.selected?.kind === "transition" ? false : needsGapOrClip(s));
const hasTextSelection = () => (window.getSelection()?.toString() ?? "").length > 0;

/** The button last pressed with the pointer. A key press makes Chromium treat focus as keyboard focus, so `:focus-visible` can't tell. */
let pointed: Element | null = null;

/**
 * A focused native control keeps Space and Enter for itself (a button
 * presses, a checkbox toggles). Clips are role="button" divs, so Space still
 * plays while one has focus. A button focused by a click gives Space back to
 * playback: otherwise Space presses whatever was clicked last.
 */
function ownsActivation(event: KeyboardEvent): boolean {
  if ((event.key !== " " && event.key !== "Enter") || !(event.target instanceof Element)) return false;
  const control = event.target.closest("button, a[href], input, select, summary");
  if (!control) return false;
  return !(event.key === " " && control instanceof HTMLButtonElement && control === pointed);
}

function ownsArrows(target: EventTarget | null): boolean {
  return target instanceof Element && Boolean(target.closest('[role="menu"], [role="menubar"], [role="tablist"], [role="toolbar"], [role="separator"], [role="slider"], input[type="range"], [role="listbox"], [role="radiogroup"], dialog'));
}

function slipBlocked(s: AppState): Unavailable {
  const blocked = needsClip(s);
  if (blocked) return blocked;
  const span = spanOf(s.timeline, s.selected);
  if (!span) return "Select a clip on the timeline first";
  return span.still ? "A still has no other footage to slip to" : false;
}

function pieceHasOff(s: AppState, which: "sound" | "picture"): boolean {
  const seg = s.timeline ? segmentOf(s.timeline, s.selected) : null;
  return Boolean(seg && (which === "sound" ? seg.sound_off : seg.picture_off).length > 0);
}
const tabCommand = (tab: Tab, n: number): Command => ({
  id: `view.${tab}`,
  label: TAB_LABELS[tab],
  keys: `Mod+${n}`,
  global: true,
  group: "View",
  kind: "radio",
  checked: (s) => s.tab === tab,
  unavailable: needsProject,
  run: () => useApp.getState().setView({ tab }),
});

export const COMMANDS: Command[] = [
  {
    id: "file.new",
    label: "New project…",
    keys: "Mod+N",
    global: true,
    group: "File",
    run: openNewProject,
  },
  { id: "file.open", label: "Open project…", keys: "Mod+O", global: true, group: "File", run: () => void chooseFolder() },
  {
    id: "file.import",
    label: "Add media…",
    keys: "Mod+I",
    global: true,
    group: "File",
    unavailable: needsProject,
    run: () => void importMedia(),
  },
  {
    id: "file.save",
    label: "Save project",
    keys: "Mod+S",
    global: true,
    group: "File",
    unavailable: needsProject,
    run: saveProject,
  },
  {
    id: "file.saveCopy",
    label: "Save as…",
    keys: "Mod+Shift+S",
    global: true,
    group: "File",
    unavailable: needsProject,
    run: () => useApp.getState().openDialog("saveCopy"),
  },
  {
    id: "file.share",
    label: "Share…",
    group: "File",
    unavailable: needsProject,
    run: () => useApp.getState().openDialog("share"),
  },
  {
    id: "file.export",
    label: "Export…",
    keys: "Mod+M",
    also: ["Mod+E"],
    global: true,
    group: "File",
    unavailable: exportUnavailable,
    run: () => useApp.getState().openDialog("export"),
  },
  { id: "file.close", label: "Close project", keys: "Mod+W", global: true, group: "File", unavailable: needsProject, run: closeProject },
  {
    id: "edit.undo",
    label: "Undo",
    keys: "Mod+Z",
    group: "Edit",
    unavailable: (s) => (s.status?.edit.undo ? false : "Nothing to undo"),
    run: () => void undo(),
  },
  {
    id: "edit.redo",
    label: "Redo",
    keys: "Mod+Shift+Z",
    also: ["Mod+Y"],
    group: "Edit",
    unavailable: (s) => (s.status?.edit.redo ? false : "Nothing to redo"),
    run: () => void redo(),
  },
  {
    id: "timeline.delete",
    label: "Delete, leaving a gap",
    keys: "Delete",
    group: "Timeline",
    unavailable: needsDeletable,
    run: () => void deleteSelected(),
  },
  {
    id: "timeline.rippleDelete",
    label: "Delete and close gap",
    keys: "Shift+Delete",
    also: ["Shift+Backspace"],
    group: "Timeline",
    unavailable: needsGapOrClip,
    run: () => void deleteAndCloseGap(),
  },
  {
    id: "timeline.closeGaps",
    label: "Close all gaps",
    group: "Timeline",
    unavailable: () => (trackWithGaps() ? false : "No gaps on any track"),
    run: () => void closeAllGaps(),
  },
  {
    id: "timeline.restoreSound",
    label: "Bring back the sound",
    group: "Timeline",
    unavailable: (s) => (pieceHasOff(s, "sound") ? false : "Select a clip whose sound is silenced"),
    run: () => void restoreSide("sound"),
  },
  {
    id: "timeline.restorePicture",
    label: "Bring back the picture",
    group: "Timeline",
    unavailable: (s) => (pieceHasOff(s, "picture") ? false : "Select a clip whose picture is blanked"),
    run: () => void restoreSide("picture"),
  },
  {
    id: "playback.toggle",
    label: "Play or pause",
    keys: "Space",
    group: "Playback",
    unavailable: (s) => (s.timeline?.segments.length ? false : "Put a video on V1 first"),
    run: () => playback.toggle(),
  },
  {
    id: "playback.forward",
    label: "Play (again: faster)",
    keys: "L",
    group: "Playback",
    unavailable: (s) => (s.timeline?.segments.length ? false : "Put a video on V1 first"),
    run: () => playback.forward(),
  },
  { id: "playback.pause", label: "Pause", keys: "K", quiet: true, group: "Playback", unavailable: () => (playback.playing ? false : "Not playing"), run: () => playback.pause() },
  {
    id: "playback.backward",
    label: "Play backwards (again: faster)",
    keys: "J",
    group: "Playback",
    unavailable: (s) => (s.timeline?.segments.length ? false : "Put a video on V1 first"),
    run: () => playback.backward(),
  },
  {
    id: "playback.fullscreen",
    label: "Full screen preview",
    keys: "F",
    group: "Playback",
    unavailable: (s) => (s.timeline?.segments.length ? false : "Put a video on V1 first"),
    run: toggleFullscreen,
  },
  { id: "timeline.frameBack", repeat: true, label: "Back one frame", keys: "ArrowLeft", arrows: true, group: "Timeline", unavailable: needsEdit, run: () => stepFrames(-1) },
  { id: "timeline.frameForward", repeat: true, label: "Forward one frame", keys: "ArrowRight", arrows: true, group: "Timeline", unavailable: needsEdit, run: () => stepFrames(1) },
  {
    id: "timeline.secondBack", repeat: true,
    label: "Back one second",
    keys: "Shift+ArrowLeft",
    arrows: true,
    group: "Timeline",
    unavailable: needsEdit,
    run: () => stepFrames(-(useApp.getState().timeline?.fps ?? 30)),
  },
  {
    id: "timeline.secondForward", repeat: true,
    label: "Forward one second",
    keys: "Shift+ArrowRight",
    arrows: true,
    group: "Timeline",
    unavailable: needsEdit,
    run: () => stepFrames(useApp.getState().timeline?.fps ?? 30),
  },
  { id: "timeline.prevEdit", repeat: true, label: "Previous edit point", keys: "ArrowUp", arrows: true, group: "Timeline", unavailable: needsEdit, run: () => jumpEdit(-1) },
  { id: "timeline.nextEdit", repeat: true, label: "Next edit point", keys: "ArrowDown", arrows: true, group: "Timeline", unavailable: needsEdit, run: () => jumpEdit(1) },
  { id: "timeline.start", label: "Go to the start", keys: "Home", arrows: true, group: "Timeline", unavailable: needsEdit, run: jumpToStart },
  { id: "timeline.end", label: "Go to the end", keys: "End", arrows: true, group: "Timeline", unavailable: needsEdit, run: jumpToEnd },
  {
    id: "timeline.nudgeBack",
    label: "Nudge clip one frame earlier",
    keys: "Alt+ArrowLeft",
    also: [","],
    arrows: true,
    group: "Timeline",
    unavailable: needsClip,
    run: () => void nudgeSelected(-1 / (useApp.getState().timeline?.fps ?? 30)),
  },
  {
    id: "timeline.nudgeForward",
    label: "Nudge clip one frame later",
    keys: "Alt+ArrowRight",
    also: ["."],
    arrows: true,
    group: "Timeline",
    unavailable: needsClip,
    run: () => void nudgeSelected(1 / (useApp.getState().timeline?.fps ?? 30)),
  },
  {
    id: "timeline.nudgeBackMore",
    label: "Nudge clip five frames earlier",
    keys: "Alt+Shift+ArrowLeft",
    also: ["Shift+,"],
    arrows: true,
    group: "Timeline",
    unavailable: needsClip,
    run: () => void nudgeSelected(-5 / (useApp.getState().timeline?.fps ?? 30)),
  },
  {
    id: "timeline.nudgeForwardMore",
    label: "Nudge clip five frames later",
    keys: "Alt+Shift+ArrowRight",
    also: ["Shift+."],
    arrows: true,
    group: "Timeline",
    unavailable: needsClip,
    run: () => void nudgeSelected(5 / (useApp.getState().timeline?.fps ?? 30)),
  },
  {
    id: "timeline.deleteBack",
    label: "Delete, leaving a gap",
    keys: "Backspace",
    unlisted: true,
    group: "Timeline",
    unavailable: needsDeletable,
    run: () => void deleteSelected(),
  },
  {
    id: "markers.next",
    label: "Next marker",
    keys: "Shift+M",
    also: ["Shift+ArrowDown"],
    arrows: true,
    group: "Markers",
    unavailable: (s) => (s.timeline?.markers.length ? false : "No markers yet"),
    run: () => jumpMarker(1),
  },
  {
    id: "markers.previous",
    label: "Previous marker",
    keys: "Mod+Shift+M",
    also: ["Shift+ArrowUp"],
    arrows: true,
    group: "Markers",
    unavailable: (s) => (s.timeline?.markers.length ? false : "No markers yet"),
    run: () => jumpMarker(-1),
  },
  {
    id: "markers.clear",
    label: "Clear markers",
    keys: "Mod+Alt+Shift+M",
    group: "Markers",
    unavailable: (s) => (s.timeline?.markers.length ? false : "No markers yet"),
    run: () => void clearMarkers(),
  },
  {
    id: "edit.cut",
    label: "Cut",
    keys: "Mod+X",
    group: "Edit",
    skip: hasTextSelection,
    unavailable: needsClip,
    run: () => void cutSelection(),
  },
  { id: "edit.copy", label: "Copy", keys: "Mod+C", group: "Edit", skip: hasTextSelection, unavailable: needsPicked, run: copySelection },
  {
    id: "edit.paste",
    label: "Paste at the playhead",
    keys: "Mod+V",
    group: "Edit",
    unavailable: (s) => (!hasCopied() ? "Copy a clip first" : s.timeline?.segments.length ? false : "Put a video on V1 first"),
    run: () => void pasteAtPlayhead(),
  },
  {
    id: "edit.deselect",
    label: "Deselect",
    keys: "Escape",
    also: ["Mod+Shift+A"],
    quiet: true,
    group: "Edit",
    unavailable: (s) => (s.selected ? false : "Nothing is selected"),
    run: deselect,
  },
  { id: "timeline.toolSelect", label: "Select tool", keys: "V", also: ["A"], group: "Timeline", unavailable: needsProject, run: () => useApp.setState({ tool: "select" }) },
  { id: "timeline.toolCut", label: "Cut tool", keys: "C", group: "Timeline", unavailable: needsProject, run: () => useApp.setState({ tool: "cut" }) },
  { id: "timeline.toolRipple", label: "Ripple trim tool", keys: "B", also: ["T"], group: "Timeline", unavailable: needsProject, run: () => useApp.setState({ tool: "ripple" }) },
  { id: "timeline.toolSlip", label: "Slip tool", keys: "Y", group: "Timeline", unavailable: needsProject, run: () => useApp.setState({ tool: "slip" }) },
  {
    id: "timeline.split",
    label: "Split at playhead",
    keys: "S",
    also: ["Mod+K", "Mod+B", "Mod+\\"],
    group: "Timeline",
    unavailable: (s) => (s.timeline?.segments.length ? false : "Put a video on V1 first"),
    run: () => void splitAtPlayhead(),
  },
  {
    id: "timeline.trimStart",
    label: "Trim start to playhead",
    keys: "Q",
    also: ["Shift+["],
    group: "Timeline",
    unavailable: needsClip,
    run: () => void trimToPlayhead("start"),
  },
  {
    id: "timeline.trimEnd",
    label: "Trim end to playhead",
    keys: "W",
    also: ["Shift+]"],
    group: "Timeline",
    unavailable: needsClip,
    run: () => void trimToPlayhead("end"),
  },
  {
    id: "timeline.slipEarlier",
    label: "Slip one frame earlier",
    keys: "Alt+,",
    group: "Timeline",
    unavailable: (s) => slipBlocked(s),
    run: () => void slipFrames(-1),
  },
  {
    id: "timeline.slipLater",
    label: "Slip one frame later",
    keys: "Alt+.",
    group: "Timeline",
    unavailable: (s) => slipBlocked(s),
    run: () => void slipFrames(1),
  },
  {
    id: "timeline.slipEarlierMore",
    label: "Slip five frames earlier",
    keys: "Alt+Shift+,",
    group: "Timeline",
    unavailable: (s) => slipBlocked(s),
    run: () => void slipFrames(-5),
  },
  {
    id: "timeline.slipLaterMore",
    label: "Slip five frames later",
    keys: "Alt+Shift+.",
    group: "Timeline",
    unavailable: (s) => slipBlocked(s),
    run: () => void slipFrames(5),
  },
  {
    id: "timeline.enable",
    label: "Enable or disable clip",
    keys: "Shift+E",
    also: ["D"],
    group: "Timeline",
    unavailable: needsClip,
    run: () => void toggleClipEnabled(),
  },
  {
    id: "timeline.transition",
    label: "Add a transition at the nearest cut",
    keys: "Mod+D",
    also: ["Mod+T"],
    group: "Timeline",
    unavailable: (s) => (s.timeline?.cuts.some((c) => !c.continuous) ? false : "The main video has no cuts yet"),
    run: () => void addTransitionNear(playheadNow()),
  },
  {
    id: "timeline.speed",
    label: "Speed and duration…",
    keys: "Mod+R",
    group: "Timeline",
    unavailable: (s) => {
      const blocked = needsClip(s);
      if (blocked) return blocked;
      return spanOf(s.timeline, s.selected)?.still ? "A still has no speed; trim it to change how long it shows" : false;
    },
    run: openSpeed,
  },
  {
    id: "timeline.link",
    label: "Link video and audio",
    keys: "Mod+Shift+L",
    also: ["Mod+L"],
    group: "Timeline",
    kind: "check",
    checked: (s) => s.linked,
    unavailable: needsProject,
    run: () => useApp.getState().setView({ linked: !useApp.getState().linked }),
  },
  {
    id: "timeline.marker",
    label: "Add marker",
    keys: "M",
    group: "Markers",
    unavailable: (s) => (s.timeline?.segments.length ? false : "Put a video on V1 first"),
    run: () => void addMarkerAtPlayhead(),
  },
  { id: "timeline.addVideo", label: "Add video track", group: "Timeline", unavailable: needsProject, run: () => void addTrack("video") },
  { id: "timeline.addAudio", label: "Add audio track", group: "Timeline", unavailable: needsProject, run: () => void addTrack("audio") },
  {
    id: "timeline.snap",
    label: "Snap",
    keys: "N",
    group: "Timeline",
    kind: "check",
    checked: (s) => s.snap,
    unavailable: needsProject,
    run: () => useApp.getState().setView({ snap: !useApp.getState().snap }),
  },
  {
    id: "timeline.zoomIn", also: ["Mod+="], repeat: true,
    label: "Zoom in",
    keys: "=",
    group: "Timeline",
    unavailable: (s) => (s.zoom >= s.zoomMax - 1e-6 ? "Zoomed all the way in" : needsProject(s)),
    run: () => setZoom(zoomStep(useApp.getState().zoom, 1, useApp.getState().zoomMax)),
  },
  {
    id: "timeline.zoomOut", also: ["Mod+-"], repeat: true,
    label: "Zoom out",
    keys: "-",
    group: "Timeline",
    unavailable: (s) => (s.zoom <= 1 ? "Zoomed all the way out" : needsProject(s)),
    run: () => setZoom(zoomStep(useApp.getState().zoom, -1, useApp.getState().zoomMax)),
  },
  { id: "timeline.fit", also: ["Shift+Z"], label: "Fit timeline", keys: "\\", group: "Timeline", unavailable: needsProject, run: () => setZoom(1, 0) },
  {
    id: "edit.preferences",
    label: "Editing preferences…",
    global: true,
    group: "Edit",
    run: () => useApp.getState().openDialog("editingPreferences"),
  },
  {
    id: "edit.brandKit",
    label: "Brand kit…",
    global: true,
    group: "Edit",
    run: () => useApp.getState().openDialog("brandKit"),
  },
  {
    id: "edit.settings",
    label: "Settings…",
    keys: "Mod+,",
    global: true,
    group: "Edit",
    run: () => useApp.getState().openDialog("settings"),
  },
  ...TAB_IDS.map((tab, i) => tabCommand(tab, i + 1)),
  {
    id: "view.agent",
    label: "Show agent column",
    keys: "Mod+J",
    global: true,
    group: "View",
    kind: "check",
    checked: (s) => !s.agentHidden,
    unavailable: needsProject,
    run: () => useApp.getState().setView({ agentHidden: !useApp.getState().agentHidden }),
  },
  {
    id: "help.shortcuts",
    label: "Keyboard shortcuts",
    keys: "Mod+/",
    global: true,
    group: "Help",
    run: () => useApp.getState().openDialog("shortcuts"),
  },
  { id: "help.about", label: "About DenkoCut", group: "Help", run: () => useApp.getState().openDialog("about") },
];

const byId = new Map(COMMANDS.map((c) => [c.id, c]));

function entry(id: string, s: AppState): MenuEntry {
  const c = byId.get(id);
  if (!c) {
    throw new Error(`No command ${id}`);
  }
  const disabled = c.unavailable?.(s) ?? false;
  if (c.kind) {
    return { kind: c.kind, id: c.id, label: c.label, keys: c.keys, checked: c.checked?.(s) ?? false, disabled, onSelect: c.run };
  }
  return { kind: "item", id: c.id, label: c.label, keys: c.keys, disabled, onSelect: c.run };
}

const SEP: MenuEntry = { kind: "separator" };

/** Menus with nothing working yet stay out of it. */
export function buildMenus(s: AppState): MenuBarMenu[] {
  const recent: MenuEntry[] =
    s.recent.length > 0
      ? s.recent.slice(0, 8).map((r) => ({ kind: "item", id: `recent:${r.path}`, label: r.name, onSelect: () => void openProject(r.path) }))
      : [{ kind: "item", id: "recent:none", label: "No recent projects", disabled: true, onSelect: () => {} }];
  return [
    {
      id: "file",
      label: "File",
      items: [
        entry("file.new", s),
        entry("file.open", s),
        { kind: "submenu", id: "file.recent", label: "Open recent", items: recent },
        SEP,
        entry("file.save", s),
        entry("file.saveCopy", s),
        SEP,
        entry("file.import", s),
        entry("file.share", s),
        entry("file.export", s),
        SEP,
        entry("file.close", s),
      ],
    },
    {
      id: "edit",
      label: "Edit",
      items: [
        entry("edit.undo", s),
        entry("edit.redo", s),
        SEP,
        entry("edit.cut", s),
        entry("edit.copy", s),
        entry("edit.paste", s),
        entry("timeline.delete", s),
        entry("timeline.rippleDelete", s),
        SEP,
        entry("edit.deselect", s),
        SEP,
        entry("edit.preferences", s),
        entry("edit.brandKit", s),
      ],
    },
    {
      id: "timeline",
      label: "Timeline",
      items: [
        entry("timeline.addVideo", s),
        entry("timeline.addAudio", s),
        SEP,
        entry("timeline.split", s),
        entry("timeline.trimStart", s),
        entry("timeline.trimEnd", s),
        entry("timeline.slipEarlier", s),
        entry("timeline.slipLater", s),
        entry("timeline.enable", s),
        SEP,
        entry("timeline.delete", s),
        entry("timeline.rippleDelete", s),
        entry("timeline.closeGaps", s),
        entry("timeline.restoreSound", s),
        entry("timeline.restorePicture", s),
        SEP,
        entry("timeline.transition", s),
        entry("timeline.speed", s),
        SEP,
        {
          kind: "submenu",
          id: "timeline.playback",
          label: "Playback",
          items: [entry("playback.toggle", s), entry("playback.forward", s), entry("playback.backward", s), entry("playback.pause", s), SEP, entry("playback.fullscreen", s)],
        },
        {
          kind: "submenu",
          id: "timeline.go",
          label: "Move the playhead",
          items: [
            entry("timeline.frameBack", s),
            entry("timeline.frameForward", s),
            entry("timeline.secondBack", s),
            entry("timeline.secondForward", s),
            SEP,
            entry("timeline.prevEdit", s),
            entry("timeline.nextEdit", s),
            entry("timeline.start", s),
            entry("timeline.end", s),
          ],
        },
        {
          kind: "submenu",
          id: "timeline.nudge",
          label: "Nudge clip",
          items: [entry("timeline.nudgeBack", s), entry("timeline.nudgeForward", s), entry("timeline.nudgeBackMore", s), entry("timeline.nudgeForwardMore", s)],
        },
        SEP,
        entry("timeline.link", s),
        entry("timeline.snap", s),
        SEP,
        entry("timeline.zoomIn", s),
        entry("timeline.zoomOut", s),
        entry("timeline.fit", s),
      ],
    },
    {
      id: "markers",
      label: "Markers",
      items: [entry("timeline.marker", s), entry("markers.next", s), entry("markers.previous", s), SEP, entry("markers.clear", s)],
    },
    {
      id: "view",
      label: "View",
      items: [...TAB_IDS.map((t) => entry(`view.${t}`, s)), SEP, entry("view.agent", s)],
    },
    { id: "settings", label: "Settings", items: [], run: () => useApp.getState().openDialog("settings") },
    { id: "help", label: "Help", items: [entry("help.shortcuts", s), SEP, entry("help.about", s)] },
  ];
}

export function shortcutList(): { group: string; items: { label: string; keys: string; also: string[] }[] }[] {
  const groups = new Map<string, { label: string; keys: string; also: string[] }[]>();
  // Markers in menu order (Add marker is defined with the timeline commands).
  const order = ["timeline.marker", "markers.next", "markers.previous", "markers.clear"];
  const rank = (c: Command) => (c.group === "Markers" ? order.indexOf(c.id) : -1);
  const listed = [...COMMANDS.filter((c) => c.group !== "Markers"), ...COMMANDS.filter((c) => c.group === "Markers").sort((a, b) => rank(a) - rank(b))];
  for (const c of listed) {
    if (!c.keys || c.unlisted) {
      continue;
    }
    const list = groups.get(c.group) ?? [];
    list.push({ label: c.label.replace(/…$/, ""), keys: c.keys, also: c.also ?? [] });
    groups.set(c.group, list);
  }
  return [...groups].map(([group, items]) => ({ group, items }));
}

/** It stands aside while a dialog or menu has the keyboard. */
export function installShortcuts(): () => void {
  const onKey = (event: KeyboardEvent) => {
    if (event.defaultPrevented) {
      return;
    }
    if (document.querySelector("dialog[open]") || document.querySelector("[data-menu-popup]")) {
      return;
    }
    if (ownsActivation(event)) {
      return;
    }
    const typing = isTyping(event.target);
    const s = useApp.getState();
    for (const c of COMMANDS) {
      if (!c.keys || ![c.keys, ...(c.also ?? [])].some((k) => matches(k, event))) {
        continue;
      }
      if (typing && !c.global) {
        return;
      }
      if ((c.arrows && ownsArrows(event.target)) || c.skip?.()) {
        return;
      }
      event.preventDefault();
      if (event.repeat && !c.repeat) {
        return;
      }
      const why = c.unavailable?.(s);
      if (!why) {
        c.run();
      } else if (!c.quiet && (c.group === "Timeline" || c.group === "Markers" || c.group === "Edit" || c.group === "Playback") && s.project && typeof why === "string") {
        toast({ text: `${why}.`.replace(/\.\.$/, ".") });
      }
      return;
    }
  };
  const onPointer = (event: PointerEvent) => {
    pointed = event.target instanceof Element ? event.target.closest("button") : null;
  };
  const onFocus = (event: FocusEvent) => {
    if (event.target !== pointed) pointed = null;
  };
  window.addEventListener("keydown", onKey);
  window.addEventListener("pointerdown", onPointer, true);
  window.addEventListener("focusin", onFocus, true);
  return () => {
    window.removeEventListener("keydown", onKey);
    window.removeEventListener("pointerdown", onPointer, true);
    window.removeEventListener("focusin", onFocus, true);
  };
}

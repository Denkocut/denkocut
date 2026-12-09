// SPDX-License-Identifier: AGPL-3.0-only
// Every choice is one engine command applied at once (Ctrl+Z undoes).

import { useEffect, useMemo, useState } from "react";
import { create } from "zustand";
import { getWords, type MediaWords } from "../engine";
import type { TimelineV2, TransitionKind } from "../engine/timeline";
import { baseName, clockShort, seconds } from "../lib/format";
import { arrange, cleanVoice, deleteSelected, dipUnderSpeech, freezeFrame, punchInAtJumpCuts, zoomPiece, inspect, removeMarker, replacePiece, setAudioCutNear, setTransitionNear, splitAt, unplaceAndCloseGap, unplaceItem } from "../state/edits";
import { playheadNow } from "../state/playback";
import { useApp } from "../state/store";
import { Button } from "../ui/Button";
import { Dialog } from "../ui/Dialog";
import { openContextMenu } from "../ui/ContextMenu";
import type { MenuEntry } from "../ui/Menu";
import type { PreviewTransition } from "../player/engine";
import { cutNear } from "./editPlans";

type Segment = TimelineV2["segments"][number];
type Cut = TimelineV2["cuts"][number];
type Placed = TimelineV2["tracks"][number]["items"][number];

export type MenuSubject =
  | { kind: "piece"; seg: Segment; at: number }
  | { kind: "gap"; seg: Segment }
  | { kind: "cut"; at: number }
  | { kind: "placed"; item: Placed }
  | { kind: "marker"; id: string };

export const useClipMenu = create<{ replacing: Segment | null }>(() => ({ replacing: null }));

export { isMenuKey } from "../ui/ContextMenu";

const LABELS: Record<MenuSubject["kind"], string> = { piece: "Clip", gap: "Gap", cut: "Cut", placed: "Clip", marker: "Marker" };

export function openClipMenu(subject: MenuSubject, from: { x: number; y: number } | HTMLElement): void {
  const { timeline, status } = useApp.getState();
  if (!timeline) return;
  const locked = timeline.tracks.some((t) => (t.id === "v1" || t.id === "a1") && t.locked);
  const media = subject.kind === "piece" ? subject.seg.media_id : null;
  const otherTakes = (status?.clips ?? []).filter((c) => c.kind === "video" && c.id !== media).length;
  openContextMenu(LABELS[subject.kind], entriesFor(subject, timeline, otherTakes, locked), from);
}

export const TRANSITION_LABELS: Record<PreviewTransition, string> = {
  dissolve: "Dissolve",
  black: "Dip to black",
  white: "Dip to white",
  wipe: "Wipe",
  push: "Push",
};
const KINDS: TransitionKind[] = ["dissolve", "black", "white", "wipe", "push"];
const LENGTHS = [0.25, 0.5, 1];
const lengthLabel = (s: number) => `${s} s`;

/** The cut a piece's menu works on: the piece's start or end, whichever is nearer where it was opened. */
function cutForPiece(tl: TimelineV2, seg: Segment, at: number): Cut | null {
  const near = cutNear(tl, at < (seg.out_start + seg.out_end) / 2 ? seg.out_start : seg.out_end, 0.02);
  return near ?? cutNear(tl, at < (seg.out_start + seg.out_end) / 2 ? seg.out_end : seg.out_start, 0.02);
}

function cutEntries(cut: Cut): MenuEntry[] {
  const t = cut.transition;
  // The kind as asked for (a dissolve with no footage to blend still reads as a dissolve here; its mark says it dips).
  const kind: TransitionKind | null = t ? (t.kind === "dip" ? "black" : t.kind) : null;
  const length = t?.duration ?? 0.5;
  const audio = cut.audio && cut.audio.kind !== "straight" ? cut.audio : null;
  const audioSeconds = audio?.seconds ?? 0.5;
  const at = cut.at;
  const pickLength = "Pick a transition first";
  const pickSound = "Pick a J or L cut first";
  return [
    { kind: "group", label: `Cut at ${clockShort(at)}` },
    {
      kind: "submenu",
      id: "cut.transition",
      label: kind ? `Transition: ${TRANSITION_LABELS[kind]}` : "Transition: none",
      items: [
        { kind: "radio", id: "tx.none", label: "None", checked: !kind, onSelect: () => void setTransitionNear(at, "none", length) },
        ...KINDS.map((k): MenuEntry => ({ kind: "radio", id: `tx.${k}`, label: TRANSITION_LABELS[k], checked: kind === k, onSelect: () => void setTransitionNear(at, k, length) })),
        { kind: "separator" },
        ...LENGTHS.map(
          (s): MenuEntry => ({
            kind: "radio",
            id: `tx.len.${s}`,
            label: lengthLabel(s),
            checked: Boolean(kind) && Math.abs(length - s) < 0.01,
            disabled: kind ? false : pickLength,
            onSelect: () => {
              if (kind) void setTransitionNear(at, kind, s);
            },
          }),
        ),
      ],
    },
    {
      kind: "submenu",
      id: "cut.sound",
      label: audio ? `Sound: ${audio.kind === "j" ? "J cut" : "L cut"}, ${seconds(audio.seconds)}` : "Sound: straight cut",
      items: [
        { kind: "radio", id: "au.straight", label: "Straight cut", checked: !audio, onSelect: () => void setAudioCutNear(at, "straight", audioSeconds) },
        { kind: "radio", id: "au.j", label: "J cut: the next sound starts early", checked: audio?.kind === "j", onSelect: () => void setAudioCutNear(at, "j", audioSeconds) },
        { kind: "radio", id: "au.l", label: "L cut: this sound carries on", checked: audio?.kind === "l", onSelect: () => void setAudioCutNear(at, "l", audioSeconds) },
        { kind: "separator" },
        ...LENGTHS.map(
          (s): MenuEntry => ({
            kind: "radio",
            id: `au.len.${s}`,
            label: lengthLabel(s),
            checked: Boolean(audio) && Math.abs(audioSeconds - s) < 0.01,
            disabled: audio ? false : pickSound,
            onSelect: () => {
              if (audio) void setAudioCutNear(at, audio.kind, s);
            },
          }),
        ),
      ],
    },
  ];
}

function entriesFor(subject: MenuSubject, tl: TimelineV2, otherTakes: number, locked: boolean): MenuEntry[] {
  const lockedWhy = locked ? "The main video is locked. Unlock V1 and A1 first" : false;
  if (subject.kind === "gap") {
    return [{ kind: "item", id: "gap.close", label: "Close the gap", keys: "Delete", disabled: lockedWhy, onSelect: () => void deleteSelected() }];
  }
  if (subject.kind === "cut") {
    const cut = cutNear(tl, subject.at, 0.05);
    return cut ? cutEntries(cut) : [];
  }
  if (subject.kind === "marker") {
    const id = subject.id;
    return [{ kind: "item", id: "marker.remove", label: "Remove marker", keys: "Delete", onSelect: () => void removeMarker(id) }];
  }
  if (subject.kind === "placed") return placedEntries(subject.item, tl);
  const { seg, at } = subject;
  // Voice cleanup is the clip's, wherever it's used.
  const cleanup = useApp.getState().status?.clips.find((c) => c.id === seg.media_id)?.voice ?? null;
  const freezeAt = Math.min(Math.max(at, seg.out_start), seg.out_end - 1 / tl.fps);
  const items: MenuEntry[] = [
    { kind: "item", id: "piece.inspect", label: "Open in Inspector", onSelect: inspect },
    {
      kind: "item",
      id: "piece.replace",
      label: "Replace with another take…",
      disabled: lockedWhy || (seg.kind === "freeze" ? "A freeze frame holds one frame; replace the clip around it" : otherTakes === 0 ? "Add another video to Media first" : false),
      onSelect: () => useClipMenu.setState({ replacing: seg }),
    },
    {
      kind: "item",
      id: "piece.freeze",
      label: `Freeze the frame at ${clockShort(freezeAt)} for 2 s`,
      disabled: lockedWhy || (seg.kind === "freeze" ? "This is already a freeze frame" : false),
      onSelect: () => void freezeFrame(freezeAt, 2),
    },
    {
      kind: "submenu",
      id: "piece.zoom",
      label: "Zoom",
      disabled: lockedWhy || (seg.kind === "freeze" ? "A freeze frame holds one frame. Zoom the piece it holds" : false),
      items: [
        { kind: "item", id: "zoom.punch", label: "Punch in", onSelect: () => void zoomPiece(at, "punch") },
        { kind: "item", id: "zoom.push", label: "Slow zoom in", onSelect: () => void zoomPiece(at, "push") },
        { kind: "item", id: "zoom.pull", label: "Slow zoom out", onSelect: () => void zoomPiece(at, "pull") },
        { kind: "item", id: "zoom.reset", label: "Back to as shot", onSelect: () => void zoomPiece(at, "reset") },
        { kind: "separator" },
        { kind: "item", id: "zoom.jumps", label: "Punch in at every jump cut", onSelect: () => void punchInAtJumpCuts() },
      ],
    },
    {
      kind: "submenu",
      id: "piece.voice",
      label: `Voice: ${cleanup === "voice" ? "isolated" : cleanup === "noise" ? "noise removed" : "as recorded"}`,
      disabled: lockedWhy || (seg.kind === "freeze" || !seg.has_audio ? "This piece has no sound" : false),
      items: [
        { kind: "radio", id: "voice.off", label: "As recorded", checked: !cleanup, onSelect: () => void cleanVoice(seg.media_id, "off") },
        { kind: "radio", id: "voice.noise", label: "Remove noise", checked: cleanup === "noise", onSelect: () => void cleanVoice(seg.media_id, "noise") },
        {
          kind: "radio",
          id: "voice.voice",
          label: "Isolate voice",
          detail: "Also quiets everything between words",
          checked: cleanup === "voice",
          onSelect: () => void cleanVoice(seg.media_id, "voice"),
        },
      ],
    },
    { kind: "separator" },
    { kind: "item", id: "piece.delete", label: "Delete, leaving a gap", keys: "Delete", disabled: lockedWhy, onSelect: () => void deleteSelected() },
    { kind: "item", id: "piece.rippleDelete", label: "Delete and close gap", keys: "Shift+Delete", disabled: lockedWhy, onSelect: () => void deleteSelected(true) },
  ];
  const cut = cutForPiece(tl, seg, at);
  if (cut && !locked) items.push({ kind: "separator" }, ...cutEntries(cut));
  return items;
}

/** Nothing changes it while it waits for review or its track is locked. */
function placedEntries(item: Placed, tl: TimelineV2): MenuEntry[] {
  const track = tl.tracks.find((t) => t.items.some((i) => i.id === item.id));
  const why = item.status === "proposed" ? "It's waiting for review. Accept or revert it in Changes first" : track?.locked ? `${track.name} is locked. Unlock it first` : false;
  const t = playheadNow();
  const frame = 1 / tl.fps;
  const inside = t > item.out_start + frame && t < item.out_end - frame;
  return [
    { kind: "item", id: "placed.inspect", label: "Open in Inspector", onSelect: inspect },
    { kind: "item", id: "placed.split", label: "Split at playhead", keys: "S", disabled: why || (inside ? false : "Move the playhead over it first"), onSelect: () => void splitAt(t, item.id) },
    ...(item.media_kind !== "audio" && item.kind !== "graphic"
      ? [
          {
            kind: "submenu",
            id: "placed.layout",
            label: "Layout",
            disabled: why,
            items: [
              { kind: "item", id: "layout.pip", label: "Picture in picture", onSelect: () => void arrange("pip", [item.id]) },
              { kind: "item", id: "layout.split", label: "Split screen", onSelect: () => void arrange("split", [item.id]) },
              { kind: "separator" },
              { kind: "item", id: "layout.full", label: "Full frame", onSelect: () => void arrange("full", [item.id]) },
            ],
          } satisfies MenuEntry,
        ]
      : []),
    ...(item.media_kind === "audio"
      ? [{ kind: "check", id: "placed.duck", label: "Dip under speech", checked: item.duck_db < 0, disabled: why, onSelect: () => void dipUnderSpeech(item.id, !(item.duck_db < 0)) } satisfies MenuEntry]
      : []),
    { kind: "separator" },
    { kind: "item", id: "placed.delete", label: "Delete", keys: "Delete", disabled: why, onSelect: () => void unplaceItem(item.id) },
    { kind: "item", id: "placed.rippleDelete", label: "Delete and close gap", keys: "Shift+Delete", disabled: why, onSelect: () => void unplaceAndCloseGap(item.id) },
  ];
}

export function ClipMenu() {
  const replacing = useClipMenu((s) => s.replacing);
  return <ReplacePicker seg={replacing} onClose={() => useClipMenu.setState({ replacing: null })} />;
}

function linesOf(words: MediaWords["words"]): { text: string; first: string; last: string; start: number; end: number }[] {
  const out: { text: string; first: string; last: string; start: number; end: number }[] = [];
  let run: MediaWords["words"] = [];
  const flush = () => {
    const first = run[0];
    const last = run[run.length - 1];
    if (!first || !last) return;
    out.push({ text: run.map((w) => w.text).join(" "), first: first.id, last: last.id, start: first.start, end: last.end });
    run = [];
  };
  for (const w of words) {
    run.push(w);
    if (/[.!?]["')\]]?$/.test(w.text) || run.length >= 24) flush();
  }
  flush();
  return out;
}

function ReplacePicker({ seg, onClose }: { seg: Segment | null; onClose: () => void }) {
  const clips = useApp((s) => s.status?.clips);
  const project = useApp((s) => s.project?.path ?? null);
  const [words, setWords] = useState<MediaWords[] | null>(null);
  const [failed, setFailed] = useState(false);
  const [openTake, setOpenTake] = useState<string | null>(null);

  const takes = useMemo(() => (clips ?? []).filter((c) => c.kind === "video" && c.id !== seg?.media_id), [clips, seg]);
  const wantsWords = Boolean(seg) && takes.some((c) => c.transcribed);

  useEffect(() => {
    if (!seg) {
      setOpenTake(null);
      return;
    }
    if (!wantsWords || !project) return;
    let cancelled = false;
    setFailed(false);
    getWords(project)
      .then((w) => !cancelled && setWords(w))
      .catch(() => !cancelled && setFailed(true));
    return () => {
      cancelled = true;
    };
  }, [seg, wantsWords, project]);

  const choose = (footage: Parameters<typeof replacePiece>[2], name: string) => {
    if (!seg) return;
    onClose();
    void replacePiece((seg.out_start + seg.out_end) / 2, seg.out_start, footage, name);
  };

  const length = seg ? seg.out_end - seg.out_start : 0;
  return (
    <Dialog
      open={Boolean(seg)}
      onClose={onClose}
      width={460}
      title="Replace with another take"
      description={seg ? `Swaps ${baseName(seg.file)} from ${clockShort(seg.out_start)} (${seconds(length)}) for the take you pick. What follows moves to fit.` : undefined}
      footer={<Button onClick={onClose}>Cancel</Button>}
    >
      <ul className="take-list">
        {takes.map((c) => {
          const name = baseName(c.file);
          const lines = linesOf(words?.find((m) => m.id === c.id)?.words ?? []);
          return (
            <li key={c.id} className="take">
              <button type="button" className="take-row" onClick={() => choose({ media: c.id, with_media: c.id, with_from: 0, with_to: c.duration }, name)}>
                <span className="take-name">{name}</span>
                <span className="take-meta">Whole take, {seconds(c.duration)}</span>
              </button>
              {c.transcribed && (!words || lines.length > 0) && (
                <details className="take-lines" open={openTake === c.id} onToggle={(e) => e.currentTarget.open && setOpenTake(c.id)}>
                  <summary>{failed ? "The lines couldn't load" : words ? `Pick a line (${lines.length})` : "Loading its lines…"}</summary>
                  {openTake === c.id && (
                    <ul>
                      {lines.map((l) => (
                        <li key={l.first}>
                          <button type="button" className="take-line" onClick={() => choose({ media: c.id, with_words: `${l.first}..${l.last}` }, name)}>
                            <span className="take-text">{l.text}</span>
                            <span className="take-meta">{seconds(l.end - l.start)}</span>
                          </button>
                        </li>
                      ))}
                    </ul>
                  )}
                </details>
              )}
            </li>
          );
        })}
      </ul>
    </Dialog>
  );
}

/** Where the menu opens from a key press on a focused clip: the playhead when it's inside the clip, else the clip's start. */
export function keyboardTime(seg: Segment): number {
  const t = playheadNow();
  return t >= seg.out_start && t < seg.out_end ? t : seg.out_start;
}

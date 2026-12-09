// SPDX-License-Identifier: AGPL-3.0-only

import { useRef, type RefObject } from "react";
import type { TrackV2 } from "../engine/timeline";
import { baseName } from "../lib/format";
import { removeTrack, setTrack } from "../state/edits";
import { TRACK_DEFAULT, TRACK_EXPANDED, TRACK_MAX, type TrackKind } from "../state/prefs";
import { useApp } from "../state/store";
import { Icon, type IconName } from "../ui/Icon";
import { Splitter } from "../ui/Splitter";

const KIND_ICON: Record<TrackKind, IconName> = { video: "trackVideo", audio: "trackAudio" };
const HIDDEN_REASON: Record<string, string> = {
  words_cut: "its words were cut",
  clip_left_out: "its clip is left out of the edit",
  past_the_end: "it would start after the video ends",
};

/** Header and lane share a height; the edges write it to both directly while dragging. */
export function useTrackHeights(scroller: RefObject<HTMLDivElement>) {
  const heights = useApp((s) => s.trackHeights);
  const shown = useRef(new Map<string, number>());
  const heightOf = (t: TrackV2) => Math.max(heights[t.id] ?? TRACK_DEFAULT[t.kind], TRACK_DEFAULT[t.kind]);
  const live = (t: TrackV2, edge: "top" | "bottom") => (h: number) => {
    const before = shown.current.get(t.id) ?? heightOf(t);
    shown.current.set(t.id, h);
    for (const el of scroller.current?.querySelectorAll<HTMLElement>(`[data-row="${t.id}"]`) ?? []) {
      el.style.height = `${h}px`;
    }
    if (edge === "top" && scroller.current) {
      scroller.current.scrollTop += h - before;
    }
  };
  const commit = (t: TrackV2) => (h: number) => {
    shown.current.delete(t.id);
    useApp.getState().setView({ trackHeights: { ...useApp.getState().trackHeights, [t.id]: h } });
  };
  return { heightOf, live, commit };
}

export function TrackHead({
  track,
  height,
  hidden,
  rows,
}: {
  track: TrackV2;
  height: number;
  hidden: { reason: string; file?: string | null }[];
  rows: ReturnType<typeof useTrackHeights>;
}) {
  const kind = track.kind;
  const usual = TRACK_DEFAULT[kind];
  const name = track.label ? `${track.name} ${track.label}` : track.name;
  const edge = {
    orientation: "horizontal" as const,
    value: height,
    min: usual,
    max: TRACK_MAX,
    defaultValue: usual,
    step: 8,
    tip: "Drag to resize. Double-click to expand or shrink back",
    onDoubleClickValue: () => (height === usual ? TRACK_EXPANDED[kind] : usual),
    onCommit: rows.commit(track),
  };
  const hiddenTip = hidden.map((h) => `${baseName(h.file ?? "A clip")} is off the timeline: ${HIDDEN_REASON[h.reason] ?? h.reason}`).join(". ");
  const picked = useApp((s) => s.selected?.kind === "track" && s.selected.id === track.id);
  const label = (
    <>
      <Icon name={KIND_ICON[kind]} />
      <span>{track.name}</span>
      {track.label && <span className="tsub">{track.label}</span>}
    </>
  );
  return (
    <div className={`thead${track.hidden || track.muted ? " off" : ""}${picked ? " picked" : ""}`} data-row={track.id} style={{ height }}>
      <button
        type="button"
        className="tname"
        aria-pressed={picked}
        aria-label={`${name}: select every clip on it`}
        data-tip={picked ? "Selected: every clip on this track" : "Select every clip on this track"}
        onClick={() => useApp.setState({ selected: picked ? null : { kind: "track", id: track.id }, selectedMore: [] })}
      >
        {label}
      </button>
      {hidden.length > 0 && (
        <span className="thidden" tabIndex={0} data-tip={hiddenTip} aria-label={hiddenTip}>
          {hidden.length} off
        </span>
      )}
      {kind === "video" && (
        <button
          type="button"
          className="tbtn"
          aria-label={track.hidden ? `Show ${track.name}` : `Hide ${track.name}`}
          aria-pressed={track.hidden}
          data-tip={track.hidden ? `Show ${track.name}` : `Hide ${track.name}`}
          onClick={() => void setTrack(track.id, { hidden: !track.hidden })}
        >
          <Icon name={track.hidden ? "eyeOff" : "eye"} size={14} />
        </button>
      )}
      {kind === "audio" && (
        <button
          type="button"
          className="tbtn"
          aria-label={track.muted ? `Unmute ${track.name}` : `Mute ${track.name}`}
          aria-pressed={track.muted}
          data-tip={track.muted ? `Unmute ${track.name}` : `Mute ${track.name}`}
          onClick={() => void setTrack(track.id, { muted: !track.muted })}
        >
          <Icon name={track.muted ? "speakerOff" : "speaker"} size={14} />
        </button>
      )}
      <button
        type="button"
        className="tbtn"
        aria-label={track.locked ? `Unlock ${track.name}` : `Lock ${track.name}`}
        aria-pressed={track.locked}
        data-tip={track.locked ? `Unlock ${track.name}` : `Lock ${track.name}`}
        onClick={() => void setTrack(track.id, { locked: !track.locked })}
      >
        <Icon name={track.locked ? "lock" : "unlock"} size={14} />
      </button>
      {track.main && <span className="tbtn-gap" aria-hidden="true" />}
      {!track.main && (
        <button
          type="button"
          className="tbtn del"
          aria-label={`Delete ${name} track`}
          aria-disabled={track.locked ? true : undefined}
          data-tip={track.locked ? `Unlock ${track.name} to delete it` : `Delete ${track.name}`}
          onClick={() => {
            if (!track.locked) void removeTrack(track.id);
          }}
        >
          <Icon name="trash" size={14} />
        </button>
      )}
      <Splitter {...edge} label={`Resize the ${name} track from its top`} edge="top" invert focusable={false} className="track-edge top" style={{ top: 0 }} onLive={rows.live(track, "top")} />
      <Splitter {...edge} label={`Resize the ${name} track`} edge="bottom" className="track-edge bottom" style={{ bottom: 0 }} onLive={rows.live(track, "bottom")} />
    </div>
  );
}

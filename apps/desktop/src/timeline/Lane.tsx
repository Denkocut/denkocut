// SPDX-License-Identifier: AGPL-3.0-only

import { useMemo, type KeyboardEvent, type MouseEvent, type ReactNode } from "react";
import type { PlacedItem, TimelineV2, TrackV2 } from "../engine/timeline";
import { baseName, timecode } from "../lib/format";
import { deleteSelected, inspect, unplaceAndCloseGap, unplaceItem } from "../state/edits";
import { movePlayhead } from "../state/playback";
import { pieceOf, type Segment } from "../state/selection";
import { shiftPick } from "../state/multiSelect";
import { useApp, type Selection } from "../state/store";
import { placedName } from "../graphics/model";
import { previewKind } from "../player/engine";
import { ChangeBands } from "./ChangeBands";
import { useIsMediaLit } from "../state/marks";
import { TRANSITION_LABELS, isMenuKey, keyboardTime, openClipMenu } from "./ClipMenu";
import { onClipDown, type ClipInfo } from "./clipGestures";
import { beginDrag, type DragPayload } from "./drag";
import { Wave } from "./Wave";
import { Icon } from "../ui/Icon";

const db = (v: number) => `${v < 0 ? "−" : "+"}${Math.abs(Math.round(v * 10) / 10)} dB`;
/** A ramp's ends as percentages (the engine may give rates, 0.1–4, or percentages, 10–400). */
const pct = (v: number) => Math.round(v <= 4 ? v * 100 : v);

/** The badges a clip carries, most important first: reversed, speed or ramp, volume. */
function badgesFor(c: { speed: number; reverse?: boolean | null; ramp?: { from: number; to: number } | null; gain_db?: number | null }, sound: boolean): string[] {
  const out: string[] = [];
  if (!sound && c.reverse) out.push("◀ Reverse");
  if (!sound && c.ramp) out.push(`Ramp ${pct(c.ramp.from)}→${pct(c.ramp.to)}%`);
  else if (!sound && Math.abs(c.speed - 1) >= 0.001) out.push(`${Math.round(c.speed * 100)}%`);
  if (sound && c.gain_db && Math.abs(c.gain_db) >= 0.05) out.push(db(c.gain_db));
  return out;
}

function Badges({ list, width }: { list: string[]; width: number }) {
  let room = width - 52;
  const shown = list.filter((b) => {
    const need = b.length * 6.5 + 12;
    if (need > room) return false;
    room -= need;
    return true;
  });
  if (shown.length === 0) return null;
  return (
    <span className="badges">
      {shown.map((b) => (
        <span key={b} className="speed-badge">
          {b}
        </span>
      ))}
    </span>
  );
}

/** Seconds a dipping sound eases down before speech and back up after (the engine's duck.rs). */
const DUCK_LEAD = 0.3;
const DUCK_RELEASE = 0.6;

/** Where a sound that dips under speech is down, from its own start, in seconds. */
function dips(item: PlacedItem, speech: TimelineV2["speech"]): [number, number][] {
  if (item.duck_db >= 0) return [];
  const stop = item.plays_to ?? item.out_end;
  return speech
    .map(([a, b]): [number, number] => [Math.max(item.out_start, a - DUCK_LEAD) - item.out_start, Math.min(stop, b + DUCK_RELEASE) - item.out_start])
    .filter(([a, b]) => b > a);
}

function PlacedBlock({ item, num, pps, height, locked, selected, speech }: { item: PlacedItem; num: number; pps: number; height: number; locked: boolean; selected: boolean; speech: TimelineV2["speech"] }) {
  const width = Math.max(2, (item.out_end - item.out_start) * pps);
  const name = placedName(item);
  const lit = useIsMediaLit(item.media_id);
  const playsTo = item.plays_to != null ? `, plays to ${timecode(item.plays_to)}, where the video ends` : "";
  const fades = [
    item.fade_in > 0 ? `fades in over ${item.fade_in} s` : "",
    item.fade_out > 0 ? `fades out over ${item.fade_out} s` : "",
    item.duck_db < 0 ? `dips ${Math.abs(item.duck_db)} dB under speech` : "",
  ]
    .filter(Boolean)
    .join(", ");
  const label = `Clip ${num}, ${name}, ${timecode(item.out_start)} to ${timecode(item.out_end)}${playsTo}${fades ? `, ${fades}` : ""}${item.status === "proposed" ? ", waiting for review" : ""}`;
  const select = () => useApp.setState({ selected: { kind: "placed", id: item.id } });
  const picked = useApp((st) => st.selectedMore.some((m) => m.kind === "placed" && m.id === item.id));
  const info: ClipInfo = {
    outStart: item.out_start,
    outEnd: item.out_end,
    speed: item.speed,
    pps,
    locked: locked || item.status === "proposed",
    still: item.media_kind === "image",
    item: item.id,
    target: { item: item.id },
    select,
    startMove: (e, onClick) => {
      select();
      const left = e.currentTarget.getBoundingClientRect().left;
      const payload: DragPayload = { kind: item.media_kind, label: name, length: item.out_end - item.out_start, move: item.id, grab: (e.clientX - left) / pps };
      beginDrag(e.nativeEvent, e.currentTarget, payload, onClick);
    },
  };
  const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    if ((e.key === "Delete" || e.key === "Backspace") && !locked && item.status === "applied") {
      e.preventDefault();
      e.stopPropagation();
      void (e.shiftKey ? unplaceAndCloseGap(item.id) : unplaceItem(item.id));
    } else if (e.key === "Enter") {
      e.preventDefault();
      if (!(e.shiftKey && shiftPick({ kind: "placed", id: item.id }))) select();
    } else if (isMenuKey(e)) {
      e.preventDefault();
      e.stopPropagation();
      select();
      openClipMenu({ kind: "placed", item }, e.currentTarget);
    }
  };
  return (
    <div
      className={`item ${item.media_kind}${item.status === "proposed" ? " waiting" : ""}${selected || picked ? " selected" : ""}${lit ? " lit" : ""}`}
      style={{ left: item.out_start * pps, width }}
      role="button"
      tabIndex={0}
      aria-label={`${label}${item.graded ? ", graded" : ""}`}
      aria-pressed={selected || picked}
      aria-haspopup="menu"
      data-item={item.id}
      onPointerDown={(e) => {
        if (e.shiftKey && e.button === 0 && shiftPick({ kind: "placed", id: item.id })) {
          e.stopPropagation();
          return;
        }
        onClipDown(e, info);
      }}
      onDoubleClick={() => {
        select();
        inspect();
      }}
      onContextMenu={(e) => {
        e.preventDefault();
        select();
        openClipMenu({ kind: "placed", item }, { x: e.clientX, y: e.clientY });
      }}
      onKeyDown={onKeyDown}
      onFocus={(e) => {
        if (e.currentTarget.matches(":focus-visible")) select();
      }}
    >
      {item.media_kind === "audio" && item.levels && <Wave levels={item.levels} width={width} height={height - 2} />}
      {width > 16 + 7 * String(num).length && <span className="clip-num">{num}</span>}
      {width > 44 && <span className="item-name">{name}</span>}
      <Badges list={badgesFor(item, item.media_kind === "audio")} width={width} />
      {item.graded && width > 14 && <Icon name="color" size={10} className="graded-mark" />}
      {/* Past the end of the main video: kept whole to trim, but it doesn't play there. */}
      {item.plays_to != null && <span className="past-end" style={{ left: (item.plays_to - item.out_start) * pps }} aria-hidden="true" />}
      {item.fade_in > 0 && <span className="fade-in" style={{ width: item.fade_in * pps }} aria-hidden="true" />}
      {dips(item, speech).map(([a, b]) => (
        <span key={a} className="ducked" style={{ left: a * pps, width: (b - a) * pps }} aria-hidden="true" />
      ))}
      {item.fade_out > 0 && (
        <span className="fade-out" style={{ left: ((item.plays_to ?? item.out_end) - item.out_start - item.fade_out) * pps, width: item.fade_out * pps }} aria-hidden="true" />
      )}
    </div>
  );
}

// Keyed by where a clip sits, so an edit redraws it fresh (and drops any
// in-progress trim preview written to its style).
const keyOf = (s: Segment) => `${s.kind}-${s.media_id}-${s.src_start}-${s.src_end}-${s.out_start}`;

const samePiece = (sel: Selection | null, s: Segment) =>
  sel?.kind === "piece" && sel.media === s.media_id && Math.abs(sel.from - s.src_start) < 0.001 && Math.abs(sel.to - s.src_end) < 0.001 && Math.abs(sel.at - (s.out_start + s.out_end) / 2) < (s.out_end - s.out_start) / 2 + 0.001;

function soundNote(audioCuts: TimelineV2["cuts"], s: Segment): string {
  if (audioCuts.length === 0) return "";
  const at = (t: number) => audioCuts.find((c) => Math.abs(c.at - t) < 0.02)?.audio;
  const start = at(s.out_start);
  const end = at(s.out_end);
  const notes = [];
  if (start?.kind === "l") notes.push(`the clip before's sound carries on for ${start.seconds} s`);
  if (start?.kind === "j") notes.push(`its sound starts ${start.seconds} s early`);
  if (end?.kind === "l") notes.push(`its sound carries on ${end.seconds} s past the cut`);
  if (end?.kind === "j") notes.push(`the next clip's sound starts ${end.seconds} s early`);
  return notes.length ? `, ${notes.join(", ")}` : "";
}

function Piece({
  s,
  num,
  audioCuts,
  tone,
  sound,
  pps,
  height,
  locked,
  selected,
}: {
  s: Segment;
  /** Its place among the main video's pieces, from 1. */
  num: number;
  audioCuts: TimelineV2["cuts"];
  tone: number;
  sound: boolean;
  pps: number;
  height: number;
  locked: boolean;
  selected: Selection | null;
}) {
  const width = Math.max(1, (s.out_end - s.out_start) * pps - 1);
  const name = baseName(s.file);
  const frozen = s.kind === "freeze";
  const mySide = sound ? "sound" : "picture";
  const lit = useIsMediaLit(s.media_id);
  const picked = useApp((st) => st.selectedMore.some((m) => samePiece(m, s)));
  const isSelected = picked || (samePiece(selected, s) && (selected?.kind !== "piece" || !selected.side || selected.side === mySide));
  const select = (alt: boolean) => {
    const linked = useApp.getState().linked;
    useApp.setState({ selected: pieceOf(s, linked && !alt ? undefined : mySide) });
  };
  const off = sound ? s.sound_off : s.picture_off;
  const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    if ((e.key === "Delete" || e.key === "Backspace") && !locked) {
      e.preventDefault();
      e.stopPropagation();
      if (!samePiece(useApp.getState().selected, s)) select(false);
      void deleteSelected(e.shiftKey);
    } else if (e.key === "Enter") {
      e.preventDefault();
      if (!(e.shiftKey && shiftPick(pieceOf(s)))) select(e.altKey);
    } else if (isMenuKey(e)) {
      e.preventDefault();
      e.stopPropagation();
      if (!samePiece(useApp.getState().selected, s)) select(false);
      openClipMenu({ kind: "piece", seg: s, at: keyboardTime(s) }, e.currentTarget);
    }
  };
  const onContextMenu = (e: MouseEvent<HTMLDivElement>) => {
    e.preventDefault();
    if (!samePiece(useApp.getState().selected, s)) select(e.altKey);
    const at = s.out_start + (e.clientX - e.currentTarget.getBoundingClientRect().left) / pps;
    openClipMenu({ kind: "piece", seg: s, at }, { x: e.clientX, y: e.clientY });
  };
  const what = frozen ? `Freeze frame of ${name}, ${(s.seconds ?? s.out_end - s.out_start).toFixed(1)} s` : `${name}${sound ? " sound" : ""}`;
  return (
    <div
      className={`clip piece ${sound ? "sound" : `tone-${tone}`}${frozen ? " freeze" : ""}${isSelected ? " selected" : ""}${lit ? " lit" : ""}`}
      style={{ left: s.out_start * pps, width }}
      role="button"
      tabIndex={0}
      aria-label={`Clip ${num}, ${what}, ${timecode(s.out_start)} to ${timecode(s.out_end)}${sound ? soundNote(audioCuts, s) : s.graded ? ", graded" : ""}`}
      aria-pressed={isSelected}
      aria-haspopup="menu"
      data-item={`${s.media_id}@${s.src_start}@${s.out_start}`}
      onPointerDown={(e) => {
        if (e.shiftKey && e.button === 0 && shiftPick(pieceOf(s))) {
          e.stopPropagation();
          return;
        }
        const alt = e.altKey;
        onClipDown(e, {
          outStart: s.out_start,
          outEnd: s.out_end,
          speed: s.speed,
          pps,
          locked,
          still: frozen,
          target: { at: (s.out_start + s.out_end) / 2 },
          select: () => select(alt),
          startMove: (ev, onClick) => {
            select(alt);
            const left = ev.currentTarget.getBoundingClientRect().left;
            const payload: DragPayload = {
              kind: "video",
              label: name,
              length: s.out_end - s.out_start,
              media: s.media_id,
              grab: (ev.clientX - left) / pps,
              piece: { from: s.src_start, length: s.src_end - s.src_start },
            };
            beginDrag(ev.nativeEvent, ev.currentTarget, payload, onClick);
          },
        });
      }}
      onDoubleClick={() => {
        select(false);
        inspect();
      }}
      onContextMenu={onContextMenu}
      onKeyDown={onKeyDown}
      onFocus={(e) => {
        if (e.currentTarget.matches(":focus-visible")) select(false);
      }}
    >
      {sound && <Wave levels={s.levels} width={width} height={height - 2} />}
      {width > 16 + 7 * String(num).length && <span className="clip-num">{num}</span>}
      {!sound && width > 44 && <span className="item-name">{frozen ? `Freeze ${(s.seconds ?? s.out_end - s.out_start).toFixed(1).replace(/\.0$/, "")} s` : name}</span>}
      {off.map(([a, b]) => {
        const w = (b - a) * pps;
        return (
          <span key={a} className={`off-band ${mySide}`} style={{ left: (a - s.out_start) * pps, width: w }} title={sound ? "Sound silenced" : "Picture blanked"}>
            {w > 64 && height > 22 && (sound ? "Silenced" : "No picture")}
          </span>
        );
      })}
      {!frozen && <Badges list={badgesFor(s, sound)} width={width} />}
      {!sound && s.graded && width > 14 && <Icon name="color" size={10} className="graded-mark" />}
    </div>
  );
}

function Gap({ s, pps, height, locked, selected }: { s: Segment; pps: number; height: number; locked: boolean; selected: boolean }) {
  const width = Math.max(1, (s.out_end - s.out_start) * pps - 1);
  const select = () => useApp.setState({ selected: { kind: "gap", from: s.out_start, to: s.out_end } });
  return (
    <div
      className={`clip gap${selected ? " selected" : ""}`}
      style={{ left: s.out_start * pps, width }}
      role="button"
      tabIndex={0}
      aria-label={`Gap, ${(s.out_end - s.out_start).toFixed(1)} s of black and silence, ${timecode(s.out_start)} to ${timecode(s.out_end)}. Delete closes it`}
      aria-pressed={selected}
      aria-haspopup="menu"
      data-item={`gap@${s.out_start}`}
      onPointerDown={(e) => {
        if (e.button !== 0) return;
        e.stopPropagation();
        select();
        movePlayhead(s.out_start + (e.clientX - e.currentTarget.getBoundingClientRect().left) / pps);
      }}
      onContextMenu={(e) => {
        e.preventDefault();
        select();
        openClipMenu({ kind: "gap", seg: s }, { x: e.clientX, y: e.clientY });
      }}
      onKeyDown={(e) => {
        if ((e.key === "Delete" || e.key === "Backspace") && !locked) {
          e.preventDefault();
          e.stopPropagation();
          select();
          void deleteSelected();
        } else if (e.key === "Enter") {
          e.preventDefault();
          select();
        } else if (isMenuKey(e)) {
          e.preventDefault();
          e.stopPropagation();
          select();
          openClipMenu({ kind: "gap", seg: s }, e.currentTarget);
        }
      }}
      onFocus={(e) => {
        if (e.currentTarget.matches(":focus-visible")) select();
      }}
    >
      {width > 36 && height > 18 && <span className="item-name">Gap</span>}
    </div>
  );
}

function TransitionMark({ cut, pps, selected }: { cut: TimelineV2["cuts"][number]; pps: number; selected: boolean }) {
  const t = cut.transition;
  if (!t) return null;
  const kind = previewKind(t);
  const name = t.dips && t.kind !== "dip" && t.kind !== "black" ? `${TRANSITION_LABELS[kind]} (there's no footage past this cut to blend, so it dips to black)` : TRANSITION_LABELS[kind];
  const label = `${name}, ${t.duration.toFixed(2).replace(/0$/, "")} s, at ${timecode(cut.at)}`;
  const width = Math.max(12, t.duration * pps);
  const short = { dissolve: "Dissolve", black: "Black", white: "White", wipe: "Wipe", push: "Push" }[kind];
  const pick = () => useApp.setState({ selected: { kind: "transition", at: cut.at } });
  return (
    <button
      type="button"
      className={`tx-mark ${kind}${selected ? " selected" : ""}`}
      style={{ left: cut.at * pps - width / 2, width }}
      aria-label={label}
      aria-pressed={selected}
      aria-haspopup="menu"
      data-tip={`${label}. Right-click to change it; Delete removes it`}
      data-item={`tx@${cut.at}`}
      onPointerDown={(e) => {
        e.stopPropagation();
        if (e.button === 0) pick();
      }}
      onClick={pick}
      onContextMenu={(e) => {
        e.preventDefault();
        pick();
        openClipMenu({ kind: "cut", at: cut.at }, { x: e.clientX, y: e.clientY });
      }}
      onKeyDown={(e) => {
        if (e.key === "Delete" || e.key === "Backspace") {
          e.preventDefault();
          e.stopPropagation();
          pick();
          void deleteSelected();
        } else if (isMenuKey(e)) {
          e.preventDefault();
          e.stopPropagation();
          pick();
          openClipMenu({ kind: "cut", at: cut.at }, e.currentTarget);
        }
      }}
    >
      {width >= 52 && <span className="tx-label">{short}</span>}
    </button>
  );
}

function SoundLead({ cut, pps, height }: { cut: TimelineV2["cuts"][number]; pps: number; height: number }) {
  const a = cut.audio;
  if (!a || a.kind === "straight" || a.seconds <= 0) return null;
  const width = a.seconds * pps;
  const left = a.kind === "j" ? (cut.at - a.seconds) * pps : cut.at * pps;
  const text = `${a.kind === "j" ? "J" : "L"} ${a.seconds} s`;
  return (
    <span className={`sound-lead ${a.kind}`} style={{ left, width }} aria-hidden="true">
      {height > 18 && width > 22 && <span>{width > 46 ? text : a.kind.toUpperCase()}</span>}
    </span>
  );
}

export function Lane({ track, timeline, pps, height, selected, mainLocked }: { track: TrackV2; timeline: TimelineV2; pps: number; height: number; selected: Selection | null; mainLocked: boolean }) {
  const audioCuts = useMemo(() => timeline.cuts.filter((c) => !c.continuous && c.audio && c.audio.kind !== "straight"), [timeline.cuts]);
  const mediaOrder = useMemo(() => [...new Set(timeline.segments.filter((s) => s.kind !== "gap").map((s) => s.media_id))], [timeline.segments]);
  const pieceNums = useMemo(() => new Map(timeline.segments.filter((s) => s.kind !== "gap").map((s, i) => [keyOf(s), i + 1])), [timeline.segments]);
  const itemNums = useMemo(() => new Map([...track.items].sort((a, b) => a.out_start - b.out_start).map((it, i) => [it.id, i + 1])), [track.items]);
  let content: ReactNode;
  if (track.id === "v1") {
    content =
      timeline.segments.length === 0 ? (
        <span className="lane-hint">Drag a video here from Media</span>
      ) : (
        <>
          {timeline.segments.map((s) =>
            s.kind === "gap" ? (
              <Gap
                key={keyOf(s)}
                s={s}
                pps={pps}
                height={height}
                locked={mainLocked}
                selected={selected?.kind === "gap" && Math.abs(selected.from - s.out_start) < 0.02}
              />
            ) : (
              <Piece key={keyOf(s)} s={s} num={pieceNums.get(keyOf(s)) ?? 0} audioCuts={audioCuts} tone={mediaOrder.indexOf(s.media_id) % 3} sound={false} pps={pps} height={height} locked={mainLocked} selected={selected} />
            ),
          )}
          {timeline.cuts
            .filter((c) => c.transition && !c.continuous)
            .map((c) => (
              <TransitionMark key={`tx-${c.at}`} cut={c} pps={pps} selected={selected?.kind === "transition" && Math.abs(selected.at - c.at) < 0.05} />
            ))}
        </>
      );
  } else if (track.id === "a1") {
    content = (
      <>
        {timeline.segments
          .filter((s) => s.kind !== "gap" && s.has_audio)
          .map((s) => (
            <Piece key={keyOf(s)} s={s} num={pieceNums.get(keyOf(s)) ?? 0} audioCuts={audioCuts} tone={0} sound pps={pps} height={height} locked={mainLocked} selected={selected} />
          ))}
        {timeline.cuts
          .filter((c) => c.audio && !c.continuous)
          .map((c) => (
            <SoundLead key={`au-${c.at}`} cut={c} pps={pps} height={height} />
          ))}
      </>
    );
  } else {
    content = track.items.map((item) => (
      <PlacedBlock
        key={`${item.id}-${item.out_start}-${item.out_end}-${item.src_in}`}
        item={item}
        num={itemNums.get(item.id) ?? 0}
        pps={pps}
        height={height}
        locked={track.locked}
        selected={selected?.kind === "placed" && selected.id === item.id}
        speech={timeline.speech}
      />
    ));
  }
  return (
    <div
      className={`lane${track.hidden || track.muted ? " off" : ""}${track.locked ? " is-locked" : ""}${selected?.kind === "track" && selected.id === track.id ? " picked" : ""}`}
      data-row={track.id}
      data-lane={track.id}
      data-accepts={track.accepts.join(" ")}
      style={{ height }}
    >
      {content}
      <ChangeBands lane={track.id} pps={pps} />
    </div>
  );
}

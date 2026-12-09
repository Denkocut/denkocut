// SPDX-License-Identifier: AGPL-3.0-only
// The timecode is written straight to the page while playing, so playback
// never re-renders this component.

import { useEffect, useRef, useState } from "react";
import type { Target } from "../engine";
import { Player } from "../player/Player";
import { SHAPES, shapeLabel, usePreviewShape } from "../player/shape";
import { ScopesPane } from "./ScopesPane";
import { stepFrames } from "../state/playback";
import { playback } from "../state/playback";
import { useApp } from "../state/store";
import { refresh } from "../state/tasks";
import { timecode } from "../lib/format";
import { Button, Tool } from "../ui/Button";
import { Icon } from "../ui/Icon";
import { Menu, type MenuEntry } from "../ui/Menu";
import { jumpChange, useChangeRows } from "../panels/changes/store";

export function toggleFullscreen(): void {
  const frame = document.querySelector<HTMLElement>(".frame");
  if (!frame) return;
  if (document.fullscreenElement) void document.exitFullscreen();
  else void frame.requestFullscreen().catch(() => undefined);
}

function setShape(shape: Target): void {
  if (useApp.getState().previewShape === shape) return;
  useApp.setState({ previewShape: shape });
  void refresh();
}

/** Only the preview plays at them; the edit and its exports keep their speed. */
const SPEEDS = [0.25, 0.5, 1, 1.25, 1.5, 2];
const speedLabel = (s: number) => `${s}×`;

function ChoiceMenu({ label, value, items, side }: { label: string; value: string; items: MenuEntry[]; side: "top" | "bottom-end" }) {
  const ref = useRef<HTMLButtonElement>(null);
  const [menu, setMenu] = useState<{ keyboard: boolean } | null>(null);
  return (
    <>
      <Button
        ref={ref}
        variant="ghost"
        className="stage-choice"
        aria-haspopup="menu"
        aria-expanded={menu !== null}
        data-tip={label}
        onClick={(e) => setMenu((m) => (m ? null : { keyboard: e.detail === 0 }))}
      >
        <span className="sr-only">{label} </span>
        {value}
        <Icon name="caretDown" />
      </Button>
      <Menu open={menu !== null} anchor={ref} items={items} label={label} side={side} openedWithKeyboard={menu?.keyboard} onClose={() => setMenu(null)} />
    </>
  );
}

function ShapeMenu({ shape }: { shape: Target }) {
  const items: MenuEntry[] = SHAPES.map((s) => ({
    kind: "radio",
    id: s.id,
    label: s.label,
    detail: s.detail,
    checked: s.id === shape,
    onSelect: () => setShape(s.id),
  }));
  return <ChoiceMenu label="Preview shape" value={shapeLabel(shape)} items={items} side="bottom-end" />;
}

function SpeedMenu() {
  const speed = useApp((s) => s.previewSpeed);
  const items: MenuEntry[] = SPEEDS.map((s) => ({
    kind: "radio",
    id: `speed-${s}`,
    label: speedLabel(s),
    checked: s === speed,
    onSelect: () => playback.setSpeed(s),
  }));
  return <ChoiceMenu label="Preview speed" value={speedLabel(speed)} items={items} side="top" />;
}

export function StageFrame() {
  const length = useApp((s) => s.timeline?.duration ?? s.status?.edit.planned_duration ?? 0);
  const playhead = useApp((s) => s.playhead);
  const hasEdit = useApp((s) => Boolean(s.timeline?.segments.length));
  const noChanges = useChangeRows().some((r) => r.at !== null) ? false : "No changes on the timeline yet";
  const [playing, setPlaying] = useState(playback.playing);
  const tc = useRef<HTMLSpanElement>(null);

  useEffect(
    () =>
      playback.subscribe((t, isPlaying) => {
        if (tc.current) tc.current.textContent = timecode(t);
        setPlaying((was) => (was === isPlaying ? was : isPlaying));
      }),
    [],
  );

  const noEdit = hasEdit ? false : "Put a video on V1 first";
  // Scopes sit beside the frame while Color is open; the frame shrinks to make room.
  const scopes = useApp((s) => s.tab === "color");
  const shape = usePreviewShape();
  return (
    <div className={scopes ? "stage with-scopes" : "stage"} data-shape={shape}>
      <div className="stagecol">
        <div className="stage-top">
          <ShapeMenu shape={shape} />
        </div>
        <div className="frame" data-shape={shape}>
          <Player />
        </div>
        <div className="transport-bar">
          <span className="tc">
            <span ref={tc}>{timecode(playhead)}</span>
            <span className="tc-total">/ {timecode(length)}</span>
          </span>
          <div className="transport">
            <Tool label="Previous change" icon="prevChange" className="tb-change" disabled={noChanges} onClick={() => jumpChange(-1)} />
            <Tool label="Back one frame" icon="chevronLeft" keys="ArrowLeft" disabled={noEdit} onClick={() => stepFrames(-1)} />
            <button
              type="button"
              className="play"
              aria-label={playing ? "Pause" : "Play"}
              aria-disabled={hasEdit ? undefined : "true"}
              aria-keyshortcuts="Space"
              data-tip={playing ? "Pause (Space or K)" : "Play (Space or L)"}
              onClick={() => {
                if (hasEdit) playback.toggle();
              }}
            >
              <Icon name={playing ? "pause" : "play"} />
            </button>
            <Tool label="Forward one frame" icon="chevronRight" keys="ArrowRight" disabled={noEdit} onClick={() => stepFrames(1)} />
            <Tool label="Next change" icon="nextChange" className="tb-change" disabled={noChanges} onClick={() => jumpChange(1)} />
          </div>
          <div className="tb-right">
            <SpeedMenu />
            <Tool label="Full screen" icon="fullscreen" keys="F" disabled={noEdit} onClick={toggleFullscreen} />
          </div>
        </div>
      </div>
      {scopes && <ScopesPane />}
    </div>
  );
}

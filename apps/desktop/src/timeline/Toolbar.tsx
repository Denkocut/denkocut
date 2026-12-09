// SPDX-License-Identifier: AGPL-3.0-only

import { useRef, type KeyboardEvent } from "react";
import { useShallow } from "zustand/react/shallow";
import { addMarkerAtPlayhead, addTransitionNear, closeAllGaps, deleteAndCloseGap, deleteSelected, openSpeed, redo, splitAtPlayhead, trackWithGaps, undo } from "../state/edits";
import { playheadNow } from "../state/playback";
import { spanOf } from "../state/selection";
import { useApp } from "../state/store";
import { Tool } from "../ui/Button";
import { zoomStep } from "./geometry";
import { setZoom } from "./zoom";

/** The zoom slider runs from 1× to the project's closest zoom on a log scale, so each stretch of it zooms by the same factor. */
const sliderOf = (zoom: number, max: number) => Math.round((Math.log(zoom) / Math.log(max)) * 100);
const zoomOf = (position: number, max: number) => Math.round(max ** (position / 100) * 100) / 100;
const zoomText = (zoom: number) => `${Math.round(zoom * 10) / 10}×`;

export function Toolbar() {
  const { timeline, zoom, zoomMax, snap, selected, tool, linked, canUndo, canRedo } = useApp(
    useShallow((s) => ({
      timeline: s.timeline,
      zoom: s.zoom,
      zoomMax: s.zoomMax,
      snap: s.snap,
      selected: s.selected,
      tool: s.tool,
      linked: s.linked,
      canUndo: Boolean(s.status?.edit.undo),
      canRedo: Boolean(s.status?.edit.redo),
    })),
  );
  const barRef = useRef<HTMLDivElement>(null);
  const setView = useApp((s) => s.setView);

  const onBarKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    if (e.key !== "ArrowLeft" && e.key !== "ArrowRight") return;
    const tools = [...(barRef.current?.querySelectorAll<HTMLButtonElement>("button") ?? [])];
    const at = tools.indexOf(document.activeElement as HTMLButtonElement);
    if (at < 0) return;
    e.preventDefault();
    tools[(at + (e.key === "ArrowRight" ? 1 : -1) + tools.length) % tools.length]?.focus();
  };

  const noMain = timeline?.segments.length ? false : "Put a video on V1 first";
  const hasCuts = Boolean(timeline?.cuts.some((c) => !c.continuous));
  const clipPicked = selected?.kind === "placed" || selected?.kind === "piece" || selected?.kind === "gap";
  const gapTrack = timeline ? trackWithGaps() : null;
  const pickedSpan = spanOf(timeline, selected);
  const speedBlocked = pickedSpan ? (pickedSpan.still ? "A still has no speed; trim it to change how long it shows" : false) : "Select a clip on the timeline first";

  return (
    <div ref={barRef} className="toolbar-row" role="toolbar" aria-label="Timeline tools" onKeyDown={onBarKeyDown}>
      <div className="toolbar">
        <Tool label="Undo" icon="undo" keys="Mod+Z" disabled={canUndo ? false : "Nothing to undo"} onClick={() => void undo()} />
        <Tool label="Redo" icon="redo" keys="Mod+Shift+Z" disabled={canRedo ? false : "Nothing to redo"} onClick={() => void redo()} />
        <span className="tool-sep" aria-hidden="true" />
        <Tool label="Select: drag to move, drag an edge to trim" icon="select" keys="V" pressed={tool === "select"} onClick={() => useApp.setState({ tool: "select" })} />
        <Tool label="Cut: click a clip to split it there" icon="cut" keys="C" pressed={tool === "cut"} onClick={() => useApp.setState({ tool: "cut" })} />
        <Tool label="Ripple trim: drag an edge; what follows moves along" icon="ripple" keys="B" pressed={tool === "ripple"} onClick={() => useApp.setState({ tool: "ripple" })} />
        <Tool label="Slip: drag a clip to show earlier or later footage" icon="slip" keys="Y" pressed={tool === "slip"} onClick={() => useApp.setState({ tool: "slip" })} />
        <span className="tool-sep" aria-hidden="true" />
        <Tool label="Split at playhead" icon="split" keys="S" disabled={noMain} onClick={() => void splitAtPlayhead()} />
        <Tool label="Delete and close gap" icon="rippleDelete" keys="Shift+Delete" disabled={clipPicked ? false : "Select a clip on the timeline first"} onClick={() => void deleteAndCloseGap()} />
        <Tool label="Close all gaps" icon="closeGaps" disabled={gapTrack ? false : "No gaps on any track"} onClick={() => void closeAllGaps()} />
        <span className="tool-sep" aria-hidden="true" />
        <Tool
          label="Add a transition at the cut nearest the playhead"
          icon="transition"
          keys="Mod+D"
          disabled={hasCuts ? false : "The main video has no cuts yet"}
          onClick={() => void addTransitionNear(playheadNow())}
        />
        <Tool label="Speed and duration" icon="speed" keys="Mod+R" disabled={speedBlocked} onClick={openSpeed} />
        <span className="tool-sep" aria-hidden="true" />
        <Tool label="Snap" icon="snap" keys="N" pressed={snap} onClick={() => setView({ snap: !snap })} />
        <Tool
          label={linked ? "Link video and audio: on. Alt-click picks one side" : "Link video and audio: off"}
          icon="link"
          keys="Mod+Shift+L"
          pressed={linked}
          onClick={() => setView({ linked: !linked })}
        />
        <Tool label="Add marker at the playhead" icon="marker" keys="M" disabled={noMain} onClick={() => void addMarkerAtPlayhead()} />
      </div>
      <div className="toolbar-end">
        {selected && selected.kind !== "track" && (
          <Tool
            label={selected.kind === "gap" ? "Close the gap" : selected.kind === "piece" && !selected.side ? "Delete, leaving a gap" : "Delete the selection"}
            icon="trash"
            keys="Delete"
            danger
            onClick={() => void deleteSelected()}
          />
        )}
        <span className="zoomval" aria-live="polite">
          {zoomText(zoom)}
        </span>
        <Tool label="Zoom out" icon="zoomOut" keys="-" disabled={zoom <= 1 ? "Zoomed all the way out" : false} onClick={() => setZoom(zoomStep(zoom, -1, zoomMax))} />
        <span className="slider inline zoom-slider">
          <input
            type="range"
            min={0}
            max={100}
            step={1}
            value={sliderOf(zoom, zoomMax)}
            aria-label="Zoom"
            aria-valuetext={zoomText(zoom)}
            style={{ ["--p" as string]: `${sliderOf(zoom, zoomMax)}%` }}
            onChange={(e) => setZoom(zoomOf(Number(e.target.value), zoomMax))}
          />
        </span>
        <Tool label="Zoom in" icon="zoomIn" keys="=" disabled={zoom >= zoomMax - 1e-6 ? "Zoomed all the way in" : false} onClick={() => setZoom(zoomStep(zoom, 1, zoomMax))} />
        <Tool label="Fit timeline" icon="fit" keys="\" onClick={() => setZoom(1, 0)} />
      </div>
    </div>
  );
}

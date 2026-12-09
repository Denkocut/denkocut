// SPDX-License-Identifier: AGPL-3.0-only
// Nothing here edits the project locally.
//
// Performance: the timeline renders once per engine change. Dragging,
// scrubbing and resizing write styles straight to the page, and only the
// playhead line follows the playhead, so a long video or many clips never
// re-render React on every pointer move or key press. Nothing on it animates
// (Emil: no motion on high-frequency, direct-manipulation UI).

import { useCallback, useEffect, useLayoutEffect, useRef, useState, type PointerEvent as ReactPointerEvent, type UIEvent, type WheelEvent } from "react";
import { useShallow } from "zustand/react/shallow";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import type { MediaKindName, TrackV2 } from "../engine/timeline";
import { inTauri } from "../lib/bridge";
import { timecode } from "../lib/format";
import { addTrack, insertFootage, movePlaced, placeMedia, removeMarker } from "../state/edits";
import { lastFrame, movePlayhead, playheadNow } from "../state/playback";
import { importAndPlace } from "../state/project";
import { useApp } from "../state/store";
import { Spinner } from "../ui/bits";
import { Icon } from "../ui/Icon";
import { toast } from "../ui/Toast";
import { registerDropZone, type DragPayload, type DropZone } from "./drag";
import { dropTarget, type DropLane, type DropTarget } from "./dropTarget";
import { edgeScrollSpeed, GAP, HEAD_W, maxZoom, rulerLabel, snapPoints, snapTime, ticks, timelineEnd, zoomStep } from "./geometry";
import { ClipMenu, isMenuKey, openClipMenu } from "./ClipMenu";
import { CommentPins } from "./CommentPins";
import { Lane } from "./Lane";
import { PlayheadLine } from "./PlayheadLine";
import { PresenceMarkers } from "./PresenceMarkers";
import { Toolbar } from "./Toolbar";
import { TrackHead, useTrackHeights } from "./TrackHead";
import { setZoom, takeZoomAnchor } from "./zoom";

/** What kind of media a file from the computer is, by its extension (the engine checks it again on import). */
const kindOf = (path: string): MediaKindName =>
  /\.(mp3|wav|m4a|aac|flac|ogg|opus)$/i.test(path) ? "audio" : /\.(png|jpe?g|webp|heic)$/i.test(path) ? "image" : "video";

export function Timeline() {
  const { timeline, zoom, selected, tool } = useApp(useShallow((s) => ({ timeline: s.timeline, zoom: s.zoom, selected: s.selected, tool: s.tool })));
  const mainLocked = Boolean(timeline?.tracks.some((t) => (t.id === "v1" || t.id === "a1") && t.locked));
  const scroller = useRef<HTMLDivElement>(null);
  const grid = useRef<HTMLDivElement>(null);
  const ghost = useRef<HTMLDivElement>(null);
  // Where a drop is still being placed: the engine may take a while (a long
  // file's sound is read the first time it's on the timeline), so the ghost
  // stays there, with what's happening, until the change lands.
  const pendingEl = useRef<HTMLDivElement>(null);
  const pendingAt = useRef<{ time: number; length: number; caret: boolean; token: number } | null>(null);
  const playheadEl = useRef<HTMLDivElement>(null);
  const [viewport, setViewport] = useState(800);
  const rows = useTrackHeights(scroller);

  useLayoutEffect(() => {
    const el = scroller.current;
    if (!el) return;
    const measure = () => setViewport(Math.max(200, el.clientWidth - HEAD_W - GAP - 12));
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    return () => observer.disconnect();
  }, []);

  const contentW = Math.round(viewport * zoom);
  // Everything placed shows whole, so the timeline runs to whichever ends
  // last; an empty one still shows 30 s, so there's a scale to drop onto.
  const end = timeline ? timelineEnd(timeline) : 0;
  const span = end > 0 ? end : 30;
  const pps = contentW / span;
  // The ruler marks the screen it's on and one either side: zoomed in on a long project, all of it would be thousands of labels.
  const [screen, setScreen] = useState(0);
  const onScroll = (e: UIEvent<HTMLDivElement>) => {
    shown.current.left = e.currentTarget.scrollLeft;
    setScreen(Math.floor(e.currentTarget.scrollLeft / viewport));
  };
  const top = maxZoom(span, viewport);
  useEffect(() => {
    useApp.setState((s) => ({ zoomMax: top, zoom: Math.min(s.zoom, top) }));
  }, [top]);

  // A zoom change keeps the time under its anchor (the middle unless given) in
  // place. The scroll position comes from scroll events: by the time this
  // runs, zooming out has already shrunk the content and clamped scrollLeft.
  const shown = useRef({ zoom, pps, left: 0 });
  useLayoutEffect(() => {
    const el = scroller.current;
    if (el && shown.current.zoom !== zoom) {
      const anchor = takeZoomAnchor() ?? el.clientWidth / 2;
      const timeAt = (shown.current.left + anchor - HEAD_W - GAP) / shown.current.pps;
      el.scrollLeft = Math.max(0, timeAt * pps - anchor + HEAD_W + GAP);
    }
    shown.current = { zoom, pps, left: el?.scrollLeft ?? 0 };
  }, [zoom, pps]);

  // Keep the drop zone's view of the timeline current without re-registering per render.
  const latest = useRef({ timeline, pps });
  latest.current = { timeline, pps };
  const target = useRef<DropTarget | null>(null);
  const zoneRef = useRef<DropZone | null>(null);

  const holdGhost = useCallback((label: string, work: Promise<unknown>) => {
    const g = ghost.current;
    const p = pendingEl.current;
    const t = target.current;
    if (!g || !p || !t || g.style.display !== "block") return;
    const token = (pendingAt.current?.token ?? 0) + 1;
    const caret = g.classList.contains("caret");
    pendingAt.current = { time: t.time, length: caret ? 0 : parseFloat(g.style.width) / latest.current.pps, caret, token };
    p.style.cssText = `display: block; top: ${g.style.top}; height: ${g.style.height}; left: ${g.style.left}; width: ${g.style.width}`;
    p.className = caret ? "drop-ghost drop-pending caret" : "drop-ghost drop-pending";
    const text = p.querySelector(".drop-pending-text");
    if (text) text.textContent = label;
    void work.finally(() => {
      if (pendingAt.current?.token !== token) return;
      pendingAt.current = null;
      p.style.display = "none";
    });
  }, []);

  // A zoom while a drop is pending keeps its marker on its time.
  useLayoutEffect(() => {
    const at = pendingAt.current;
    const p = pendingEl.current;
    if (!at || !p) return;
    p.style.left = `${HEAD_W + GAP + at.time * pps}px`;
    if (!at.caret) p.style.width = `${Math.max(4, at.length * pps)}px`;
  }, [pps]);

  useEffect(() => {
    const hideGhost = () => {
      if (ghost.current) ghost.current.style.display = "none";
      for (const el of grid.current?.querySelectorAll(".drop-over") ?? []) el.classList.remove("drop-over");
    };
    const miss = () => {
      hideGhost();
      target.current = null;
      return null;
    };
    const zone: DropZone = {
      hover(x, y, payload) {
        const { timeline: tl, pps: scale } = latest.current;
        const hit = document.elementFromPoint(x, y)?.closest<HTMLElement>("[data-lane], [data-newtrack]");
        if (!tl || !hit || !grid.current?.contains(hit)) return miss();
        const newKind = hit.dataset.newtrack;
        const track = tl.tracks.find((t) => t.id === hit.dataset.lane);
        const lane: DropLane | null = newKind === "video" || newKind === "audio" ? { newTrack: newKind } : track ? { track } : null;
        if (!lane) return miss();
        const rect = hit.getBoundingClientRect();
        const result = dropTarget(tl, lane, (x - rect.left) / scale - (payload.grab ?? 0), payload, { pps: scale, playhead: playheadNow(), snap: useApp.getState().snap });
        target.current = result;
        hideGhost();
        const gridEl = grid.current;
        const landed =
          result.track === "new"
            ? result.newKind && gridEl.querySelector<HTMLElement>(`[data-newtrack="${result.newKind}"]`)
            : gridEl.querySelector<HTMLElement>(`[data-lane="${CSS.escape(result.track)}"]`);
        const row = landed || hit;
        row.classList.add("drop-over");
        const g = ghost.current;
        if (g) {
          const isV1 = result.track === "v1";
          g.style.display = "block";
          g.style.top = `${row.getBoundingClientRect().top - gridEl.getBoundingClientRect().top}px`;
          g.style.height = `${row.offsetHeight}px`;
          g.style.left = `${HEAD_W + GAP + result.time * scale}px`;
          g.style.width = isV1 ? "2px" : `${Math.max(4, payload.length * scale)}px`;
          g.className = `drop-ghost${result.valid ? "" : " invalid"}${isV1 ? " caret" : ""}`;
        }
        return result.hint;
      },
      leave: hideGhost,
      drop(x, y, payload) {
        this.hover(x, y, payload);
        const t = target.current;
        // Dropped where it can't go: say why (the drag chip said it too, but it's small).
        if (t && !t.valid) {
          toast({ text: `${t.reason}.` });
        } else if (t && payload.move) {
          holdGhost("Moving…", movePlaced(payload.move, t.track, t.time));
        } else if (t && payload.media && t.insert) {
          holdGhost("Inserting…", insertFootage(t.time, payload.media, 0, payload.length, payload.label));
        } else if (t && payload.media) {
          // A piece of the main video dropped on V1 moves its clip there;
          // anywhere else it becomes an overlay of just that piece.
          holdGhost("Placing…", placeMedia(payload.media, t.track, t.time, payload.piece && t.track !== "v1" ? payload.piece : undefined));
        }
        hideGhost();
        target.current = null;
      },
    };
    zoneRef.current = zone;
    registerDropZone(zone);
    return () => registerDropZone(null);
  }, [holdGhost]);

  // Files dropped from the computer (desktop window only): over a track they're
  // imported and placed there; anywhere else they're imported into Media.
  // Only "enter" and "drop" name the files, so "over" uses what "enter" said.
  useEffect(() => {
    if (!inTauri) return;
    let stop: (() => void) | null = null;
    let cancelled = false;
    let kinds: MediaKindName[] = ["video"];
    const files = (): DragPayload => ({ kind: kinds[0] ?? "video", kinds, label: "", length: 4 });
    void getCurrentWebview()
      .onDragDropEvent((event) => {
        const p = event.payload;
        const ratio = window.devicePixelRatio || 1;
        if (p.type === "enter" || p.type === "drop") {
          kinds = [...new Set(p.paths.map(kindOf))];
        }
        if (p.type === "enter" || p.type === "over") {
          zoneRef.current?.hover(p.position.x / ratio, p.position.y / ratio, files());
        } else if (p.type === "leave") {
          zoneRef.current?.leave();
        } else {
          zoneRef.current?.hover(p.position.x / ratio, p.position.y / ratio, files());
          const t = target.current;
          const work = importAndPlace(p.paths, t && t.valid ? t.track : null, t?.time ?? 0, t && !t.valid ? t.reason : undefined);
          if (t?.valid) holdGhost("Adding…", work);
          zoneRef.current?.leave();
        }
      })
      .then((unlisten) => {
        if (cancelled) unlisten();
        else stop = unlisten;
      });
    return () => {
      cancelled = true;
      stop?.();
    };
  }, [holdGhost]);

  const lineAt = (t: number) => {
    if (playheadEl.current) playheadEl.current.style.transform = `translateX(${HEAD_W + GAP + t * pps}px)`;
  };
  const seekAt = (clientX: number, commit: boolean) => {
    const gridEl = grid.current;
    const el = scroller.current;
    if (!gridEl || !el || !timeline) return;
    // A drag past the edge holds the line at the edge while the view scrolls under it.
    const box = el.getBoundingClientRect();
    const x = Math.min(Math.max(clientX, box.left + HEAD_W + GAP), box.left + el.clientWidth - 1);
    const left = gridEl.getBoundingClientRect().left + HEAD_W + GAP;
    const t = Math.min(snapTime(Math.max(0, (x - left) / pps), snapPoints(timeline, -1), pps, useApp.getState().snap), lastFrame(timeline));
    lineAt(t);
    if (commit) movePlayhead(t);
  };
  const onSeekDown = (e: ReactPointerEvent<HTMLDivElement>) => {
    const onLane = (e.target as HTMLElement).closest("[data-lane], [data-newtrack], .tl-ruler");
    if (!onLane || (e.target as HTMLElement).closest("[data-item]")) return;
    e.preventDefault();
    // An empty part of a lane clears the selection; the ruler keeps it, so
    // Q and W can trim the selected clip to where you click.
    if (!(e.target as HTMLElement).closest(".tl-ruler")) useApp.setState({ selected: null });
    seekAt(e.clientX, true);
    // Held near or past either edge of the lanes, the view scrolls that way
    // each frame and the line follows the pointer, so you can drag the
    // playhead anywhere without reaching for the scroll bar.
    let pointerX = e.clientX;
    let frame = 0;
    let last = 0;
    const edgeStep = (now: number) => {
      frame = 0;
      const el = scroller.current;
      if (!el) return;
      const box = el.getBoundingClientRect();
      const speed = edgeScrollSpeed(pointerX, box.left + HEAD_W + GAP, box.left + el.clientWidth);
      const dt = last ? Math.min(now - last, 50) : 16;
      last = now;
      const before = el.scrollLeft;
      // At least a whole pixel, or a slow scroll would round to nothing.
      if (speed !== 0) el.scrollLeft = before + Math.sign(speed) * Math.max(1, Math.abs(speed * dt));
      if (el.scrollLeft === before) {
        // Away from the edges, or at the end of the scroll: wait for the pointer.
        last = 0;
        return;
      }
      seekAt(pointerX, false);
      frame = requestAnimationFrame(edgeStep);
    };
    const move = (ev: PointerEvent) => {
      pointerX = ev.clientX;
      seekAt(pointerX, false);
      if (!frame) frame = requestAnimationFrame(edgeStep);
    };
    const stop = () => {
      cancelAnimationFrame(frame);
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
      window.removeEventListener("pointercancel", cancel);
    };
    const up = (ev: PointerEvent) => {
      stop();
      seekAt(ev.clientX, true);
    };
    // The system took the pointer: the line goes back to the playhead.
    const cancel = () => {
      stop();
      lineAt(useApp.getState().playhead);
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
    window.addEventListener("pointercancel", cancel);
  };

  const onWheel = (e: WheelEvent<HTMLDivElement>) => {
    if (!e.ctrlKey && !e.metaKey) return;
    e.preventDefault();
    const rect = e.currentTarget.getBoundingClientRect();
    setZoom(zoomStep(zoom, e.deltaY < 0 ? 1 : -1, useApp.getState().zoomMax), e.clientX - rect.left);
  };

  const tracks = timeline?.tracks ?? [];
  const hiddenBy = (id: string) => (timeline?.hidden ?? []).filter((h) => h.track === id);
  const row = (t: TrackV2) => {
    const h = rows.heightOf(t);
    return [
      <TrackHead key={`h-${t.id}`} track={t} height={h} hidden={hiddenBy(t.id)} rows={rows} />,
      timeline ? <Lane key={`l-${t.id}`} track={t} timeline={timeline} pps={pps} height={h} selected={selected} mainLocked={mainLocked} /> : <div key={`l-${t.id}`} className="lane" style={{ height: h }} />,
    ];
  };
  const pickMarker = (m: { id: string; label: string; at: number }) => {
    useApp.setState({ selected: { kind: "marker", id: m.id, label: m.label } });
    movePlayhead(m.at);
  };

  return (
    <>
      <Toolbar />
      <div ref={scroller} className="tl scroll" data-tool={tool} onWheel={onWheel} onScroll={onScroll}>
        <div ref={grid} className="tl-grid" style={{ gridTemplateColumns: `${HEAD_W}px ${contentW}px` }} onPointerDown={onSeekDown}>
          <div className="tl-corner" />
          <div className="tl-ruler">
            {ticks(span, pps, ((screen - 1) * viewport) / pps, ((screen + 2) * viewport) / pps).map((t) => (
              <span key={t} className="tick" style={{ left: t * pps }} aria-hidden="true">
                {rulerLabel(t)}
              </span>
            ))}
            {(timeline?.markers ?? []).map((m) => {
              const picked = selected?.kind === "marker" && selected.id === m.id;
              return (
                <button
                  key={m.id}
                  type="button"
                  className={`marker-pin${picked ? " selected" : ""}`}
                  style={{ left: m.at * pps }}
                  aria-label={`Marker ${m.label} at ${timecode(m.at)}`}
                  aria-pressed={picked}
                  aria-haspopup="menu"
                  data-tip={`${m.label}, ${timecode(m.at)}. Delete removes it`}
                  data-item={`marker-${m.id}`}
                  onPointerDown={(e) => {
                    e.stopPropagation();
                    if (e.button === 0) pickMarker(m);
                  }}
                  onClick={() => pickMarker(m)}
                  onContextMenu={(e) => {
                    e.preventDefault();
                    pickMarker(m);
                    openClipMenu({ kind: "marker", id: m.id }, { x: e.clientX, y: e.clientY });
                  }}
                  onKeyDown={(e) => {
                    if (e.key === "Delete" || e.key === "Backspace") {
                      e.preventDefault();
                      e.stopPropagation();
                      void removeMarker(m.id);
                    } else if (isMenuKey(e)) {
                      e.preventDefault();
                      e.stopPropagation();
                      openClipMenu({ kind: "marker", id: m.id }, e.currentTarget);
                    }
                  }}
                />
              );
            })}
            <PresenceMarkers pps={pps} />
            <CommentPins pps={pps} />
          </div>
          <div className="thead-add">
            <button type="button" className="addtrack" onClick={() => void addTrack("video")}>
              <Icon name="plusSmall" size={12} />
              Add video track
            </button>
          </div>
          <div className="lane-slot" data-newtrack="video">
            New video track
          </div>
          {tracks.filter((t) => t.kind === "video").flatMap(row)}
          {tracks.filter((t) => t.kind !== "video").flatMap(row)}
          <div className="thead-add">
            <button type="button" className="addtrack" onClick={() => void addTrack("audio")}>
              <Icon name="plusSmall" size={12} />
              Add audio track
            </button>
          </div>
          <div className="lane-slot" data-newtrack="audio">
            New audio track
          </div>
          <PlayheadLine line={playheadEl} scroller={scroller} pps={pps} />
          <div ref={ghost} className="drop-ghost" aria-hidden="true" />
          {/* The top bar's pill says the same for screen readers. */}
          <div ref={pendingEl} className="drop-ghost drop-pending" aria-hidden="true">
            <span className="drop-pending-chip">
              <Spinner small />
              <span className="drop-pending-text" />
            </span>
          </div>
        </div>
      </div>
      <ClipMenu />
    </>
  );
}

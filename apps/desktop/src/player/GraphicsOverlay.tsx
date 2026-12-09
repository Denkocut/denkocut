// SPDX-License-Identifier: AGPL-3.0-only
// React only creates the layers. The playback clock tells them the time and
// they draw straight to the page, at most once per frame of the edit, the
// newest frame winning when loading falls behind.

import { useEffect, useMemo, useRef } from "react";
import { useShallow } from "zustand/react/shallow";
import { frameAt, graphicTime, placedGraphics, type PlacedGraphic } from "../graphics/model";
import { graphicPreview } from "../graphics/preview";
import { playback, playheadNow } from "../state/playback";
import { useApp } from "../state/store";
import { errorText } from "../state/tasks";
import { usePreviewShape } from "./shape";
import "../styles/graphics.css";

/** Two images, so the next frame loads while the last stays on screen. `show(null)` hides it. */
class Layer {
  private frames: string[] | null = null;
  private fps = 30;
  private shown = -1;
  private wanted: number | null = null;
  private busy = false;
  private front: 0 | 1 = 0;
  error: string | null = null;

  constructor(private imgs: [HTMLImageElement, HTMLImageElement]) {}

  /** Wanted on screen with nothing to show yet, or failed. */
  get waiting(): boolean {
    return this.wanted !== null && this.frames === null && this.error === null;
  }
  get failed(): boolean {
    return this.wanted !== null && this.error !== null;
  }

  setFrames(frames: string[], fps: number): void {
    this.frames = frames;
    this.fps = fps;
    this.shown = -1;
    void this.pump();
  }

  show(t: number | null): void {
    this.wanted = t;
    if (t === null) {
      for (const img of this.imgs) img.hidden = true;
      this.shown = -1;
      return;
    }
    void this.pump();
  }

  /** Replaced by a newer layer on the same images: whatever is loading isn't shown. */
  stop(): void {
    this.wanted = null;
    this.frames = null;
  }

  private async pump(): Promise<void> {
    const frames = this.frames;
    if (this.busy || !frames?.length || this.wanted === null) return;
    const frame = frameAt(this.wanted, this.fps, frames.length);
    if (frame === this.shown && !this.imgs[this.front].hidden) return;
    this.busy = true;
    const back = this.imgs[this.front === 0 ? 1 : 0];
    back.src = frames[frame]!;
    await back.decode().catch(() => undefined);
    this.busy = false;
    // eslint-disable-next-line @typescript-eslint/no-unnecessary-condition -- TS keeps the null check above across the await, but stop() or show(null) can clear `wanted` while the frame decodes.
    if (this.wanted !== null && frames === this.frames) {
      back.hidden = false;
      this.imgs[this.front].hidden = true;
      this.front = this.front === 0 ? 1 : 0;
      this.shown = frame;
    }
    // The time moved on, or new pictures came, while this frame loaded: show the newest.
    void this.pump();
  }
}

function GraphicLayer({ g, register }: { g: PlacedGraphic; register: (id: string, imgs: [HTMLImageElement, HTMLImageElement] | null) => void }) {
  const a = useRef<HTMLImageElement>(null);
  const b = useRef<HTMLImageElement>(null);
  useEffect(() => {
    if (a.current && b.current) register(g.id, [a.current, b.current]);
    return () => register(g.id, null);
  }, [g.id, register]);
  return (
    <div className="gfx-layer" style={{ zIndex: g.z }} aria-hidden="true">
      <img ref={a} alt="" draggable={false} hidden />
      <img ref={b} alt="" draggable={false} hidden />
    </div>
  );
}

export function GraphicsOverlay() {
  const { timeline, project, selectedId } = useApp(
    useShallow((s) => ({ timeline: s.timeline, project: s.project?.path ?? "", selectedId: s.selected?.kind === "placed" ? s.selected.id : null })),
  );
  // Applied graphics on shown tracks, and a selected one even if it waits for review. HTML graphics from older projects aren't drawn.
  const graphics = useMemo(
    () => placedGraphics(timeline).filter((g) => !g.hidden && g.graphic.layout !== "custom" && (g.status === "applied" || g.id === selectedId)),
    [timeline, selectedId],
  );
  const style = timeline?.graphics_style;
  const fps = timeline?.fps ?? 30;
  // Drawn for the export the frame shows: a graphic lays out differently in 9:16.
  const target = usePreviewShape();
  const status = useRef<HTMLSpanElement>(null);

  const imgs = useRef(new Map<string, [HTMLImageElement, HTMLImageElement]>());
  const register = useMemo(
    () => (id: string, pair: [HTMLImageElement, HTMLImageElement] | null) => {
      if (pair) imgs.current.set(id, pair);
      else imgs.current.delete(id);
    },
    [],
  );

  // Each graphic's pictures (drawn again when its content or the style changes), then the clock drives them.
  useEffect(() => {
    let alive = true;
    let loop = 0;
    const layers = new Map<string, Layer>();

    // Why a graphic that should be on screen isn't (yet).
    const tell = () => {
      const el = status.current;
      if (!el) return;
      const all = [...layers.values()];
      const failed = all.find((l) => l.failed);
      const text = failed ? `Couldn't draw this graphic. ${failed.error}` : all.some((l) => l.waiting) ? "Drawing graphics…" : "";
      if (el.textContent !== text) el.textContent = text;
      el.hidden = !text;
    };

    // The engine draws one at a time: the selected graphic first, then from the playhead on, then the ones before it.
    const now = playheadNow();
    const soon = (g: PlacedGraphic) => (g.id === selectedId ? -1 : g.outEnd > now ? Math.max(0, g.outStart - now) : 1e9 + now - g.outEnd);
    for (const g of [...graphics].sort((x, y) => soon(x) - soon(y))) {
      const pair = imgs.current.get(g.id);
      if (!pair) continue;
      const layer = new Layer(pair);
      layers.set(g.id, layer);
      graphicPreview({ project, item: g.id, target }, [g.graphic, g.drawnOver, style, fps])
        .then((p) => alive && layer.setFrames(p?.frames ?? [], p?.fps ?? fps))
        .catch((e: unknown) => {
          layer.error = errorText(e);
        })
        .finally(() => alive && tell());
    }

    const draw = (t: number) => {
      cancelAnimationFrame(loop);
      let looping = false;
      for (const g of graphics) {
        const layer = layers.get(g.id);
        if (!layer) continue;
        const at = graphicTime(g, t);
        if (at === null && g.id === selectedId && !playback.playing) {
          looping = true;
          continue;
        }
        layer.show(at);
      }
      tell();
      if (looping) {
        // The selected graphic plays on a loop while the edit is paused and the playhead is elsewhere.
        const start = performance.now();
        const tick = (now: number) => {
          for (const g of graphics) {
            if (g.id !== selectedId || graphicTime(g, playheadNow()) !== null) continue;
            const length = Math.max(0.5, g.graphic.seconds);
            // Play it through, then hold its last (empty) frame for a moment before the next pass.
            layers.get(g.id)?.show(Math.min(length, ((now - start) / 1000) % (length + 0.6)));
          }
          tell();
          loop = requestAnimationFrame(tick);
        };
        loop = requestAnimationFrame(tick);
      }
    };
    draw(playheadNow());
    const stop = playback.subscribe((t) => draw(t));
    return () => {
      alive = false;
      cancelAnimationFrame(loop);
      stop();
      for (const layer of layers.values()) layer.stop();
    };
  }, [graphics, style, fps, project, selectedId, target]);

  return (
    <>
      {graphics.map((g) => (
        <GraphicLayer key={g.id} g={g} register={register} />
      ))}
      <span ref={status} className="pv-status gfx-status" hidden />
    </>
  );
}

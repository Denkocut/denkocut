// SPDX-License-Identifier: AGPL-3.0-only

import { useEffect, useLayoutEffect, useRef } from "react";
import { waveBars } from "./geometry";

/**
 * A long project has hundreds of waveforms, and redrawing every one on each
 * zoom step stalls the timeline. Only those on screen draw; the rest keep
 * their stretched picture until they come into view.
 */
const shown = new WeakSet<Element>();
const waiting = new WeakMap<Element, () => void>();
let observer: IntersectionObserver | null = null;

function watch(canvas: HTMLCanvasElement): () => void {
  observer ??= new IntersectionObserver((entries) => {
    for (const e of entries) {
      if (!e.isIntersecting) {
        shown.delete(e.target);
        continue;
      }
      shown.add(e.target);
      const draw = waiting.get(e.target);
      waiting.delete(e.target);
      draw?.();
    }
  });
  observer.observe(canvas);
  return () => {
    observer?.unobserve(canvas);
    shown.delete(canvas);
    waiting.delete(canvas);
  };
}

/** Every wave has the same colour; reading it once a frame saves a style recalculation per canvas. */
let color: string | null = null;
function waveColor(canvas: HTMLCanvasElement): string {
  if (color === null) {
    color = getComputedStyle(canvas).color;
    requestAnimationFrame(() => (color = null));
  }
  return color;
}

/** Levels are 0–255 at a fixed rate. */
export function Wave({ levels, width, height }: { levels: number[]; width: number; height: number }) {
  const ref = useRef<HTMLCanvasElement>(null);
  useEffect(() => (ref.current ? watch(ref.current) : undefined), []);
  useLayoutEffect(() => {
    const canvas = ref.current;
    if (!canvas || width <= 0 || levels.length === 0) return;
    const draw = () => {
      const ratio = Math.min(window.devicePixelRatio || 1, 2);
      const w = Math.max(1, Math.min(Math.round(width), 16000));
      canvas.width = Math.round(w * ratio);
      canvas.height = Math.round(height * ratio);
      const ctx = canvas.getContext("2d", { willReadFrequently: true });
      if (!ctx) return;
      ctx.scale(ratio, ratio);
      ctx.clearRect(0, 0, w, height);
      ctx.fillStyle = waveColor(canvas);
      const mid = height / 2;
      const bars = waveBars(levels, w);
      const step = w / bars.length;
      const bar = Math.max(1, step - (step > 3 ? 1 : 0));
      for (let i = 0; i < bars.length; i++) {
        const h = Math.max(1, (bars[i]! / 255) * (height - 4));
        ctx.fillRect(i * step, mid - h / 2, bar, h);
      }
    };
    if (shown.has(canvas)) draw();
    else waiting.set(canvas, draw);
  }, [levels, width, height]);
  return <canvas ref={ref} className="wave" style={{ width, height }} aria-hidden="true" />;
}

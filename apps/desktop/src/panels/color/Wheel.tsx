// SPDX-License-Identifier: AGPL-3.0-only
// The wheel stays dark in both themes, like the stage, so colour is judged
// fairly. One change runs when the puck is let go.

import { useRef, type KeyboardEvent, type PointerEvent } from "react";
import { nudgePuck, puckFromPointer, puckPosition, puckText, wheelGradient, type Puck } from "./model";

const RING = wheelGradient();
const MINUS = "−";
const lum = (v: number) => {
  const n = Math.round(v * 100);
  return `${n > 0 ? "+" : n < 0 ? MINUS : ""}${Math.abs(n)}`;
};

export function Wheel({
  label,
  puck,
  onDrag,
  onCommit,
}: {
  label: string;
  puck: Puck;
  onDrag: (p: Puck) => void;
  /** Run the change if it differs from what's saved. */
  onCommit: (p: Puck) => void;
}) {
  const dragging = useRef(false);
  const last = useRef(puck);
  last.current = puck;
  const at = puckPosition(puck);
  const amount = Math.round(Math.min(1, Math.hypot(puck.x, puck.y)) * 100);

  const fromPointer = (e: PointerEvent<HTMLDivElement>) => {
    const r = e.currentTarget.getBoundingClientRect();
    const p = { ...last.current, ...puckFromPointer(e.clientX - (r.left + r.width / 2), e.clientY - (r.top + r.height / 2), r.width / 2) };
    last.current = p;
    onDrag(p);
  };
  const end = () => {
    if (!dragging.current) return;
    dragging.current = false;
    onCommit(last.current);
  };
  const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    const reset = e.key === "Delete" || e.key === "Backspace";
    const next = reset ? { x: 0, y: 0 } : nudgePuck(puck, e.key, e.shiftKey);
    if (!next) return;
    e.preventDefault();
    e.stopPropagation();
    onDrag({ ...puck, ...next });
  };

  return (
    <div className="co-wheel-col">
      <div
        className={amount ? "co-wheel set" : "co-wheel"}
        role="slider"
        tabIndex={0}
        aria-label={`${label} color`}
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={amount}
        aria-valuetext={puckText(puck)}
        aria-keyshortcuts="ArrowUp ArrowDown ArrowLeft ArrowRight Delete"
        style={{ backgroundImage: `radial-gradient(closest-side, var(--co-wheel-core) 0%, var(--co-wheel-core) 18%, transparent 100%), ${RING}` }}
        onPointerDown={(e) => {
          if (e.button !== 0) return;
          e.currentTarget.setPointerCapture(e.pointerId);
          dragging.current = true;
          fromPointer(e);
        }}
        onPointerMove={(e) => {
          if (dragging.current) fromPointer(e);
        }}
        onPointerUp={end}
        onPointerCancel={end}
        onLostPointerCapture={end}
        onKeyDown={onKeyDown}
        onKeyUp={(e) => {
          if (e.key.startsWith("Arrow") || e.key === "Delete" || e.key === "Backspace") onCommit(last.current);
        }}
        onDoubleClick={() => {
          const p = { ...puck, x: 0, y: 0 };
          onDrag(p);
          onCommit(p);
        }}
      >
        <span className="co-wcross" aria-hidden="true" />
        <span className="co-puck" aria-hidden="true" style={{ left: `${at.left}%`, top: `${at.top}%` }} />
      </div>
      <div className="slider co-wl">
        <span className="co-wname" onDoubleClick={() => (onDrag({ ...puck, l: 0 }), onCommit({ ...puck, l: 0 }))}>
          {label}
        </span>
        <span className="val" aria-hidden="true">
          {lum(puck.l)}
        </span>
        <input
          type="range"
          min={-100}
          max={100}
          step={1}
          value={Math.round(puck.l * 100)}
          aria-label={`${label} brightness`}
          aria-valuetext={lum(puck.l)}
          style={{ ["--p" as string]: `${50 + puck.l * 50}%` }}
          onChange={(e) => onDrag({ ...puck, l: Number(e.target.value) / 100 })}
          onPointerUp={(e) => onCommit({ ...last.current, l: Number(e.currentTarget.value) / 100 })}
          onKeyUp={(e) => onCommit({ ...last.current, l: Number(e.currentTarget.value) / 100 })}
          onDoubleClick={() => (onDrag({ ...puck, l: 0 }), onCommit({ ...puck, l: 0 }))}
        />
      </div>
    </div>
  );
}

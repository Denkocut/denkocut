// SPDX-License-Identifier: AGPL-3.0-only
// While dragging, onLive gets every value so the caller can write it
// straight to the page without re-rendering React; onCommit gets the value
// once the drag or key press is done.

import { useRef, type CSSProperties, type KeyboardEvent, type PointerEvent } from "react";

export function Splitter({
  label,
  orientation,
  edge,
  value,
  min,
  max,
  defaultValue,
  invert,
  onLive,
  onCommit,
  onDoubleClickValue,
  step: baseStep = 16,
  tip,
  focusable = true,
  style,
  className,
}: {
  label: string;
  /** "vertical" for a column edge (drags left and right), "horizontal" for a row edge. */
  orientation: "vertical" | "horizontal";
  edge: "left" | "right" | "top" | "bottom";
  value: number;
  min: number;
  max: number;
  defaultValue: number;
  /** The region grows when the pointer moves left or up. */
  invert?: boolean;
  onLive: (value: number) => void;
  onCommit: (value: number) => void;
  /** The value a double-click goes to; by default the reset value. */
  onDoubleClickValue?: () => number;
  /** Keyboard step; Shift moves four times as far. */
  step?: number;
  /** A tooltip, when the edge has something to discover (such as double-click). */
  tip?: string;
  /** False for a pointer-only twin of an edge the keyboard already reaches. */
  focusable?: boolean;
  /** Placement overrides, for an edge that sits inside its region. */
  style?: CSSProperties;
  className?: string;
}) {
  const drag = useRef<{ start: number; from: number; last: number } | null>(null);
  const clamp = (v: number) => Math.round(Math.min(max, Math.max(min, v)));
  const axis = (e: PointerEvent) => (orientation === "vertical" ? e.clientX : e.clientY);
  const bodyClass = orientation === "vertical" ? "resizing-x" : "resizing-y";

  const onPointerDown = (e: PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0) {
      return;
    }
    e.preventDefault();
    e.currentTarget.setPointerCapture(e.pointerId);
    e.currentTarget.classList.add("dragging");
    document.documentElement.classList.add(bodyClass);
    drag.current = { start: axis(e), from: value, last: value };
  };
  const onPointerMove = (e: PointerEvent<HTMLDivElement>) => {
    const d = drag.current;
    if (!d) {
      return;
    }
    const delta = (axis(e) - d.start) * (invert ? -1 : 1);
    const next = clamp(d.from + delta);
    if (next !== d.last) {
      d.last = next;
      onLive(next);
    }
  };
  const end = (e: PointerEvent<HTMLDivElement>) => {
    const d = drag.current;
    if (!d) {
      return;
    }
    drag.current = null;
    e.currentTarget.classList.remove("dragging");
    document.documentElement.classList.remove(bodyClass);
    onCommit(d.last);
  };
  const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    const step = e.shiftKey ? baseStep * 4 : baseStep;
    const grow = orientation === "vertical" ? (invert ? "ArrowLeft" : "ArrowRight") : invert ? "ArrowUp" : "ArrowDown";
    const shrink = orientation === "vertical" ? (invert ? "ArrowRight" : "ArrowLeft") : invert ? "ArrowDown" : "ArrowUp";
    let next: number | null = null;
    if (e.key === grow) next = value + step;
    else if (e.key === shrink) next = value - step;
    else if (e.key === "Home") next = min;
    else if (e.key === "End") next = max;
    else if (e.key === "Enter") next = defaultValue;
    if (next === null) {
      return;
    }
    e.preventDefault();
    const v = clamp(next);
    onLive(v);
    onCommit(v);
  };

  // A bottom edge sits in the 6 px gap under a timeline track.
  const pos = edge === "right" ? { right: -4 } : edge === "left" ? { left: -4 } : edge === "top" ? { top: -4 } : { bottom: -7 };
  return (
    <div
      className={["splitter", orientation, className ?? ""].filter(Boolean).join(" ")}
      style={{ ...pos, ...style }}
      role="separator"
      aria-orientation={orientation}
      aria-label={label}
      data-tip={tip}
      aria-valuenow={value}
      aria-valuemin={min}
      aria-valuemax={max}
      tabIndex={focusable ? 0 : -1}
      onPointerDown={onPointerDown}
      onPointerMove={onPointerMove}
      onPointerUp={end}
      onPointerCancel={end}
      onKeyDown={onKeyDown}
      onDoubleClick={() => {
        const v = clamp(onDoubleClickValue ? onDoubleClickValue() : defaultValue);
        onLive(v);
        onCommit(v);
      }}
    />
  );
}

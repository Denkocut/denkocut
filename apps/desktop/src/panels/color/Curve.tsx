// SPDX-License-Identifier: AGPL-3.0-only
// A drag shows on screen and in the preview while it moves; one change runs
// when it's let go.

import { useRef, useState, type KeyboardEvent, type PointerEvent } from "react";
import { Button } from "../../ui/Button";
import { addPoint, curvePath, movePoint, nearestPoint, nudgePoint, pointToAdd, removePoint, type Channel, type Point } from "./model";

const NAMES: Record<Channel, string> = { luma: "Brightness", red: "Red", green: "Green", blue: "Blue" };
/** How near (in curve units) a press has to be to pick up a point rather than add one. */
const REACH = 5;

export function Curve({
  channel,
  points,
  onDrag,
  onCommit,
}: {
  channel: Channel;
  points: Point[];
  onDrag: (points: Point[]) => void;
  onCommit: (points: Point[]) => void;
}) {
  const box = useRef<HTMLDivElement>(null);
  const drag = useRef<{ index: number; points: Point[] } | null>(null);
  const [focusIndex, setFocusIndex] = useState<number | null>(null);
  const latest = useRef(points);
  latest.current = points;

  const at = (e: { clientX: number; clientY: number }): Point => {
    const r = box.current?.getBoundingClientRect();
    if (!r || r.width === 0) return [0, 0];
    return [((e.clientX - r.left) / r.width) * 100, 100 - ((e.clientY - r.top) / r.height) * 100];
  };

  const onPointerDown = (e: PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0) return;
    const p = at(e);
    const near = nearestPoint(points, p, REACH);
    const next = near >= 0 ? { points, index: near } : addPoint(points, p);
    e.currentTarget.setPointerCapture(e.pointerId);
    drag.current = { index: next.index, points: next.points };
    if (near < 0) onDrag(next.points);
    setFocusIndex(next.index);
  };
  const onPointerMove = (e: PointerEvent<HTMLDivElement>) => {
    const d = drag.current;
    if (!d) return;
    d.points = movePoint(d.points, d.index, at(e));
    onDrag(d.points);
  };
  const end = () => {
    const d = drag.current;
    if (!d) return;
    drag.current = null;
    onCommit(d.points);
  };
  const remove = (i: number) => {
    const next = removePoint(latest.current, i);
    onDrag(next);
    onCommit(next);
    setFocusIndex(null);
    box.current?.focus();
  };
  const onPointKey = (e: KeyboardEvent<HTMLButtonElement>, i: number) => {
    if (e.key === "Delete" || e.key === "Backspace") {
      e.preventDefault();
      e.stopPropagation();
      remove(i);
      return;
    }
    const next = nudgePoint(latest.current, i, e.key, e.shiftKey);
    if (!next) return;
    e.preventDefault();
    e.stopPropagation();
    onDrag(next);
  };

  const name = NAMES[channel];
  return (
    <div className="co-curve-wrap">
      <div
        ref={box}
        className={`co-curve ch-${channel}`}
        tabIndex={-1}
        aria-label={`${name} curve`}
        role="group"
        onPointerDown={onPointerDown}
        onPointerMove={onPointerMove}
        onPointerUp={end}
        onPointerCancel={end}
        // The box holds the pointer while a point is pressed, so the double-click lands here, not on the point.
        onDoubleClick={(e) => {
          const i = nearestPoint(latest.current, at(e), REACH);
          if (i >= 0) remove(i);
        }}
      >
        <svg viewBox="0 0 100 100" preserveAspectRatio="none" aria-hidden="true">
          <path className="co-cgrid" d="M25 0V100M50 0V100M75 0V100M0 25H100M0 50H100M0 75H100" />
          <path className="co-cbase" d="M0 100L100 0" />
          <path className="co-cpath" d={curvePath(points)} />
        </svg>
        {points.map(([x, y], i) => (
          <button
            // Index keys: a point keeps its place in the list while it's dragged (it can't pass its neighbours).
            key={i}
            type="button"
            className="co-cpt"
            style={{ left: `${x}%`, top: `${100 - y}%` }}
            aria-label={`${name} point ${i + 1}, input ${x}%, output ${y}%`}
            aria-keyshortcuts="ArrowUp ArrowDown ArrowLeft ArrowRight Delete"
            ref={(el) => {
              if (el && focusIndex === i && document.activeElement !== el && drag.current === null) el.focus({ preventScroll: true });
            }}
            onFocus={() => setFocusIndex(i)}
            onBlur={() => setFocusIndex((f) => (f === i ? null : f))}
            onKeyDown={(e) => onPointKey(e, i)}
            onKeyUp={(e) => {
              if (e.key.startsWith("Arrow")) onCommit(latest.current);
            }}
          />
        ))}
      </div>
      <div className="co-curve-actions">
        <Button
          variant="ghost"
          onClick={() => {
            const { points: next, index } = addPoint(points, pointToAdd(points));
            onDrag(next);
            onCommit(next);
            setFocusIndex(index);
          }}
        >
          Add a point
        </Button>
        <Button
          variant="ghost"
          disabled={points.length === 0 ? "The curve is straight" : false}
          onClick={() => {
            onDrag([]);
            onCommit([]);
          }}
        >
          Straighten
        </Button>
      </div>
    </div>
  );
}

// SPDX-License-Identifier: AGPL-3.0-only
// The bands never take the pointer, so clips under them still select, drag
// and trim. Which band is under the pointer is worked out from the lane's own
// pointer moves, and only a band whose lit state flips re-renders.

import { memo, useEffect, useRef } from "react";
import type { Band } from "../panels/changes/model";
import { selectChange, useChangeRows, useChanges } from "../panels/changes/store";
import { hoverChange, hoveredChange, useIsHovered } from "../state/marks";
import "../styles/changes.css";

/** The narrowest a band draws: a cut point is a 4 px tick. */
const MIN_W = 4;

const BandMark = memo(function BandMark({ id, band, status, selected, pps }: { id: string; band: Band; status: string; selected: boolean; pps: number }) {
  const lit = useIsHovered(id);
  const w = (band.end - band.start) * pps;
  const left = w < MIN_W ? band.start * pps + w / 2 - MIN_W / 2 : band.start * pps;
  return <span className={`chg-band ${status}${selected ? " sel" : ""}${lit ? " lit" : ""}`} style={{ left, width: Math.max(MIN_W, w) }} aria-hidden="true" />;
});

interface Hit {
  id: string;
  start: number;
  end: number;
}

export function ChangeBands({ lane, pps }: { lane: string; pps: number }) {
  const rows = useChangeRows();
  const selected = useChanges((s) => s.selected);
  const anchor = useRef<HTMLSpanElement>(null);
  const shown = rows.filter((r) => r.status === "waiting" || r.status === "done").flatMap((r) => r.bands.filter((b) => b.lane === lane).map((band, i) => ({ row: r, band, key: `${r.id}-${i}` })));

  // What the pointer can find, kept current without re-attaching listeners.
  const hits = useRef<{ list: Hit[]; pps: number }>({ list: [], pps });
  hits.current = { list: shown.map((s) => ({ id: s.row.id, start: s.band.start, end: s.band.end })), pps };

  useEffect(() => {
    const el = anchor.current?.parentElement;
    if (!el) return;
    let mine: string | null = null;
    const find = (e: PointerEvent | MouseEvent): string | null => {
      const { list, pps: scale } = hits.current;
      if (list.length === 0) return null;
      const t = (e.clientX - el.getBoundingClientRect().left) / scale;
      const slack = MIN_W / 2 / scale;
      // The narrowest band under the pointer: a cut inside a longer change picks the cut.
      let best: Hit | null = null;
      for (const h of list) {
        if (t >= h.start - slack && t <= h.end + slack && (!best || h.end - h.start < best.end - best.start)) best = h;
      }
      return best?.id ?? null;
    };
    const release = () => {
      if (mine !== null && hoveredChange() === mine) hoverChange(null);
      mine = null;
    };
    const onMove = (e: PointerEvent) => {
      // Dragging a clip or scrubbing lights nothing.
      if (e.buttons !== 0) return release();
      const id = find(e);
      if (id === mine) return;
      release();
      if (id) {
        mine = id;
        hoverChange(id);
      }
    };
    const onClick = (e: MouseEvent) => {
      const id = find(e);
      if (id) selectChange(id, { seek: false });
    };
    el.addEventListener("pointermove", onMove);
    el.addEventListener("pointerleave", release);
    el.addEventListener("click", onClick);
    return () => {
      release();
      el.removeEventListener("pointermove", onMove);
      el.removeEventListener("pointerleave", release);
      el.removeEventListener("click", onClick);
    };
  }, []);

  return (
    <>
      <span ref={anchor} hidden />
      {shown.map((s) => (
        <BandMark key={s.key} id={s.row.id} band={s.band} status={s.row.status} selected={s.row.id === selected} pps={pps} />
      ))}
    </>
  );
}

// SPDX-License-Identifier: AGPL-3.0-only
// It alone follows the playhead, so moving it (arrow keys, clicks, the end of
// playback) re-renders only this line, never the tracks. During playback the
// clock moves it directly, with no render at all.

import { useEffect, useRef, type RefObject } from "react";
import { playback } from "../state/playback";
import { useApp } from "../state/store";
import { GAP, HEAD_W } from "./geometry";

export function PlayheadLine({ line, scroller, pps }: { line: RefObject<HTMLDivElement>; scroller: RefObject<HTMLDivElement>; pps: number }) {
  const playhead = useApp((s) => s.playhead);
  const ppsRef = useRef(pps);
  ppsRef.current = pps;

  useEffect(
    () =>
      playback.subscribe((t, playing) => {
        const el = scroller.current;
        if (!line.current || !el) return;
        const x = HEAD_W + GAP + t * ppsRef.current;
        line.current.style.transform = `translateX(${x}px)`;
        if (playing && x > el.scrollLeft + el.clientWidth - 24) {
          el.scrollLeft = x - HEAD_W - GAP - 40;
        }
      }),
    [line, scroller],
  );

  // Keys move the playhead past the edge of the view: scroll it back in (no
  // animation). Only a playhead move does this; zooming keeps its own anchor.
  useEffect(() => {
    const el = scroller.current;
    if (!el) return;
    const x = HEAD_W + GAP + playhead * ppsRef.current;
    const left = el.scrollLeft + HEAD_W + GAP;
    const right = el.scrollLeft + el.clientWidth - 24;
    if (x < left) {
      el.scrollLeft = Math.max(0, x - HEAD_W - GAP - 40);
    } else if (x > right) {
      el.scrollLeft = x - el.clientWidth + 80;
    }
  }, [playhead, scroller]);

  return <div ref={line} className="playhead" style={{ transform: `translateX(${HEAD_W + GAP + playhead * pps}px)` }} aria-hidden="true" />;
}

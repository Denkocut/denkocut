// SPDX-License-Identifier: AGPL-3.0-only
// Moves write the line's transform directly, so a playhead moving never
// re-renders the timeline.

import { useLayoutEffect, useRef } from "react";
import { onPresenceMove, usePeople } from "../cloud/presence";
import { avatarHue } from "../cloud/rules";
import type { Presence } from "../cloud/types";
import "../styles/cloud.css";

export function PresenceMarkers({ pps }: { pps: number }) {
  const people = usePeople();
  const marks = useRef(new Map<string, HTMLDivElement>());

  useLayoutEffect(
    () =>
      onPresenceMove((list: Presence[]) => {
        for (const p of list) {
          const el = marks.current.get(p.user.id);
          if (!el) continue;
          el.style.display = p.playhead === null ? "none" : "";
          if (p.playhead !== null) el.style.transform = `translateX(${Math.round(p.playhead * pps)}px)`;
        }
      }),
    [people, pps],
  );

  return (
    <>
      {people.map((p) => (
        <div
          key={p.user.id}
          ref={(el) => {
            if (el) marks.current.set(p.user.id, el);
            else marks.current.delete(p.user.id);
          }}
          className="presence-mark"
          style={{ display: "none", color: `oklch(0.74 0.11 ${avatarHue(p.user.color, p.user.id)})` }}
          data-tip={`${p.user.name}'s playhead`}
          aria-hidden="true"
        />
      ))}
    </>
  );
}

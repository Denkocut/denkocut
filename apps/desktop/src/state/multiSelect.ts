// SPDX-License-Identifier: AGPL-3.0-only
// The first pick stays `selected` (the Inspector and every other tool work on
// it alone); the rest are `selectedMore`.

import { useApp, type Selection } from "./store";

/** The same clip: a placed item by id, a piece by its footage and where it plays. */
export function sameClip(a: Selection | null, b: Selection | null): boolean {
  if (!a || !b || a.kind !== b.kind) return false;
  if (a.kind === "placed" && b.kind === "placed") return a.id === b.id;
  if (a.kind === "piece" && b.kind === "piece") return a.media === b.media && Math.abs(a.from - b.from) < 0.001 && Math.abs(a.to - b.to) < 0.001 && Math.abs(a.at - b.at) < 0.001;
  return false;
}

/** Returns false (do a plain click) unless the Color tab is open. */
export function shiftPick(sel: Selection): boolean {
  const { tab, selected, selectedMore } = useApp.getState();
  if (tab !== "color") return false;
  if (!selected) {
    useApp.setState({ selected: sel });
  } else if (sameClip(selected, sel)) {
    const [next, ...rest] = selectedMore;
    if (next) useApp.setState({ selected: next, selectedMore: rest });
  } else if (selectedMore.some((s) => sameClip(s, sel))) {
    useApp.setState({ selectedMore: selectedMore.filter((s) => !sameClip(s, sel)) });
  } else {
    useApp.setState({ selectedMore: [...selectedMore, sel] });
  }
  return true;
}

// Any other change of selection picks one clip again. A refresh follows both
// lists together (tasks.ts), so it never lands here.
useApp.subscribe((s, prev) => {
  if (s.selectedMore.length === 0) return;
  const reselected = s.selected !== prev.selected && s.selectedMore === prev.selectedMore;
  if (reselected || s.tab !== "color") useApp.setState({ selectedMore: [] });
});

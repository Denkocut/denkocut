// SPDX-License-Identifier: AGPL-3.0-only
// Who else is on the video, from the cloud's live feed. Two speeds, so a
// teammate's moving playhead never re-renders React: `usePeople` changes
// only when someone arrives, leaves or opens another tab (the top bar's
// avatars read it), and `onPresenceMove` hands every update to code that
// writes styles directly (the timeline's playhead markers).

import { useEffect } from "react";
import { create } from "zustand";
import { useApp } from "../state/store";
import { cloud, cloudProject, useCan } from "./index";
import type { Presence } from "./types";

const usePresence = create<{ people: Presence[] }>(() => ({ people: [] }));

let latest: Presence[] = [];
const movers = new Set<(people: Presence[]) => void>();

export function usePeople(): Presence[] {
  return usePresence((s) => s.people);
}

/** Every presence update, playheads included. Called once at once with the latest list. */
export function onPresenceMove(listener: (people: Presence[]) => void): () => void {
  movers.add(listener);
  listener(latest);
  return () => movers.delete(listener);
}

const shape = (people: Presence[]) => people.map((p) => `${p.user.id}:${p.user.name}:${p.user.color}:${p.tab ?? ""}`).join("|");

function publish(people: Presence[]): void {
  latest = people;
  if (shape(people) !== shape(usePresence.getState().people)) usePresence.setState({ people });
  for (const listener of movers) listener(people);
}

/** Mounted once, in the top bar. */
export function usePresenceFeed(): void {
  const allowed = useCan("presence");
  const project = useApp((s) => cloudProject(s.project));
  useEffect(() => {
    if (!allowed || !project) {
      publish([]);
      return;
    }
    const stop = cloud().subscribe(project, (what, people) => {
      if (what === "presence" && people) publish(people);
    });
    return () => {
      stop();
      publish([]);
    };
  }, [allowed, project]);
}

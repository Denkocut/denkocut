// SPDX-License-Identifier: AGPL-3.0-only

import { TAB_LABELS } from "../shell/tabs";
import { Avatar } from "../ui/bits";
import { usePeople, usePresenceFeed } from "./presence";
import { avatarHue } from "./rules";
import type { Presence } from "./types";
import "../styles/cloud.css";

const SHOWN = 3;

export function whereText(p: Presence): string {
  if (p.tab === null) return "on the review link";
  const label = (TAB_LABELS as Record<string, string | undefined>)[p.tab];
  return label ? `in ${label}` : "in DenkoCut";
}

const personText = (p: Presence) => `${p.user.name}, ${whereText(p)}`;

export function PresenceAvatars() {
  usePresenceFeed();
  const people = usePeople();
  if (people.length === 0) return null;
  const shown = people.slice(0, SHOWN);
  const rest = people.slice(SHOWN);
  const everyone = `On this video: ${people.map(personText).join("; ")}`;
  return (
    <div className="presence" role="group" tabIndex={0} aria-label={everyone} data-tip={everyone}>
      {shown.map((p) => (
        <span key={p.user.id} className="presence-person" data-tip={personText(p)} aria-hidden="true">
          <Avatar name={p.user.name} hue={avatarHue(p.user.color, p.user.id)} />
        </span>
      ))}
      {rest.length > 0 && (
        <span className="presence-more" data-tip={rest.map(personText).join("; ")} aria-hidden="true">
          +{rest.length}
        </span>
      )}
    </div>
  );
}

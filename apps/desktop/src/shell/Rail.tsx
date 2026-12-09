// SPDX-License-Identifier: AGPL-3.0-only
// The indicator travels between tabs; the panel itself changes instantly.

import { useRef, type KeyboardEvent } from "react";
import { TAB_IDS, type Tab } from "../state/prefs";
import { useApp } from "../state/store";
import { useOpenCommentCount } from "../panels/review/cloudReview";
import { Icon } from "../ui/Icon";
import { ariaKeys } from "../ui/keys";
import { TAB_ICONS, TAB_LABELS } from "./tabs";

const TAB_H = 52;
const GAP = 4;
const IND_H = 24;

export function Rail() {
  const tab = useApp((s) => s.tab);
  const setView = useApp((s) => s.setView);
  const setTab = (next: Tab) => setView({ tab: next });
  const waiting = useApp((s) => s.status?.pending_proposals ?? 0);
  const refs = useRef<(HTMLButtonElement | null)[]>([]);
  const index = TAB_IDS.indexOf(tab);

  const go = (i: number) => {
    const next = TAB_IDS[(i + TAB_IDS.length) % TAB_IDS.length]!;
    setTab(next);
    refs.current[TAB_IDS.indexOf(next)]?.focus();
  };
  const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    const keys: Record<string, () => void> = {
      ArrowDown: () => go(index + 1),
      ArrowUp: () => go(index - 1),
      Home: () => go(0),
      End: () => go(TAB_IDS.length - 1),
    };
    const act = keys[e.key];
    if (act) {
      e.preventDefault();
      act();
    }
  };

  const badges: Partial<Record<Tab, { n: number; text: string }>> =
    waiting > 0 ? { changes: { n: waiting, text: `${waiting} waiting for review` } } : {};
  const comments = useOpenCommentCount();
  if (comments > 0) badges.review = { n: comments, text: comments === 1 ? "1 open comment" : `${comments} open comments` };

  return (
    <nav className="rail" aria-label="Panels">
      <div className="tablist" role="tablist" aria-orientation="vertical" aria-label="Side panel" onKeyDown={onKeyDown}>
        <span className="rail-ind" aria-hidden="true" style={{ transform: `translateY(${index * (TAB_H + GAP) + (TAB_H - IND_H) / 2}px)` }} />
        {TAB_IDS.map((id, i) => {
          const badge = badges[id];
          return (
            <button
              key={id}
              ref={(el) => {
                refs.current[i] = el;
              }}
              type="button"
              role="tab"
              id={`tab-${id}`}
              className="tab"
              aria-selected={id === tab}
              aria-controls="side-panel"
              tabIndex={id === tab ? 0 : -1}
              aria-keyshortcuts={ariaKeys(`Mod+${i + 1}`)}
              onClick={() => setTab(id)}
            >
              <Icon name={TAB_ICONS[id]} />
              <span>{TAB_LABELS[id]}</span>
              {badge && (
                <>
                  <span className="badge" aria-hidden="true">
                    {badge.n}
                  </span>
                  <span className="sr-only">, {badge.text}</span>
                </>
              )}
            </button>
          );
        })}
      </div>
    </nav>
  );
}

// SPDX-License-Identifier: AGPL-3.0-only

import { memo, useCallback, useEffect, useMemo, useRef, useState, type KeyboardEvent } from "react";
import { useShallow } from "zustand/react/shallow";
import { hoverChange, hoveredChange, useIsHovered } from "../../state/marks";
import { EmptyState, PanelHeader, Spinner } from "../../ui/bits";
import { useAgent } from "../../agent/store";
import { Button } from "../../ui/Button";
import { Icon } from "../../ui/Icon";
import { isMenuKey, openContextMenu } from "../../ui/ContextMenu";
import { Menu, type MenuEntry } from "../../ui/Menu";
import { isTyping } from "../../ui/keys";
import { countText, nextWaiting, quoteOf, type ChangeRow, type Quote } from "./model";
import { acceptAll, authorOf, decide, filterByAuthor, reloadChanges, selectChange, useChangeRows, useChanges, type Verb } from "./store";
import "../../styles/changes.css";

const STATE_TEXT: Record<ChangeRow["status"], string> = { waiting: "Waiting for review", done: "Done", reverted: "Reverted", undone: "Undone" };

function QuoteLine({ quote }: { quote: Quote }) {
  return (
    <p className="chg-quote">
      “
      {quote.cut && (
        <span className="chg-cut">
          <span className="sr-only">Removes </span>
          {quote.cut}
        </span>
      )}
      {quote.cut && quote.keep && " "}
      {quote.keep && (
        <span className="chg-keep">
          <span className="sr-only">{quote.cut ? "keeps " : "Brings back "}</span>
          {quote.keep}
        </span>
      )}
      ”
    </p>
  );
}

function rowEntries(row: ChangeRow, onAct: (row: ChangeRow, verb: Verb) => void): MenuEntry[] {
  if (row.status === "waiting") {
    return [
      { kind: "item", id: "chg.apply", label: "Accept", keys: "A", onSelect: () => onAct(row, "apply") },
      { kind: "item", id: "chg.reject", label: "Revert", keys: "R", onSelect: () => onAct(row, "reject") },
    ];
  }
  if (row.status === "done") return [{ kind: "item", id: "chg.undo", label: "Undo", keys: "U", onSelect: () => onAct(row, "undo") }];
  return [{ kind: "item", id: "chg.apply", label: row.status === "undone" ? "Redo" : "Apply", keys: "A", onSelect: () => onAct(row, "apply") }];
}

const Row = memo(function Row({
  row,
  selected,
  tabbable,
  quote,
  onAct,
}: {
  row: ChangeRow;
  selected: boolean;
  tabbable: boolean;
  quote: Quote | null;
  onAct: (row: ChangeRow, verb: Verb) => void;
}) {
  const lit = useIsHovered(row.id);
  return (
    <li
      className={`chg ${row.status}${selected ? " sel" : ""}${lit ? " lit" : ""}`}
      data-row={row.id}
      onContextMenu={(e) => {
        e.preventDefault();
        selectChange(row.id);
        openContextMenu(row.title, rowEntries(row, onAct), { x: e.clientX, y: e.clientY });
      }}
      onMouseEnter={() => hoverChange(row.id)}
      onMouseLeave={() => {
        if (hoveredChange() === row.id) hoverChange(null);
      }}
    >
      <button
        type="button"
        className="chg-row"
        data-change={row.id}
        tabIndex={tabbable ? 0 : -1}
        aria-expanded={selected}
        onClick={() => selectChange(row.id)}
        onKeyDown={(e) => {
          if (!isMenuKey(e)) return;
          e.preventDefault();
          e.stopPropagation();
          selectChange(row.id);
          openContextMenu(row.title, rowEntries(row, onAct), e.currentTarget);
        }}
        onFocus={(e) => {
          if (!selected && e.currentTarget.matches(":focus-visible")) selectChange(row.id);
        }}
      >
        <span className="chg-ring" aria-hidden="true">
          <span className="chg-fill">
            <svg viewBox="0 0 14 14">
              <path d="M4.3 7.3l1.9 1.9 3.6-4" />
            </svg>
          </span>
        </span>
        <span className="chg-title">{row.title}</span>
        <span className="sr-only">, {row.status === "done" ? row.doneText : STATE_TEXT[row.status]}</span>
        {row.meta && <span className="chg-meta">{row.meta}</span>}
      </button>
      {selected && (
        <div className="chg-details">
          {row.reason && <p className="chg-why">{row.reason}</p>}
          {quote && <QuoteLine quote={quote} />}
          <div className="chg-actions">
            {row.status === "waiting" ? (
              <>
                <Button variant="primary" keys="A" onClick={() => onAct(row, "apply")}>
                  Accept<kbd aria-hidden="true">A</kbd>
                </Button>
                <Button keys="R" onClick={() => onAct(row, "reject")}>
                  Revert<kbd aria-hidden="true">R</kbd>
                </Button>
              </>
            ) : (
              <>
                <span className="chg-done">{row.doneText}</span>
                {row.status === "done" ? (
                  <Button variant="ghost" keys="U" onClick={() => onAct(row, "undo")}>
                    Undo<kbd aria-hidden="true">U</kbd>
                  </Button>
                ) : (
                  <Button variant="ghost" keys="A" onClick={() => onAct(row, "apply")}>
                    {row.status === "undone" ? "Redo" : "Apply"}
                    <kbd aria-hidden="true">A</kbd>
                  </Button>
                )}
              </>
            )}
          </div>
        </div>
      )}
    </li>
  );
});

function AuthorFilter({ authors, active }: { authors: string[]; active: string | null }) {
  const agents = useAgent((s) => s.agents);
  const ref = useRef<HTMLButtonElement>(null);
  const [menu, setMenu] = useState<{ keyboard: boolean } | null>(null);
  const name = (author: string) => (author === "human" ? "You" : (agents?.find((a) => a.author === author)?.name ?? author.slice("agent:".length)));
  const items: MenuEntry[] = [
    { kind: "radio", id: "everyone", label: "Everyone", checked: active === null, onSelect: () => filterByAuthor(null) },
    { kind: "separator" },
    ...authors.map((a): MenuEntry => ({ kind: "radio", id: a, label: name(a), checked: active === a, onSelect: () => filterByAuthor(a) })),
  ];
  return (
    <>
      <Button
        ref={ref}
        variant="ghost"
        className="chg-by"
        aria-haspopup="menu"
        aria-expanded={menu !== null}
        onClick={(e) => setMenu((m) => (m ? null : { keyboard: e.detail === 0 }))}
      >
        <span className="sr-only">Changes by </span>
        <span className="chg-by-name">{active ? name(active) : "Everyone"}</span>
        <Icon name="caretDown" />
      </Button>
      <Menu open={menu !== null} anchor={ref} items={items} label="Show changes by" side="bottom-end" openedWithKeyboard={menu?.keyboard} onClose={() => setMenu(null)} />
    </>
  );
}

export function ChangesPanel() {
  const allRows = useChangeRows();
  const { selected, focus, read, loading, error, work, media, author } = useChanges(
    useShallow((s) => ({ selected: s.selected, focus: s.focus, read: s.read, loading: s.loading, error: s.error, work: s.work, media: s.media, author: s.author })),
  );
  // You first, then agents in the order they first did. The filter falls back
  // to everyone once its author has none left.
  const authors = useMemo(() => {
    const all = [...new Set(allRows.map(authorOf))];
    return all.includes("human") ? ["human", ...all.filter((a) => a !== "human")] : all;
  }, [allRows]);
  const active = author !== null && authors.includes(author) ? author : null;
  const rows = useMemo(() => (active ? allRows.filter((r) => authorOf(r) === active) : allRows), [allRows, active]);
  const list = useRef<HTMLUListElement>(null);
  const waiting = rows.filter((r) => r.status === "waiting").length;
  const current = rows.find((r) => r.id === selected) ?? null;
  const quote = useMemo(() => (current ? quoteOf(current.proposal, media) : null), [current, media]);
  const tabbableId = current?.id ?? rows[0]?.id;

  // A keyboard move or "accepting moves on" hands the row the keyboard once it's drawn.
  useEffect(() => {
    if (!focus) return;
    const el = list.current?.querySelector<HTMLButtonElement>(`[data-change="${CSS.escape(focus)}"]`);
    if (el) {
      el.focus({ preventScroll: true });
      useChanges.setState({ focus: null });
    }
  }, [focus, rows]);

  // The selected row stays in view, however it was picked (a band, the transport).
  useEffect(() => {
    if (!selected) return;
    list.current?.querySelector(`[data-row="${CSS.escape(selected)}"]`)?.scrollIntoView({ block: "nearest" });
  }, [selected]);

  const act = (row: ChangeRow, verb: Verb) => {
    const next = verb !== "undo" && row.status === "waiting" ? nextWaiting(rows, row.id) : null;
    if (next) selectChange(next, { focus: true });
    void decide(verb, row.id).then(() => {
      // The edit moved around it: put the playhead back on the change moved to.
      if (next && useChanges.getState().selected === next) selectChange(next);
    });
  };
  // One callback for every row, so a decision re-renders only the rows it changes.
  const latestAct = useRef(act);
  latestAct.current = act;
  const onAct = useCallback((row: ChangeRow, verb: Verb) => latestAct.current(row, verb), []);

  // Only while the list has focus, so J and K play backwards and pause
  // everywhere else.
  const onKeyDown = (e: KeyboardEvent<HTMLUListElement>) => {
    if (e.ctrlKey || e.metaKey || e.altKey || e.shiftKey || isTyping(e.target)) return;
    const id = (e.target as HTMLElement).closest<HTMLElement>("[data-row]")?.dataset.row ?? selected;
    const i = rows.findIndex((r) => r.id === id);
    const row = rows[i];
    const moveTo = (to: number) => {
      const target = rows[Math.max(0, Math.min(rows.length - 1, to))];
      if (target) selectChange(target.id, { focus: true });
    };
    const key = e.key.length === 1 ? e.key.toLowerCase() : e.key;
    const handled: Record<string, () => void> = {
      j: () => moveTo(i + 1),
      ArrowDown: () => moveTo(i + 1),
      k: () => moveTo(i - 1),
      ArrowUp: () => moveTo(i - 1),
      Home: () => moveTo(0),
      End: () => moveTo(rows.length - 1),
      a: () => row && row.status !== "done" && act(row, "apply"),
      r: () => row?.status === "waiting" && act(row, "reject"),
      u: () => row?.status === "done" && act(row, "undo"),
    };
    const run = handled[key];
    if (!run) return;
    e.preventDefault();
    if (!e.repeat || key.length > 1 || key === "j" || key === "k") run();
  };

  let body;
  if (!read && error) {
    body = <EmptyState title="Couldn't read the changes" text={error} action={<Button onClick={reloadChanges}>Try again</Button>} />;
  } else if (!read) {
    body = (
      <div className="chg-loading" role="status">
        <Spinner />
        Reading the changes…
      </div>
    );
  } else if (rows.length === 0 && !work) {
    body = <EmptyState title="No changes yet" text="Ask the agent for an edit, or cut words in the Transcript." />;
  } else {
    body = (
      <>
        {error && (
          <div className="chg-error" role="alert">
            <p>Couldn't read the latest changes. {error}</p>
            <Button onClick={reloadChanges}>Try again</Button>
          </div>
        )}
        <ul ref={list} className="chg-list" aria-labelledby="side-panel-title" aria-busy={loading || undefined} onKeyDown={onKeyDown}>
          {work && (
            <li className="chg working">
              <div className="chg-row">
                <Spinner />
                <span className="chg-title">{work}…</span>
                <span className="sr-only">, in progress</span>
              </div>
            </li>
          )}
          {rows.map((r) => (
            <Row key={r.id} row={r} selected={r.id === selected} tabbable={r.id === tabbableId} quote={r.id === selected ? quote : null} onAct={onAct} />
          ))}
        </ul>
      </>
    );
  }

  return (
    <>
      <PanelHeader
        id="side-panel-title"
        title="Changes"
        sub={
          read && (rows.length > 0 || work) ? (
            <>
              {countText(waiting, Boolean(work))}
              {loading && (
                <span className="chg-refresh" aria-hidden="true">
                  <Spinner small />
                </span>
              )}
            </>
          ) : undefined
        }
        action={
          <span className="chg-head-actions">
            {authors.length > 1 && <AuthorFilter authors={authors} active={active} />}
            <Button
              variant="ghost"
              disabled={waiting === 0 ? "Nothing is waiting for review" : false}
              onClick={() => void acceptAll(active ? rows.filter((r) => r.status === "waiting").map((r) => r.id) : undefined)}
            >
              Accept all
            </Button>
          </span>
        }
      />
      <div className="panel-body scroll">{body}</div>
    </>
  );
}

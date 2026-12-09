// SPDX-License-Identifier: AGPL-3.0-only

import { useEffect, useMemo, useRef, useState, type FormEvent, type KeyboardEvent } from "react";
import { useShallow } from "zustand/react/shallow";
import { useAgent } from "../../agent/store";
import { canUse, useCloudSession } from "../../cloud";
import { useApp } from "../../state/store";
import { errorText } from "../../state/tasks";
import { PanelHeader, Spinner } from "../../ui/bits";
import { Button } from "../../ui/Button";
import { toast } from "../../ui/Toast";
import { inTreeOrder, metaText, nameProblem, nextTryName, type Version } from "./model";
import { makeCopy, reloadVersions, renameVersion, switchVersion, useVersions } from "./store";
import { Critic } from "./Critic";
import { PaidReview } from "./PaidReview";
import "../../styles/review.css";

function NameField({
  id,
  label,
  initial,
  versions,
  self,
  submitLabel,
  saveOnBlur,
  onSave,
  onCancel,
}: {
  id: string;
  label: string;
  initial: string;
  versions: Version[];
  self?: string;
  /** With a label, a visible button saves; without, Enter does. */
  submitLabel?: string;
  saveOnBlur?: boolean;
  onSave: (name: string) => Promise<void>;
  onCancel: () => void;
}) {
  const [value, setValue] = useState(initial);
  const [error, setError] = useState<string | null>(null);
  const [tried, setTried] = useState(false);
  const [saving, setSaving] = useState(false);
  const input = useRef<HTMLInputElement>(null);

  useEffect(() => {
    input.current?.focus();
    input.current?.select();
  }, []);

  const save = async () => {
    if (saving) return;
    setTried(true);
    const problem = nameProblem(value, versions, self);
    if (problem) {
      setError(problem);
      input.current?.focus();
      return;
    }
    const name = value.trim();
    if (self && name === initial) {
      onCancel();
      return;
    }
    setSaving(true);
    try {
      await onSave(name);
    } catch (e) {
      setError(errorText(e));
      setSaving(false);
      input.current?.focus();
    }
  };

  const onSubmit = (e: FormEvent) => {
    e.preventDefault();
    void save();
  };

  return (
    <form className={submitLabel ? "rv-name-form" : "rv-name-form inline"} noValidate onSubmit={onSubmit}>
      {submitLabel ? (
        <label className="field-label" htmlFor={id}>
          {label}
        </label>
      ) : null}
      <input
        ref={input}
        id={id}
        className="field-input"
        type="text"
        autoComplete="off"
        spellCheck={false}
        enterKeyHint="done"
        aria-label={submitLabel ? undefined : label}
        aria-invalid={error ? true : undefined}
        aria-describedby={error ? `${id}-error` : undefined}
        value={value}
        onChange={(e) => {
          setValue(e.target.value);
          if (tried) setError(nameProblem(e.target.value, versions, self));
        }}
        onKeyDown={(e) => {
          if (e.key === "Escape") {
            e.preventDefault();
            e.stopPropagation();
            onCancel();
          }
        }}
        onBlur={(e) => {
          // A press on this form's own buttons isn't leaving it.
          if (!saveOnBlur || e.currentTarget.form?.contains(e.relatedTarget)) return;
          if (value.trim() === initial || nameProblem(value, versions, self)) onCancel();
          else void save();
        }}
      />
      {error && (
        <p id={`${id}-error`} className="field-error">
          {error}
        </p>
      )}
      {submitLabel && (
        <div className="rv-name-actions">
          <Button type="submit" variant="primary" disabled={saving ? "Making the copy" : false}>
            {submitLabel}
          </Button>
          <Button variant="ghost" onClick={onCancel}>
            Cancel
          </Button>
        </div>
      )}
    </form>
  );
}

/**
 * Every command acts on the current version, so switching while the agent
 * works would send the rest of its changes to the other version.
 */
function useSwitchBlocked(): { reason: string | false; agent: boolean } {
  const busy = useApp((s) => s.busy);
  const agent = useAgent((s) => s.running !== null);
  if (agent) return { reason: "Wait for the agent to finish, or stop it", agent };
  return { reason: busy ? `Wait for “${busy}” to finish` : false, agent };
}

function VersionList({ versions }: { versions: Version[] }) {
  const ordered = useMemo(() => inTreeOrder(versions), [versions]);
  const { reason: blocked, agent } = useSwitchBlocked();
  const [renaming, setRenaming] = useState<string | null>(null);
  const [focused, setFocused] = useState<string | null>(null);
  /** A row to focus once it's drawn. */
  const [focusNext, setFocusNext] = useState<string | null>(null);
  const [copying, setCopying] = useState(false);
  const list = useRef<HTMLUListElement>(null);
  const current = versions.find((x) => x.current) ?? null;
  const tabbable = ordered.some((x) => x.id === focused) ? focused : (current?.id ?? ordered[0]?.id);

  useEffect(() => {
    if (!focusNext) return;
    const row = list.current?.querySelector<HTMLButtonElement>(`[data-version="${CSS.escape(focusNext)}"]`);
    if (row) {
      row.focus();
      setFocusNext(null);
    }
  }, [focusNext, ordered, renaming]);

  const pick = (v: Version) => {
    if (v.current) return;
    if (blocked) {
      toast({ text: `${blocked}.` });
      return;
    }
    void switchVersion(v);
  };

  const onKeyDown = (e: KeyboardEvent<HTMLUListElement>) => {
    if (e.ctrlKey || e.metaKey || e.altKey || renaming) return;
    const id = (e.target as HTMLElement).closest<HTMLElement>("[data-version]")?.dataset.version;
    const i = ordered.findIndex((x) => x.id === id);
    if (i < 0) return;
    const to = { ArrowDown: i + 1, ArrowUp: i - 1, Home: 0, End: ordered.length - 1 }[e.key];
    if (to !== undefined) {
      e.preventDefault();
      const target = ordered[Math.max(0, Math.min(ordered.length - 1, to))];
      if (target) list.current?.querySelector<HTMLButtonElement>(`[data-version="${CSS.escape(target.id)}"]`)?.focus();
    } else if (e.key === "F2") {
      e.preventDefault();
      setRenaming(ordered[i]?.id ?? null);
    }
  };

  const doneRenaming = (id: string) => {
    setRenaming(null);
    // Unless the rename ended because focus went elsewhere.
    const at = document.activeElement;
    if (!at || at === document.body || list.current?.contains(at)) setFocusNext(id);
  };

  return (
    <>
      {agent && current && (
        <p className="rv-note">
          The agent is editing {current.name}. Switch when it’s done, so its changes stay in {current.name}.
        </p>
      )}
      <ul ref={list} className="rv-list" aria-label="Versions" onKeyDown={onKeyDown}>
        {ordered.map((v) => (
          <li key={v.id} className={v.current ? "rv-v on" : "rv-v"}>
            {renaming === v.id ? (
              <div className="rv-row editing">
                <span className="rv-dot" aria-hidden="true" />
                <NameField
                  id={`rv-rename-${v.id}`}
                  label={`Rename ${v.name}`}
                  initial={v.name}
                  versions={versions}
                  self={v.id}
                  saveOnBlur
                  onSave={async (name) => {
                    await renameVersion(v.id, name);
                    doneRenaming(v.id);
                  }}
                  onCancel={() => doneRenaming(v.id)}
                />
              </div>
            ) : (
              <button
                type="button"
                className="rv-row"
                data-version={v.id}
                tabIndex={v.id === tabbable ? 0 : -1}
                aria-current={v.current ? "true" : undefined}
                aria-keyshortcuts="F2"
                data-tip={!v.current && blocked ? blocked : undefined}
                onFocus={() => setFocused(v.id)}
                // The second press of a double-click renames instead.
                onClick={(e) => e.detail < 2 && pick(v)}
                onDoubleClick={() => setRenaming(v.id)}
              >
                <span className="rv-dot" aria-hidden="true" />
                <span className="rv-text">
                  <span className="rv-name">{v.name}</span>
                  <span className="rv-meta">
                    <span className="sr-only">, </span>
                    {metaText(v, versions)}
                  </span>
                </span>
              </button>
            )}
          </li>
        ))}
      </ul>
      {copying ? (
        <div className="rv-new">
          <NameField
            id="rv-new-name"
            label={`Name of the copy of ${current?.name ?? "this version"}`}
            initial={nextTryName(versions)}
            versions={versions}
            submitLabel="Make copy"
            onSave={async (name) => {
              if (blocked) throw new Error(`${blocked}.`);
              await makeCopy(name);
              setCopying(false);
              const made = useVersions.getState().current;
              if (made) setFocusNext(made);
            }}
            onCancel={() => setCopying(false)}
          />
        </div>
      ) : (
        <button type="button" className="linkbtn rv-newv" onClick={() => setCopying(true)}>
          Make a copy to try something
        </button>
      )}
    </>
  );
}

function Versions() {
  const { versions, read, missing, error } = useVersions(useShallow((s) => ({ versions: s.versions, read: s.read, missing: s.missing, error: s.error })));
  const session = useCloudSession();

  let body;
  if (missing) {
    body = (
      <div className="rv-status">
        <p className="rv-status-title">Needs a newer engine</p>
        <p>This copy of the DenkoCut engine was built before versions. Update it, then try again.</p>
        <Button onClick={reloadVersions}>Try again</Button>
      </div>
    );
  } else if (!read && error) {
    body = (
      <div className="rv-status" role="alert">
        <p className="rv-status-title">Couldn’t read the versions</p>
        <p>{error}</p>
        <Button onClick={reloadVersions}>Try again</Button>
      </div>
    );
  } else if (!read) {
    body = (
      <p className="rv-loading" role="status">
        <Spinner small />
        Reading the versions…
      </p>
    );
  } else {
    body = (
      <>
        {error && (
          <div className="rv-status stale" role="alert">
            <p>Couldn’t read the latest versions. {error}</p>
            <Button onClick={reloadVersions}>Try again</Button>
          </div>
        )}
        <VersionList versions={versions} />
      </>
    );
  }

  return (
    <section className="rv-versions" aria-labelledby="rv-versions-title">
      <h3 id="rv-versions-title" className="group-label rv-vlabel">
        Versions{!canUse(session, "sharedVersions") && <span className="rv-free">Free on this computer</span>}
      </h3>
      {body}
    </section>
  );
}

export function ReviewPanel() {
  const current = useVersions((s) => s.versions.find((x) => x.current)?.name);
  return (
    <>
      <PanelHeader id="side-panel-title" title="Review" sub={current ? <span className="rv-sub">Working on {current}</span> : undefined} />
      <div className="panel-body scroll rv-body">
        <PaidReview />
        <Critic />
        <Versions />
      </div>
    </>
  );
}

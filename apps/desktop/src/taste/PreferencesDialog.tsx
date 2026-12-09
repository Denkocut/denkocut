// SPDX-License-Identifier: AGPL-3.0-only
// Every agent follows the preferences before DenkoCut's own editing guidance.

import { useEffect, useState } from "react";
import { canUse, cloud, useCloudSession } from "../cloud";
import type { SharedPreferences } from "../cloud/types";
import { sharePreferences, applySharedPreferences } from "../shell/sharedKits";
import { useApp } from "../state/store";
import { errorText } from "../state/tasks";
import { Button } from "../ui/Button";
import { Spinner } from "../ui/bits";
import { Dialog } from "../ui/Dialog";
import { runInBackground } from "../engine";
import { emptyLink, readySources, SourceList, sourcesProblem, StudyProgress, type Source } from "./StudyParts";
import { readPreferences, resetStudy, savePreferences, study, useStudy } from "./study";

type Loaded = { status: "loading" } | { status: "failed"; message: string } | { status: "ok"; saved: string };

/** The preferences as editable text, kept in step with what's saved (a finished study reloads it unless it was changed here). */
export function usePreferencesText(open: boolean) {
  const [loaded, setLoaded] = useState<Loaded>({ status: "loading" });
  const [text, setText] = useState("");
  const phase = useStudy((s) => s.phase);

  const load = () => {
    setLoaded({ status: "loading" });
    readPreferences()
      .then((p) => {
        setLoaded({ status: "ok", saved: p.body });
        setText(p.body);
      })
      .catch((e: unknown) => setLoaded({ status: "failed", message: errorText(e) }));
  };
  useEffect(() => {
    if (open) load();
  }, [open]);
  useEffect(() => {
    if (open && phase === "done" && (loaded.status !== "ok" || text === loaded.saved)) load();
    // Only a study finishing reloads.
    // eslint-disable-next-line react-hooks/exhaustive-deps -- reacting to open, text or loaded would reload the preferences and wipe what is being typed
  }, [phase]);

  const save = async () => {
    const body = text.trim();
    const saved = body ? await savePreferences(body) : await runInBackground("editing-preferences", { clear: true }).then(() => ({ body: "" }));
    setLoaded({ status: "ok", saved: saved.body });
    setText(saved.body);
  };
  const changed = loaded.status === "ok" && text.trim() !== loaded.saved;
  return { loaded, text, setText, save, changed, load };
}

export function PreferencesText({ value, onChange }: { value: string; onChange: (text: string) => void }) {
  return (
    <div className="field">
      <label className="field-label" htmlFor="editing-preferences">
        Your editing preferences
      </label>
      <textarea
        id="editing-preferences"
        className="field-input ts-text"
        spellCheck={false}
        placeholder="None yet. Study your videos below, or write how you like your videos edited."
        value={value}
        onChange={(e) => onChange(e.target.value)}
        aria-describedby="editing-preferences-hint"
      />
      <span id="editing-preferences-hint" className="field-hint">
        Your agents follow these on every video, before DenkoCut&rsquo;s own editing guidance. What you ask for on a video comes first.
      </span>
    </div>
  );
}

export function PreferencesDialog({ open, onClose }: { open: boolean; onClose: () => void }) {
  const prefs = usePreferencesText(open);
  const phase = useStudy((s) => s.phase);
  const [sources, setSources] = useState<Source[]>([emptyLink()]);
  const [saving, setSaving] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);

  const save = async () => {
    setSaving(true);
    setProblem(null);
    try {
      await prefs.save();
      onClose();
    } catch (e) {
      setProblem(errorText(e));
    } finally {
      setSaving(false);
    }
  };
  const blocked = sourcesProblem(sources);

  return (
    <Dialog
      open={open}
      onClose={onClose}
      title="Editing preferences"
      width={600}
      footer={
        <>
          <span className="dialog-foot-note" role="status">
            {problem}
          </span>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" onClick={() => void save()} disabled={saving ? "Saving…" : prefs.changed ? false : "Nothing changed"}>
            Save
          </Button>
        </>
      }
    >
      <div className="ts-dialog">
        {prefs.loaded.status === "loading" ? (
          <p className="ts-loading" role="status">
            <Spinner small /> Reading your preferences…
          </p>
        ) : prefs.loaded.status === "failed" ? (
          <div className="ts-problem" role="alert">
            <span>{prefs.loaded.message}</span>
            <Button onClick={prefs.load}>Try again</Button>
          </div>
        ) : (
          <PreferencesText value={prefs.text} onChange={prefs.setText} />
        )}

        {prefs.loaded.status === "ok" && <SharedPreferencesSection open={open} changed={prefs.changed} onUsed={prefs.load} />}

        <section className="settings-section" aria-labelledby="study-h">
          <h3 id="study-h">Study your videos</h3>
          {phase === "idle" ? (
            <>
              <SourceList items={sources} onChange={setSources} />
              <div>
                <Button onClick={() => void study(readySources(sources))} disabled={blocked}>
                  Study videos
                </Button>
              </div>
            </>
          ) : (
            <>
              <StudyProgress />
              {(phase === "done" || phase === "failed" || phase === "stopped") && (
                <div>
                  <Button
                    variant="ghost"
                    icon="plus"
                    onClick={() => {
                      resetStudy();
                      setSources([emptyLink()]);
                    }}
                  >
                    Study other videos
                  </Button>
                </div>
              )}
            </>
          )}
        </section>
      </div>
    </Dialog>
  );
}

const DAY = new Intl.DateTimeFormat("en-US", { month: "short", day: "numeric" });

function SharedPreferencesSection({ open, changed, onUsed }: { open: boolean; changed: boolean; onUsed: () => void }) {
  const allowed = canUse(useCloudSession(), "sharedKits");
  const [shared, setShared] = useState<SharedPreferences | null>(null);
  const [busy, setBusy] = useState<"use" | "share" | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [said, setSaid] = useState("");

  useEffect(() => {
    if (!open || !allowed) return;
    setProblem(null);
    setSaid("");
    cloud()
      .preferences()
      .then(setShared)
      .catch((e: unknown) => setProblem(errorText(e)));
  }, [open, allowed]);

  if (!allowed) return null;
  const act = async (what: "use" | "share") => {
    if (busy) return;
    setBusy(what);
    setProblem(null);
    try {
      if (what === "use") {
        await applySharedPreferences();
        onUsed();
        setSaid("The shared preferences are now the ones on this computer.");
      } else {
        await sharePreferences();
        setShared(await cloud().preferences());
        setSaid("Your preferences are shared.");
      }
    } catch (e) {
      setProblem(errorText(e));
    } finally {
      setBusy(null);
    }
  };
  const has = shared !== null && shared.body.trim() !== "";
  return (
    <section className="settings-section" aria-labelledby="shared-prefs-h">
      <h3 id="shared-prefs-h">Shared preferences</h3>
      <p className="field-hint">
        {shared === null
          ? "Reading the shared preferences…"
          : has && shared.updated && shared.by
            ? `Shared by ${shared.by} on ${DAY.format(new Date(shared.updated))}. Using them replaces yours, and DenkoCut keeps a copy of yours.`
            : "None shared yet."}
      </p>
      <div className="ts-actions">
        <Button onClick={() => void act("use")} disabled={busy === "use" ? "Working…" : busy !== null || !has}>
          Use the shared ones
        </Button>
        {shared?.canEdit !== false && (
          <Button variant="ghost" onClick={() => void act("share")} disabled={busy === "share" ? "Sharing…" : busy !== null ? true : changed ? "Save first" : false}>
            Share yours
          </Button>
        )}
      </div>
      {problem && (
        <p className="field-error" role="alert">
          {problem}
        </p>
      )}
      <span className="sr-only" role="status">
        {said}
      </span>
    </section>
  );
}

export const openPreferences = () => useApp.getState().openDialog("editingPreferences");

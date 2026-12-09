// SPDX-License-Identifier: AGPL-3.0-only

import { useEffect, useRef, useState, type FormEvent } from "react";
import { open as openPicker } from "@tauri-apps/plugin-dialog";
import { inTauri } from "../lib/bridge";
import { defaultProjectsFolder } from "../lib/folders";
import { loadProjectsFolder, saveProjectsFolder } from "../lib/prefs";
import { createProject, openFolder, pickFolder, startProject } from "../state/project";
import { useApp } from "../state/store";
import { Button } from "../ui/Button";
import { Field } from "../ui/controls";
import { Dialog, DialogStep } from "../ui/Dialog";
import { Icon, type IconName } from "../ui/Icon";

function Choice({ icon, name, sub, disabled, onPick }: { icon: IconName; name: string; sub: string; disabled: boolean; onPick: () => void }) {
  return (
    <button
      type="button"
      className="ag-kind np-choice"
      aria-disabled={disabled || undefined}
      onClick={() => {
        if (!disabled) onPick();
      }}
    >
      <span className="ag-kind-ic" aria-hidden="true">
        <Icon name={icon} size={18} />
      </span>
      <span className="ag-kind-text">
        <span className="ag-kind-name">{name}</span>
        <span className="np-sub">{sub}</span>
      </span>
      <Icon name="chevronRight" className="ag-go" />
    </button>
  );
}

/**
 * `onStarted` runs once the project is on its way, or the folder picked was a
 * project and is opening; not when the projects folder still has to be chosen.
 */
export function ProjectChoices({ disabled = false, onStarted }: { disabled?: boolean; onStarted?: () => void }) {
  const started = () => {
    if (useApp.getState().newProjectStart === null) onStarted?.();
  };
  return (
    <div className="np-choices" role="group" aria-label="Start a project">
      <Choice
        icon="file"
        name="Blank project"
        sub="Add clips as you go."
        disabled={disabled}
        onPick={() => {
          startProject({ kind: "blank" });
          started();
        }}
      />
      <Choice
        icon="folder"
        name="Import a folder"
        sub="Nothing is copied."
        disabled={disabled}
        onPick={() =>
          void pickFolder("Choose a folder of clips").then(async (folder) => {
            if (!folder) return;
            await openFolder(folder);
            started();
          })
        }
      />
    </div>
  );
}

export function NewProjectDialog({ open: isOpen, onClose }: { open: boolean; onClose: () => void }) {
  const start = useApp((s) => s.newProjectStart);
  const busy = useApp((s) => s.busy);
  const [location, setLocation] = useState("");
  const [problem, setProblem] = useState<string | null>(null);
  const [working, setWorking] = useState(false);
  const locationRef = useRef<HTMLInputElement>(null);
  const choicesRef = useRef<HTMLDivElement>(null);
  const shownStep = useRef<"choose" | "where" | null>(null);
  const step = start ? "where" : "choose";

  useEffect(() => {
    if (!isOpen) {
      shownStep.current = null;
      return;
    }
    if (shownStep.current !== null && shownStep.current !== step) {
      if (step === "where") locationRef.current?.focus();
      else choicesRef.current?.querySelector<HTMLElement>("button")?.focus();
    }
    shownStep.current = step;
  }, [isOpen, step]);

  useEffect(() => {
    if (!isOpen || !start) return;
    let cancelled = false;
    setProblem(null);
    const known = loadProjectsFolder();
    void (known ? Promise.resolve(known) : defaultProjectsFolder().catch(() => "")).then((where) => {
      if (!cancelled) setLocation(where);
    });
    return () => {
      cancelled = true;
    };
  }, [isOpen, start]);

  const pick = async () => {
    if (!inTauri) return;
    const chosen = await openPicker({ directory: true, title: "Choose where projects go", defaultPath: location || undefined });
    if (typeof chosen === "string") {
      setLocation(chosen);
      setProblem(null);
    }
  };

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    const where = location.trim();
    if (!start) return;
    if (!where) {
      setProblem("Choose where projects go.");
      locationRef.current?.focus();
      return;
    }
    setProblem(null);
    setWorking(true);
    try {
      await createProject(where, start, { rethrow: true });
      saveProjectsFolder(where);
      onClose();
    } catch (e) {
      setProblem(e instanceof Error ? e.message : String(e));
      locationRef.current?.focus();
    } finally {
      setWorking(false);
    }
  };

  // One dialog for both steps, so moving between them doesn't replay its entrance.
  // The start is reset when the dialog opens (openNewProject), never as it closes, so its exit shows what it showed.
  return (
    <Dialog
      open={isOpen}
      onClose={onClose}
      title={start ? "Where should projects go?" : "New project"}
      description={start ? "Each project keeps its edit and history in its own folder here. Your clips stay where they are." : undefined}
      width={440}
      onBack={start ? () => useApp.setState({ newProjectStart: null }) : undefined}
      backLabel="Back to New project"
      footer={
        start ? (
          <>
            <Button onClick={onClose}>Cancel</Button>
            <Button variant="primary" type="submit" form="projects-folder-form" disabled={working ? "Working…" : false}>
              {start.kind === "folder" ? "Import folder" : "Create project"}
            </Button>
          </>
        ) : (
          <Button onClick={onClose}>Cancel</Button>
        )
      }
    >
      {start ? (
        <DialogStep step="where" direction="fwd">
        <form id="projects-folder-form" onSubmit={(e) => void submit(e)} noValidate>
          <Field
            ref={locationRef}
            label="Projects folder"
            value={location}
            onChange={(e) => {
              setLocation(e.target.value);
              setProblem(null);
            }}
            error={problem}
            hint="You can change it in Settings."
            spellCheck={false}
            trailing={
              inTauri ? (
                <Button size="large" onClick={() => void pick()}>
                  Choose…
                </Button>
              ) : undefined
            }
          />
        </form>
        </DialogStep>
      ) : (
        <DialogStep step="choose" direction="back">
          <div ref={choicesRef}>
            <ProjectChoices disabled={busy !== null} onStarted={onClose} />
          </div>
        </DialogStep>
      )}
    </Dialog>
  );
}

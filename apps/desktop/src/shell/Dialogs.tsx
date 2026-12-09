// SPDX-License-Identifier: AGPL-3.0-only

import { useEffect, useRef, useState, type FormEvent } from "react";
import { getVersion } from "@tauri-apps/api/app";
import { open } from "@tauri-apps/plugin-dialog";
import { inTauri } from "../lib/bridge";
import { defaultProjectsFolder, nameProblem } from "../lib/folders";
import { baseName, joinPath, parentOf } from "../lib/format";
import { loadProjectsFolder, saveProjectsFolder } from "../lib/prefs";
import { setSpeed } from "../state/edits";
import { saveCopy } from "../state/project";
import { loadBrandKit, useBroll } from "../panels/broll/actions";
import { brandKitText } from "../panels/broll/model";
import { useApp } from "../state/store";
import type { ThemeChoice } from "../state/prefs";
import { Logo } from "../ui/Logo";
import { Button, Kbd } from "../ui/Button";
import { ChoiceChips, Field, Segmented } from "../ui/controls";
import { Dialog } from "../ui/Dialog";
import { shortcutList } from "./commands";
import { ExportDialog } from "./ExportDialog";
import { BrandKitDialog } from "./BrandKitDialog";
import { ShareDialog } from "./ShareDialog";
import { InviteDialog, SignInDialog } from "./Account";
import { BillingDialog } from "./BillingDialog";
import { DevCloudSwitch } from "../cloud/DevCloudSwitch";
import { PreferencesDialog } from "../taste/PreferencesDialog";
import { AgentAvatar } from "../agent/AgentAvatar";
import { RUNTIMES, runtimeLabel, toolName } from "../agent/agents";
import { NewAgentDialog } from "../agent/NewAgentDialog";
import { openDefaultAgentSetup, useAgent } from "../agent/store";
import { NewProjectDialog } from "./NewProject";

type Problem = { field: "name" | "location"; text: string } | null;

const SPEED_PRESETS = [
  { value: "50", label: "50%" },
  { value: "100", label: "100%" },
  { value: "200", label: "200%" },
] as const;
type SpeedPreset = (typeof SPEED_PRESETS)[number]["value"];

/** The sound keeps its pitch. */
function SpeedDialog({ open: isOpen, onClose }: { open: boolean; onClose: () => void }) {
  const target = useApp((s) => s.speedTarget);
  const [value, setValue] = useState("100");
  const [error, setError] = useState<string | null>(null);
  const inputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (isOpen && target) {
      setValue(String(target.percent));
      setError(null);
    }
  }, [isOpen, target]);

  const percent = Number(value.replace("%", "").trim());
  const valid = Number.isFinite(percent) && percent >= 25 && percent <= 400;
  const now = target ? target.length : 0;
  const after = target && valid ? (now * target.percent) / percent : null;

  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (!valid) {
      setError("Use a speed from 25% to 400%.");
      inputRef.current?.focus();
      return;
    }
    onClose();
    if (target) void setSpeed(target.target, Math.round(percent));
  };

  const preset = SPEED_PRESETS.find((p) => Number(p.value) === percent)?.value;
  return (
    <Dialog
      open={isOpen}
      onClose={onClose}
      title="Speed and duration"
      description={target ? `How fast ${target.label} plays. Its sound keeps its pitch.` : undefined}
      footer={
        <>
          <span className="dialog-foot-note">{after != null ? `Plays for ${after.toFixed(1)} s (now ${now.toFixed(1)} s)` : "From 25% to 400%."}</span>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" type="submit" form="speed-form">
            Set speed
          </Button>
        </>
      }
    >
      <form id="speed-form" onSubmit={submit} style={{ display: "flex", flexDirection: "column", gap: 14 }} noValidate>
        <Field
          ref={inputRef}
          label="Speed (%)"
          inputMode="decimal"
          value={value}
          onChange={(e) => {
            setValue(e.target.value);
            setError(null);
          }}
          error={error}
          autoComplete="off"
          spellCheck={false}
        />
        <ChoiceChips<SpeedPreset | "custom">
          label="Common speeds"
          options={[...SPEED_PRESETS]}
          value={preset ?? "custom"}
          onChange={(v) => {
            if (v !== "custom") {
              setValue(v);
              setError(null);
            }
          }}
        />
      </form>
    </Dialog>
  );
}

function SaveAsDialog({ open: isOpen, onClose }: { open: boolean; onClose: () => void }) {
  // Only the path: a refresh while the dialog is open must not reset what's typed.
  const projectPath = useApp((s) => s.project?.path ?? null);
  const [name, setName] = useState(projectPath ? `${baseName(projectPath)} copy` : "Untitled video");
  const [location, setLocation] = useState("");
  const [problem, setProblem] = useState<Problem>(null);
  const [working, setWorking] = useState(false);
  const nameRef = useRef<HTMLInputElement>(null);
  const locationRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (!isOpen) {
      return;
    }
    let cancelled = false;
    setName(projectPath ? `${baseName(projectPath)} copy` : "Untitled video");
    setProblem(null);
    const start = projectPath ? Promise.resolve(parentOf(projectPath)) : defaultProjectsFolder().catch(() => "");
    void start.then((where) => {
      if (!cancelled) setLocation(where);
    });
    return () => {
      cancelled = true;
    };
  }, [isOpen, projectPath]);

  const path = location.trim() && name.trim() ? joinPath(location.trim(), name.trim()) : "";

  const pick = async () => {
    if (!inTauri) {
      return;
    }
    const chosen = await open({ directory: true, title: "Choose where the folder goes", defaultPath: location || undefined });
    if (typeof chosen === "string") {
      setLocation(chosen);
    }
  };

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    const nameIssue = nameProblem(name);
    if (nameIssue) {
      setProblem({ field: "name", text: nameIssue });
      nameRef.current?.focus();
      return;
    }
    if (!location.trim()) {
      setProblem({ field: "location", text: "Choose where the folder goes." });
      locationRef.current?.focus();
      return;
    }
    setProblem(null);
    setWorking(true);
    try {
      await saveCopy(path);
      onClose();
    } catch (e) {
      setProblem({ field: "name", text: e instanceof Error ? e.message : String(e) });
      nameRef.current?.focus();
    } finally {
      setWorking(false);
    }
  };

  const formId = "save-as-form";
  return (
    <Dialog
      open={isOpen}
      onClose={onClose}
      title="Save as"
      description="The edit, its history and the transcripts go to a new folder, and you carry on there. The footage stays where it is."
      footer={
        <>
          <span className="dialog-foot-note">{path ? `Creates ${path}` : "Type a name and choose a place."}</span>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" type="submit" form={formId} disabled={working ? "Working…" : false}>
            Save
          </Button>
        </>
      }
    >
      <form id={formId} onSubmit={(e) => void submit(e)} style={{ display: "flex", flexDirection: "column", gap: 14 }} noValidate>
        <Field
          ref={nameRef}
          label="Name"
          value={name}
          onChange={(e) => setName(e.target.value)}
          error={problem?.field === "name" ? problem.text : null}
          autoComplete="off"
          spellCheck={false}
        />
        <Field
          ref={locationRef}
          label="Where it goes"
          value={location}
          onChange={(e) => setLocation(e.target.value)}
          error={problem?.field === "location" ? problem.text : null}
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
    </Dialog>
  );
}

const THEMES = [
  { value: "dark", label: "Dark" },
  { value: "light", label: "Light" },
  { value: "system", label: "Match the system" },
] as const satisfies readonly { value: ThemeChoice; label: string }[];

function ProjectsFolderSetting({ open: isOpen }: { open: boolean }) {
  const [folder, setFolder] = useState<string | null>(null);
  useEffect(() => {
    if (isOpen) setFolder(loadProjectsFolder());
  }, [isOpen]);
  const change = async () => {
    if (!inTauri) return;
    const chosen = await open({ directory: true, title: "Choose where projects go", defaultPath: folder ?? undefined });
    if (typeof chosen === "string") {
      saveProjectsFolder(chosen);
      setFolder(chosen);
    }
  };
  return (
    <section className="settings-section" aria-labelledby="projects-folder-h">
      <h3 id="projects-folder-h">Projects folder</h3>
      <div className="settings-agent">
        <span className="settings-agent-name recent-path">
          <bdi>{folder ?? "Not chosen yet"}</bdi>
        </span>
        <Button disabled={inTauri ? false : "Only in the desktop app"} onClick={() => void change()}>
          {folder ? "Change…" : "Choose…"}
        </Button>
      </div>
      <p className="field-hint">New projects go here. Projects already made stay where they are.</p>
    </section>
  );
}

function SettingsDialog({ open: isOpen, onClose }: { open: boolean; onClose: () => void }) {
  const theme = useApp((s) => s.theme);
  const setView = useApp((s) => s.setView);
  const preset = useAgent((s) => s.defaultAgent);
  const aiSettings = useAgent((s) => s.settings);
  const runtime = RUNTIMES.find((r) => r === preset?.runtime);
  const agent = runtime ? { name: toolName(runtime) ?? "Agent", runtime, model: preset?.model ?? null } : null;
  const kit = brandKitText(useBroll((s) => s.brandKit));
  useEffect(() => {
    if (isOpen) void loadBrandKit();
  }, [isOpen]);
  return (
    <Dialog open={isOpen} onClose={onClose} title="Settings" footer={<Button onClick={onClose}>Done</Button>} width={460}>
      <section className="settings-section" aria-labelledby="default-agent-h">
        <h3 id="default-agent-h">Default agent</h3>
        <div className="settings-agent">
          {agent && <AgentAvatar agent={agent} size="sm" />}
          <span className="settings-agent-name">{agent ? runtimeLabel(agent, aiSettings) : "None yet"}</span>
          <Button
            onClick={() => {
              onClose();
              openDefaultAgentSetup();
            }}
          >
            {agent ? "Change…" : "Choose…"}
          </Button>
        </div>
        <p className="field-hint">{agent ? "Every new video starts with this agent." : "The first agent you add becomes the default."}</p>
      </section>
      <ProjectsFolderSetting open={isOpen} />
      <section className="settings-section" aria-labelledby="brand-kit-h">
        <h3 id="brand-kit-h">Brand kit</h3>
        <div className="settings-agent">
          <span className="settings-agent-name">{kit ?? "Not set up yet"}</span>
          <Button
            onClick={() => {
              onClose();
              useApp.getState().openDialog("brandKit");
            }}
          >
            {kit ? "Edit…" : "Set up…"}
          </Button>
        </div>
        <p className="field-hint">Your logo, font, colours and caption style, for graphics and captions in every video.</p>
      </section>
      <section className="settings-section" aria-labelledby="appearance-h">
        <h3 id="appearance-h">Appearance</h3>
        <Segmented label="Appearance" options={THEMES} value={theme} onChange={(next) => setView({ theme: next })} tall />
        <p className="field-hint">The preview, scopes and thumbnails stay dark in both, so colour is judged fairly.</p>
      </section>
      {import.meta.env.DEV && <DevCloudSwitch />}
    </Dialog>
  );
}

function ShortcutsDialog({ open: isOpen, onClose }: { open: boolean; onClose: () => void }) {
  return (
    <Dialog open={isOpen} onClose={onClose} title="Keyboard shortcuts" width={640} focus="title" footer={<Button onClick={onClose}>Done</Button>}>
      <div className="shortcut-groups">
        {shortcutList().map((g) => (
          <section key={g.group} className="shortcut-group" aria-labelledby={`sc-${g.group}`}>
            <h3 id={`sc-${g.group}`}>{g.group}</h3>
            <ul>
              {g.items.map((item) => (
                <li key={item.label} className="shortcut-row">
                  <span>{item.label}</span>
                  <span className="shortcut-keys">
                    {[item.keys, ...item.also].map((k, i) => (
                      <span key={k} className="shortcut-key">
                        {i > 0 && <span className="shortcut-or">or</span>}
                        <Kbd keys={k} />
                      </span>
                    ))}
                  </span>
                </li>
              ))}
            </ul>
          </section>
        ))}
      </div>
    </Dialog>
  );
}

const CREDITS: [string, string][] = [
  ["FFmpeg", "GPL-3.0, as its own program"],
  ["whisper.cpp and Silero VAD", "MIT"],
  ["sherpa-onnx", "Apache-2.0"],
  ["Parakeet speech models by NVIDIA", "CC-BY-4.0"],
  ["YuNet face model", "MIT"],
  ["MediaPipe selfie segmentation", "Apache-2.0"],
  ["CLIP footage-search model by OpenAI", "MIT"],
  ["yt-dlp", "Unlicense"],
  ["Deno", "MIT"],
  ["Geist and Instrument Serif fonts", "OFL-1.1"],
  ["Phosphor icons", "MIT"],
  ["Lobe Icons (marks belong to their owners)", "MIT"],
];

function AboutDialog({ open: isOpen, onClose }: { open: boolean; onClose: () => void }) {
  const [version, setVersion] = useState("0.1.0");
  useEffect(() => {
    if (inTauri && isOpen) {
      void getVersion().then(setVersion).catch(() => undefined);
    }
  }, [isOpen]);
  return (
    <Dialog open={isOpen} onClose={onClose} title="DenkoCut" width={420} focus="title" footer={<Button onClick={onClose}>Done</Button>}>
      <Logo height={48} symbolOnly className="about-logo" />
      <p className="field-hint">
        Version <span className="mono">{version}</span>. The app and engine are free software under the AGPL-3.0 licence; the project format is open under
        Apache-2.0.
      </p>
      <section aria-labelledby="about-head">
        <h3 id="about-head" className="about-head">
          Also runs
        </h3>
        <ul className="about-credits">
          {CREDITS.map(([name, licence]) => (
            <li key={name}>
              <span>{name}</span>
              <span>{licence}</span>
            </li>
          ))}
        </ul>
      </section>
    </Dialog>
  );
}

/** Every dialog stays mounted so each can play its exit; only the open one shows. */
export function Dialogs() {
  const dialog = useApp((s) => s.dialog);
  const close = useApp((s) => s.closeDialog);
  return (
    <>
      <NewProjectDialog open={dialog === "newProject"} onClose={close} />
      <SaveAsDialog open={dialog === "saveCopy"} onClose={close} />
      <SettingsDialog open={dialog === "settings"} onClose={close} />
      <ShortcutsDialog open={dialog === "shortcuts"} onClose={close} />
      <AboutDialog open={dialog === "about"} onClose={close} />
      <SpeedDialog open={dialog === "speed"} onClose={close} />
      <ExportDialog open={dialog === "export"} onClose={close} />
      <BrandKitDialog open={dialog === "brandKit"} onClose={close} />
      <ShareDialog open={dialog === "share"} onClose={close} />
      <SignInDialog open={dialog === "signIn"} onClose={close} />
      <InviteDialog open={dialog === "invite"} onClose={close} />
      <BillingDialog open={dialog === "billing"} onClose={close} />
      <PreferencesDialog open={dialog === "editingPreferences"} onClose={close} />
      {/* Here, not in the agent column, so it opens while that column is hidden, on any screen. */}
      <NewAgentDialog />
    </>
  );
}

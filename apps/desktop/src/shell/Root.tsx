// SPDX-License-Identifier: AGPL-3.0-only

import { useEffect, useState } from "react";
import { inTauri } from "../lib/bridge";
import { loadRecent, loadWelcomed, saveWelcomed } from "../lib/prefs";
import { openStartupFolder } from "../state/project";
import { listenForProgress, watchProject } from "../state/tasks";
import { useApp } from "../state/store";
import { applyThemeChoice } from "../state/theme";
import { TooltipLayer } from "../ui/Tooltip";
import { ContextMenuHost } from "../ui/ContextMenu";
import { toast, ToastRegion } from "../ui/Toast";
import { installShortcuts } from "./commands";
import { Dialogs } from "./Dialogs";
import { UpdateDialog } from "./UpdateDialog";
import { startUpdates } from "../state/updates";
import { StartScreen } from "./StartScreen";
import { Welcome } from "./Welcome";
import { Workspace } from "./Workspace";

/** A key press turns transitions off until the pointer is used again (Emil: never animate keyboard actions). */
function useInputMode() {
  useEffect(() => {
    const root = document.documentElement;
    const onKey = (e: KeyboardEvent) => {
      if (!["Shift", "Control", "Alt", "Meta"].includes(e.key)) {
        root.classList.add("kb");
      }
    };
    const onPointer = () => root.classList.remove("kb");
    window.addEventListener("keydown", onKey, true);
    window.addEventListener("pointerdown", onPointer, true);
    return () => {
      window.removeEventListener("keydown", onKey, true);
      window.removeEventListener("pointerdown", onPointer, true);
    };
  }, []);
}

export function Root() {
  const theme = useApp((s) => s.theme);
  const project = useApp((s) => s.project);
  const error = useApp((s) => s.error);
  // The welcome shows once, on a new install: not to someone who has opened a video before.
  const [welcome, setWelcome] = useState(() => !loadWelcomed() && loadRecent().length === 0);

  useEffect(() => applyThemeChoice(theme), [theme]);
  useEffect(() => installShortcuts(), []);
  useInputMode();
  useEffect(() => {
    listenForProgress();
    void openStartupFolder();
  }, []);
  useEffect(() => watchProject(), []);
  useEffect(() => startUpdates(), []);
  // Opening a video from the welcome (the File menu, a startup folder) counts as finishing it.
  useEffect(() => {
    if (project && welcome) {
      saveWelcomed();
      setWelcome(false);
    }
  }, [project, welcome]);
  // The web view's own menu (Back, Reload, Print) has no place in the editor.
  // Text fields and selected text keep it, for Cut, Copy and Paste.
  useEffect(() => {
    if (!inTauri) return;
    const native = (e: MouseEvent) => {
      if (e.target instanceof Element && e.target.closest("input, textarea, [contenteditable='true']")) return;
      if (window.getSelection()?.isCollapsed === false) return;
      e.preventDefault();
    };
    window.addEventListener("contextmenu", native);
    return () => window.removeEventListener("contextmenu", native);
  }, []);
  useEffect(() => {
    if (error && project) {
      toast({ text: error, sticky: true });
    }
  }, [error, project]);

  return (
    <>
      {project ? <Workspace /> : welcome ? <Welcome onDone={() => setWelcome(false)} /> : <StartScreen />}
      <Dialogs />
      <UpdateDialog />
      <ContextMenuHost />
      <TooltipLayer />
      <ToastRegion />
    </>
  );
}

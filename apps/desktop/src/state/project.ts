// SPDX-License-Identifier: AGPL-3.0-only
// Footage is always referenced where it is, never copied.

import { open } from "@tauri-apps/plugin-dialog";
import { z } from "zod";
import { addMedia, copyProject, initProject, MEDIA_EXTENSIONS, run, type Status } from "../engine";
import { call, inTauri } from "../lib/bridge";
import { baseName, joinPath, plural } from "../lib/format";
import { loadProjectsFolder, rememberProject } from "../lib/prefs";
import { toast } from "../ui/Toast";
import { placeMedia } from "./edits";
import { useApp, type NewProjectStart } from "./store";
import { errorText, forgetBackgroundJobs, refresh, task } from "./tasks";

/** Nothing of the last project carries over. */
function show(status: Status): void {
  forgetBackgroundJobs();
  useApp.getState().setView({ tab: "media" });
  useApp.setState({
    project: { path: status.project, name: status.name },
    status,
    timeline: null,
    playhead: 0,
    selected: null,
    proxies: {},
    mix: null,
    previewShape: null,
    recent: rememberProject(status.project, status.name),
  });
}

/** The media directly inside it is added; folders inside it are left alone. */
export async function openProject(folder: string): Promise<void> {
  await task("Opening the folder", async () => {
    show(await initProject(folder));
    await refresh();
  });
}

/** False, with nothing shown, when `quietIfTaken` and `<parent>/<key>` is already a folder with things in it. */
async function openFromCloud(key: string, parent: string, quietIfTaken = false): Promise<boolean> {
  let taken = false;
  await task(`Downloading ${key}`, async () => {
    const folder = joinPath(parent, key);
    try {
      await run("sync", { project: folder, open: key });
    } catch (e) {
      if (!quietIfTaken || !/isn't empty/.test(errorText(e))) throw e;
      taken = true;
      return;
    }
    show(await initProject(folder));
    await refresh();
  });
  return !taken;
}

/** The folder's name is the project's key in the cloud, so a taken name means another place, not another name. */
export async function downloadFromCloud(project: { key: string; name: string }): Promise<void> {
  const known = loadProjectsFolder();
  if (known && (await openFromCloud(project.key, known, true))) return;
  const parent = await pickFolder(
    known ? `Your projects folder already has a folder called ${project.key}. Choose another place for it` : `Choose where ${project.name} goes`,
  );
  if (parent) await openFromCloud(project.key, parent);
}

async function startupFolder(): Promise<string | null> {
  return z.string().nullish().parse(await call("startup_folder")) ?? null;
}

/** In the browser preview, the recorded project stands in. */
export async function pickFolder(title: string): Promise<string | null> {
  if (!inTauri) return startupFolder();
  const folder = await open({ directory: true, title });
  return typeof folder === "string" ? folder : null;
}

async function isProject(folder: string): Promise<boolean> {
  return run("status", { project: folder }).then(
    () => true,
    () => false,
  );
}

/** A project opens as it is; any other folder (picked, dropped) is imported into a new project. */
export async function openFolder(folder: string): Promise<void> {
  if (await isProject(folder)) await openProject(folder);
  else startProject({ kind: "folder", folder });
}

export async function chooseFolder(): Promise<void> {
  const folder = await pickFolder("Open a project or a folder of clips");
  if (folder) await openFolder(folder);
}

export function openNewProject(): void {
  useApp.setState({ newProjectStart: null });
  useApp.getState().openDialog("newProject");
}

/** The first time, the New project dialog asks where the projects folder is. */
export function startProject(start: NewProjectStart): void {
  const projects = loadProjectsFolder();
  if (!projects) {
    useApp.setState({ newProjectStart: start });
    useApp.getState().openDialog("newProject");
    return;
  }
  void createProject(projects, start);
}

/**
 * Named "Untitled video" or after the folder, with a number when that name is
 * taken. Throws with `rethrow` so a form can show why.
 */
export async function createProject(projects: string, start: NewProjectStart, options: { rethrow?: boolean } = {}): Promise<void> {
  const name = (start.kind === "folder" && baseName(start.folder).replace(/[:]/g, "").trim()) || "Untitled video";
  await task(
    start.kind === "folder" ? "Importing the folder" : "Starting the project",
    async () => {
      const status = await initFresh(projects, name);
      show(status);
      if (start.kind === "folder") {
        const outcome = await addMedia(status.project, [start.folder]);
        if (outcome.added.length > 0) {
          toast({ text: `Added ${plural(outcome.added.length, "file")}. Nothing was copied.` });
        }
        if (outcome.skipped.length > 0) {
          toast({ text: `Didn't add ${plural(outcome.skipped.length, "file")}: ${outcome.skipped.join("; ")}.`, sticky: true });
        } else if (outcome.added.length === 0) {
          toast({ text: `Found no video, audio or images in ${baseName(start.folder)}.`, sticky: true });
        }
      }
      await refresh();
    },
    options,
  );
}

async function initFresh(projects: string, name: string): Promise<Status> {
  for (let n = 1; ; n++) {
    try {
      return await initProject(joinPath(projects, n === 1 ? name : `${name} ${n}`), true);
    } catch (e) {
      if (n >= 99 || !/isn't empty/.test(errorText(e))) throw e;
    }
  }
}

/**
 * Every change is already written as it's made (history.jsonl only grows), so
 * this says so for anyone used to saving.
 */
export function saveProject(): void {
  toast({ text: "Saved. Every change is saved as you make it." });
}

/** Work carries on in the copy. Throws so the form can show why. */
export async function saveCopy(path: string): Promise<void> {
  const project = useApp.getState().project;
  if (!project) {
    return;
  }
  await task(
    "Saving a copy",
    async () => {
      const copy = await copyProject(project.path, path);
      // The copy has the same edit and footage: the timeline, playhead,
      // selection and preview copies stay.
      useApp.setState({
        project: { path: copy.status.project, name: copy.status.name },
        status: copy.status,
        recent: rememberProject(copy.status.project, copy.status.name),
      });
      await refresh();
      toast({ text: `Saved as ${copy.status.name}. You're working in it now.` });
    },
    { rethrow: true },
  );
}

/** The browser preview has no file picker. */
const PREVIEW_PICKS = [String.raw`D:\Footage\Music\calm-drive.wav`, String.raw`D:\Footage\B-roll\city-street.mp4`];

/** They wait in Media until someone places them. */
export async function importMedia(): Promise<void> {
  const project = useApp.getState().project;
  if (!project) {
    return;
  }
  useApp.getState().setView({ tab: "media" });
  let picked: string[];
  if (inTauri) {
    const chosen = await open({
      multiple: true,
      directory: false,
      title: "Add media",
      filters: [{ name: "Video, audio and images", extensions: MEDIA_EXTENSIONS }],
    });
    picked = chosen ?? [];
  } else {
    picked = PREVIEW_PICKS;
  }
  if (picked.length === 0) {
    return;
  }
  await task("Adding files", async () => {
    const outcome = await addMedia(project.path, picked);
    await refresh();
    if (outcome.added.length > 0) {
      toast({ text: `Added ${plural(outcome.added.length, "file")}. Nothing was copied.` });
    }
    if (outcome.skipped.length > 0) {
      toast({ text: `Didn't add ${plural(outcome.skipped.length, "file")}: ${outcome.skipped.join("; ")}.`, sticky: true });
    }
  });
}

/**
 * `refused` is why the track under them couldn't take them; they go to Media
 * and the toast says why.
 */
export async function importAndPlace(paths: string[], track: string | null, at: number, refused?: string): Promise<void> {
  const project = useApp.getState().project;
  if (!project || paths.length === 0) return;
  let added: string[] = [];
  await task("Adding files", async () => {
    const outcome = await addMedia(project.path, paths);
    added = outcome.added;
    await refresh();
    if (outcome.skipped.length > 0) {
      toast({ text: `Didn't add ${plural(outcome.skipped.length, "file")}: ${outcome.skipped.join("; ")}.`, sticky: true });
    }
  });
  if (!track || added.length === 0) {
    if (added.length > 0) toast({ text: refused ? `Added ${plural(added.length, "file")} to Media. ${refused}.` : `Added ${plural(added.length, "file")}. Nothing was copied.` });
    return;
  }
  let time = at;
  for (const id of added) {
    const clip = useApp.getState().status?.clips.find((c) => c.id === id);
    await placeMedia(id, track, time);
    time += clip ? (clip.kind === "image" ? 4 : clip.duration) : 0;
  }
}

export function closeProject(): void {
  forgetBackgroundJobs();
  useApp.setState({ project: null, status: null, timeline: null, error: null, selected: null, proxies: {}, mix: null });
}

let startupOpened = false;

/** `denkocut-desktop <folder>` or DENKOCUT_OPEN. Runs once, however often it's called. */
export async function openStartupFolder(): Promise<void> {
  if (startupOpened) {
    return;
  }
  startupOpened = true;
  const fromUrl = !inTauri && new URLSearchParams(window.location.search).has("open");
  if (!inTauri && !fromUrl) {
    return;
  }
  const folder = await startupFolder();
  if (!inTauri) {
    useApp.setState({ error: null });
  }
  if (folder) {
    await openProject(folder);
  }
}

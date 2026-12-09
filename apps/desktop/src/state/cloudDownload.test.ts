// SPDX-License-Identifier: AGPL-3.0-only

import { beforeEach, describe, expect, it, vi } from "vitest";

const taken = new Set<string>();
const opened: string[] = [];
const asked: string[] = [];
let projectsFolder: string | null = null;
let picked: string | null = null;

vi.mock("../lib/bridge", () => ({ inTauri: true, call: async () => null }));
vi.mock("../lib/prefs", async (original) => ({ ...(await original<object>()), loadProjectsFolder: () => projectsFolder, rememberProject: () => [] }));
vi.mock("@tauri-apps/plugin-dialog", () => ({
  open: async ({ title }: { title: string }) => {
    asked.push(title);
    return picked;
  },
}));
vi.mock("../engine", () => ({
  MEDIA_EXTENSIONS: [],
  run: async (_name: string, args: { project: string }) => {
    if (taken.has(args.project)) throw new Error(`${args.project} already exists and isn't empty. Choose a new folder.`);
    opened.push(args.project);
    return null;
  },
  initProject: async (folder: string) => ({ project: folder, name: "Launch" }),
}));
vi.mock("./tasks", () => ({
  task: async (_label: string, work: () => Promise<unknown>) => work(),
  errorText: (e: unknown) => (e instanceof Error ? e.message : String(e)),
  refresh: async () => undefined,
  forgetBackgroundJobs: () => undefined,
}));
vi.mock("./edits", () => ({ placeMedia: async () => undefined }));
vi.mock("../ui/Toast", () => ({ toast: () => undefined }));

const { downloadFromCloud } = await import("./project");

beforeEach(() => {
  taken.clear();
  opened.length = 0;
  asked.length = 0;
  projectsFolder = null;
  picked = "E:/Elsewhere";
});

describe("opening a video from the cloud", () => {
  it("goes straight into the projects folder when one is set", async () => {
    projectsFolder = "D:/Videos/DenkoCut";
    await downloadFromCloud({ key: "Launch", name: "Launch" });
    expect(asked).toEqual([]);
    expect(opened).toEqual(["D:/Videos/DenkoCut/Launch"]);
  });

  it("asks where only when no projects folder is set", async () => {
    await downloadFromCloud({ key: "Launch", name: "Launch" });
    expect(asked).toEqual(["Choose where Launch goes"]);
    expect(opened).toEqual(["E:/Elsewhere/Launch"]);
  });

  it("asks for another place when the projects folder already has a folder with that name", async () => {
    projectsFolder = "D:/Videos/DenkoCut";
    taken.add("D:/Videos/DenkoCut/Launch");
    await downloadFromCloud({ key: "Launch", name: "Launch" });
    expect(asked).toEqual(["Your projects folder already has a folder called Launch. Choose another place for it"]);
    expect(opened).toEqual(["E:/Elsewhere/Launch"]);
  });
});

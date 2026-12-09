// SPDX-License-Identifier: AGPL-3.0-only

import { homeDir, videoDir } from "@tauri-apps/api/path";
import { inTauri } from "./bridge";
import { joinPath } from "./format";

export async function defaultProjectsFolder(): Promise<string> {
  if (!inTauri) {
    return String.raw`C:\Users\you\Videos\DenkoCut`;
  }
  const base = await videoDir().catch(() => homeDir());
  return joinPath(base, "DenkoCut");
}

/** What's wrong with a folder name, or null when Windows and macOS both accept it. */
export function nameProblem(name: string): string | null {
  const trimmed = name.trim();
  if (trimmed === "") {
    return "Type a name for the folder.";
  }
  if (/[\\/:*?"<>|]/.test(trimmed)) {
    return 'Folder names can\'t use \\ / : * ? " < > |';
  }
  if (trimmed.endsWith(".")) {
    return "Folder names can't end with a dot.";
  }
  return null;
}

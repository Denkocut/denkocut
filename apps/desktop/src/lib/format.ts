// SPDX-License-Identifier: AGPL-3.0-only
// Numbers use a real minus sign.

const MINUS = "−";

/** A position or length as m:ss.s (h:mm:ss.s past an hour). */
export function clock(t: number): string {
  const total = Math.max(0, Math.round(t * 10)) / 10;
  const h = Math.floor(total / 3600);
  const m = Math.floor((total - h * 3600) / 60);
  const s = total - h * 3600 - m * 60;
  const ss = s.toFixed(1).padStart(4, "0");
  return h > 0 ? `${h}:${String(m).padStart(2, "0")}:${ss}` : `${m}:${ss}`;
}

/** The transport's timecode: m:ss.cc in hundredths (h:mm:ss.cc past an hour). */
export function timecode(t: number): string {
  const total = Math.max(0, Math.round(t * 100)) / 100;
  const h = Math.floor(total / 3600);
  const m = Math.floor((total - h * 3600) / 60);
  const s = total - h * 3600 - m * 60;
  const ss = s.toFixed(2).padStart(5, "0");
  return h > 0 ? `${h}:${String(m).padStart(2, "0")}:${ss}` : `${m}:${ss}`;
}

/** A position as m:ss, for labels. */
export function clockShort(t: number): string {
  const total = Math.max(0, Math.floor(t));
  const h = Math.floor(total / 3600);
  const m = Math.floor((total - h * 3600) / 60);
  const s = total - h * 3600 - m * 60;
  const ss = String(s).padStart(2, "0");
  return h > 0 ? `${h}:${String(m).padStart(2, "0")}:${ss}` : `${m}:${ss}`;
}

export function seconds(t: number): string {
  return `${t.toFixed(1)} s`;
}

export function removed(t: number): string {
  return `${MINUS}${t.toFixed(1)} s`;
}

export function plural(n: number, one: string, many = `${one}s`): string {
  return `${n} ${n === 1 ? one : many}`;
}

export function dollars(amount: number): string {
  if (amount > 0 && amount < 0.01) {
    return "under $0.01";
  }
  return `$${amount.toFixed(2)}`;
}

const COUNT = new Intl.NumberFormat("en-US");
const ONE = new Intl.PluralRules("en-US");

export function credits(n: number): string {
  return ONE.select(n) === "one" ? `${COUNT.format(n)} credit` : `${COUNT.format(n)} credits`;
}

/** Join a folder and a relative file the way the folder spells paths. */
export function joinPath(folder: string, file: string): string {
  const sep = folder.includes("\\") ? "\\" : "/";
  const trimmed = folder.endsWith(sep) ? folder.slice(0, -1) : folder;
  return `${trimmed}${sep}${file.replace(/[\\/]/g, sep)}`;
}

export function baseName(path: string): string {
  const parts = path.split(/[\\/]/).filter(Boolean);
  return parts[parts.length - 1] ?? path;
}

export function folderOf(path: string): string {
  const cut = Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\"));
  return cut > 0 ? path.slice(0, cut) : path;
}

/** The folder that holds a folder; a drive's root keeps its separator ("D:\"). */
export function parentOf(path: string): string {
  const parent = folderOf(path.replace(/[\\/]+$/, ""));
  return /^[A-Za-z]:$/.test(parent) ? `${parent}\\` : parent;
}

/** A clip's name on screen: its path inside the project's folder, or only the file name for a clip from elsewhere. */
export function clipName(clip: { file: string; outside_folder: boolean }): string {
  return clip.outside_folder ? baseName(clip.file) : clip.file;
}

export function clip(text: string, max: number): string {
  return text.length > max ? `${text.slice(0, max - 1).trimEnd()}…` : text;
}

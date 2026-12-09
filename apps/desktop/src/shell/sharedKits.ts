// SPDX-License-Identifier: AGPL-3.0-only
// On this computer shared kits are the ordinary brand kit and preferences,
// which the engine and every agent already read. Files are read and written
// by the Rust side (src-tauri/src/kits.rs), never here.

import { invoke } from "@tauri-apps/api/core";
import { cloud } from "../cloud";
import type { KitFileData, SharedKit } from "../cloud/types";
import { inTauri } from "../lib/bridge";
import { loadBrandKit, saveBrandKit, useBroll } from "../panels/broll/actions";
import { brandKitSet } from "../panels/broll/model";
import { readPreferences, savePreferences } from "../taste/study";

const FONT_FILE = /\.(ttf|otf|woff2?)$/i;
const CAPTION_STYLES = new Set(["outline", "shadow", "boxed", "highlight", "keywords"]);

/**
 * Shares the brand kit on this computer under `name`: as a new shared kit,
 * or in place of shared kit `replace`. Its logo and font file go with it.
 */
export async function shareKit(name: string, replace: string | null): Promise<SharedKit> {
  if (!useBroll.getState().brandKit) await loadBrandKit();
  const local = useBroll.getState().brandKit;
  if (!local || !brandKitSet(local)) throw new Error("Save a brand kit on this computer first, then share it.");
  const fontIsFile = local.font !== null && FONT_FILE.test(local.font);
  const files = inTauri ? await invoke<{ logo: KitFileData | null; font: KitFileData | null }>("brand_kit_files") : { logo: null, font: null };
  let kit = await cloud().saveKit(replace, {
    name,
    colors: local.colors.slice(0, 5),
    caption_style: local.caption_style && CAPTION_STYLES.has(local.caption_style) ? local.caption_style : null,
    font: fontIsFile ? null : local.font,
  });
  if (files.logo || kit.logo) kit = await cloud().setKitFile(kit.id, "logo", files.logo);
  if (files.font || kit.font_file) kit = await cloud().setKitFile(kit.id, "font", files.font);
  return kit;
}

export async function applySharedKit(kit: SharedKit): Promise<void> {
  const copy = async (which: "logo" | "font") => {
    const file = await cloud().kitFile(kit.id, which);
    return invoke<string>("save_shared_kit_file", { kit: kit.id, name: file.name, data: file.data });
  };
  // The browser preview has no files to write: it takes the rest of the kit.
  const logo = kit.logo && inTauri ? await copy("logo") : null;
  const font = kit.font_file && inTauri ? await copy("font") : kit.font;
  await saveBrandKit({
    clear: true,
    ...(logo ? { logo } : {}),
    ...(font ? { font } : {}),
    ...(kit.colors.length ? { colors: kit.colors.join(",") } : {}),
    ...(kit.caption_style ? { caption_style: kit.caption_style } : {}),
  });
}

export async function sharePreferences(): Promise<void> {
  const { body } = await readPreferences();
  if (!body.trim()) throw new Error("Write or study your editing preferences first, then share them.");
  await cloud().setPreferences(body);
}

/** The engine keeps the ones before. */
export async function applySharedPreferences(): Promise<string> {
  const { body } = await cloud().preferences();
  if (!body.trim()) throw new Error("No editing preferences have been shared yet.");
  return (await savePreferences(body)).body;
}

// SPDX-License-Identifier: AGPL-3.0-only
// Writes ../src/icons.rs from Phosphor Icons (MIT, licence in
// LICENSE-phosphor.txt) as installed for the desktop app. Objects and symbols
// only: no people, no hands, no brands' logos (the B-roll taste's rules).
//
//   node crates/denkocut-motion/icons/build.mjs

import { readFileSync, writeFileSync, readdirSync, copyFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const root = join(here, "..", "..", "..");
const pnpm = join(root, "node_modules", ".pnpm");
const pkg = readdirSync(pnpm).find((d) => d.startsWith("@phosphor-icons+react@"));
if (!pkg) throw new Error("@phosphor-icons/react isn't installed: run pnpm install");
const base = join(pnpm, pkg, "node_modules", "@phosphor-icons", "react");
const defs = join(base, "dist", "defs");

// [name, Phosphor icon], grouped as the agent guide lists them.
const ICONS = [
  // Devices and software
  ["laptop", "Laptop"], ["desktop", "Desktop"], ["phone", "DeviceMobile"], ["tablet", "DeviceTablet"],
  ["server", "HardDrives"], ["database", "Database"], ["cloud", "Cloud"], ["code", "Code"],
  ["terminal", "TerminalWindow"], ["browser", "Browser"], ["app", "AppWindow"], ["chip", "Cpu"],
  ["wifi", "WifiHigh"], ["plug", "Plug"], ["api", "PlugsConnected"], ["bug", "Bug"], ["gear", "Gear"],
  ["robot", "Robot"], ["ai", "Sparkle"],
  // Files and media
  ["document", "FileText"], ["folder", "Folder"], ["image", "Image"], ["video", "VideoCamera"],
  ["film", "FilmStrip"], ["microphone", "Microphone"], ["music", "MusicNotes"], ["camera", "Camera"],
  ["play", "Play"], ["text", "TextAa"], ["pencil", "PencilSimple"], ["scissors", "Scissors"],
  ["captions", "ClosedCaptioning"], ["upload", "UploadSimple"], ["download", "DownloadSimple"],
  ["export", "Export"], ["link", "LinkSimple"], ["share", "ShareNetwork"],
  // Talking and time
  ["mail", "Envelope"], ["chat", "ChatCircle"], ["bell", "Bell"], ["megaphone", "Megaphone"],
  ["calendar", "CalendarBlank"], ["clock", "Clock"], ["timer", "Timer"], ["hourglass", "Hourglass"],
  // Money and business
  ["money", "CurrencyDollar"], ["coins", "Coins"], ["wallet", "Wallet"], ["card", "CreditCard"],
  ["cart", "ShoppingCart"], ["bag", "ShoppingBag"], ["receipt", "Receipt"], ["bank", "Bank"],
  ["store", "Storefront"], ["briefcase", "Briefcase"], ["growth", "TrendUp"], ["decline", "TrendDown"],
  ["bar-chart", "ChartBar"], ["pie-chart", "ChartPie"], ["target", "Target"], ["trophy", "Trophy"],
  ["rocket", "Rocket"], ["flag", "Flag"], ["tag", "Tag"], ["gift", "Gift"],
  // Results and safety
  ["check", "CheckCircle"], ["cross", "XCircle"], ["warning", "Warning"], ["info", "Info"],
  ["question", "Question"], ["lock", "Lock"], ["unlock", "LockOpen"], ["shield", "ShieldCheck"],
  ["key", "Key"], ["eye", "Eye"], ["star", "Star"], ["heart", "Heart"], ["fire", "Fire"],
  ["lightning", "Lightning"], ["idea", "Lightbulb"], ["search", "MagnifyingGlass"], ["filter", "Funnel"],
  ["checklist", "ListChecks"], ["puzzle", "PuzzlePiece"],
  // Things and places
  ["stack", "Stack"], ["cube", "Cube"], ["package", "Package"], ["truck", "Truck"], ["globe", "Globe"],
  ["map", "MapTrifold"], ["pin", "MapPin"], ["house", "House"], ["office", "Buildings"],
  ["book", "BookOpen"], ["school", "GraduationCap"], ["wrench", "Wrench"], ["hammer", "Hammer"],
  ["palette", "Palette"], ["brush", "PaintBrush"], ["sun", "Sun"], ["moon", "Moon"], ["leaf", "Leaf"],
  ["battery", "BatteryHigh"], ["gauge", "Gauge"],
  // Flow and structure
  ["loop", "ArrowsClockwise"], ["split", "ArrowsSplit"], ["branch", "GitBranch"], ["network", "Graph"],
  ["tree", "TreeStructure"], ["flow", "FlowArrow"], ["infinity", "Infinity"],
];

function weight(source, name) {
  const start = source.indexOf(`"${name}",`);
  if (start < 0) return null;
  const end = source.indexOf("\n  ]", start);
  const chunk = source.slice(start, end);
  const tint = [];
  const outline = [];
  const element = /createElement\(\s*"(\w+)",\s*\{([^}]*)\}/g;
  for (const m of chunk.matchAll(element)) {
    if (m[1] !== "path") throw new Error(`${name}: a <${m[1]}> element, not a path`);
    const d = /d: "([^"]+)"/.exec(m[2])?.[1];
    if (!d) throw new Error(`${name}: a path without data`);
    (/opacity:/.test(m[2]) ? tint : outline).push(d);
  }
  return { tint: tint.join(" "), outline: outline.join(" ") };
}

const rows = ICONS.map(([name, phosphor]) => {
  const source = readFileSync(join(defs, `${phosphor}.es.js`), "utf8");
  const regular = weight(source, "regular");
  const duotone = weight(source, "duotone");
  if (!regular?.outline || !duotone?.tint) throw new Error(`${phosphor}: no regular outline or duotone tint`);
  return `    Icon {\n        name: "${name}",\n        tint: "${duotone.tint}",\n        outline: "${regular.outline}",\n    },`;
});

const out = `// SPDX-License-Identifier: AGPL-3.0-only AND MIT
//! The icons graphics draw: objects and symbols, never people. Written by
//! \`icons/build.mjs\`; don't edit by hand. The path data is from Phosphor
//! Icons (MIT, Copyright (c) 2020 Phosphor Icons; licence in
//! \`icons/LICENSE-phosphor.txt\`): each icon's regular outline and its duotone
//! tint, as SVG path data on a 256-unit square.

pub(crate) struct Icon {
    pub name: &'static str,
    /// The shape filled softly behind the outline.
    pub tint: &'static str,
    pub outline: &'static str,
}

pub(crate) const ICONS: &[Icon] = &[
${rows.join("\n")}
];
`;
writeFileSync(join(here, "..", "src", "icons.rs"), out);
copyFileSync(join(base, "LICENSE"), join(here, "LICENSE-phosphor.txt"));
console.log(`${ICONS.length} icons written`);

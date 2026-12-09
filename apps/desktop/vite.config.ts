// SPDX-License-Identifier: AGPL-3.0-only
import { execFile } from "node:child_process";
import { createReadStream, existsSync, readdirSync, statSync } from "node:fs";
import { resolve } from "node:path";
import { defineConfig, type Connect, type Plugin } from "vite";
import react from "@vitejs/plugin-react";
import { fromThisPage as fromThisPageHeaders } from "./src/dev/devRoutes";

const PORT = 1420;
const fromThisPage = (req: Connect.IncomingMessage): boolean => fromThisPageHeaders(req.headers, PORT);

function byteRange(header: string | undefined, size: number): { start: number; end: number } | "invalid" | null {
  const match = /^bytes=(\d*)-(\d*)$/.exec(header?.trim() ?? "");
  if (!match || (!match[1] && !match[2])) {
    return null;
  }
  if (!match[1]) {
    const suffix = Number(match[2]);
    return suffix > 0 && size > 0 ? { start: Math.max(0, size - suffix), end: size - 1 } : "invalid";
  }
  const start = Number(match[1]);
  const end = match[2] ? Math.min(Number(match[2]), size - 1) : size - 1;
  return start >= size || start > end ? "invalid" : { start, end };
}

/** Dev only (`?engine=live`): it only exists while `vite` serves on localhost. */
function liveEngine(): Plugin {
  const exe = resolve(__dirname, "../../target/debug", process.platform === "win32" ? "denkocut.exe" : "denkocut");
  return {
    name: "denkocut-live-engine",
    apply: "serve",
    configureServer(server) {
      const TYPES: Record<string, string> = { mp4: "video/mp4", mov: "video/quicktime", m4v: "video/mp4", webm: "video/webm", mkv: "video/x-matroska", wav: "audio/wav", mp3: "audio/mpeg", m4a: "audio/mp4", aac: "audio/aac", flac: "audio/flac", ogg: "audio/ogg", opus: "audio/ogg", png: "image/png", jpg: "image/jpeg", jpeg: "image/jpeg", webp: "image/webp", cube: "text/plain" };
      server.middlewares.use("/__media", (req, res) => {
        if (!fromThisPage(req)) {
          res.statusCode = 403;
          res.end();
          return;
        }
        const path = new URL(req.url ?? "", "http://localhost").searchParams.get("path") ?? "";
        if (!path || !existsSync(path) || !statSync(path).isFile()) {
          res.statusCode = 404;
          res.end();
          return;
        }
        const size = statSync(path).size;
        const ext = path.split(".").pop()?.toLowerCase() ?? "";
        res.setHeader("content-type", TYPES[ext] ?? "application/octet-stream");
        res.setHeader("accept-ranges", "bytes");
        const range = byteRange(req.headers.range, size);
        if (range === "invalid") {
          res.statusCode = 416;
          res.setHeader("content-range", `bytes */${size}`);
          res.end();
        } else if (range) {
          const { start, end } = range;
          res.statusCode = 206;
          res.setHeader("content-range", `bytes ${start}-${end}/${size}`);
          res.setHeader("content-length", String(end - start + 1));
          createReadStream(path, { start, end }).pipe(res);
        } else {
          res.setHeader("content-length", String(size));
          createReadStream(path).pipe(res);
        }
      });
      // The same fingerprint as the desktop's project_stamp, so the preview
      // notices changes made from the CLI or MCP.
      server.middlewares.use("/__stamp", (req, res) => {
        const project = new URL(req.url ?? "", "http://localhost").searchParams.get("project");
        if (req.method !== "GET" || !project || !fromThisPage(req)) {
          res.statusCode = 403;
          res.end();
          return;
        }
        const dir = resolve(project, ".denkocut");
        const index = resolve(dir, "index");
        const paths = [resolve(dir, "project.json"), resolve(dir, "history.jsonl")];
        try {
          paths.push(...readdirSync(index).sort().map((name) => resolve(index, name)));
        } catch {
          // No index yet.
        }
        const stamp = paths
          .filter((path) => existsSync(path))
          .map((path) => {
            const info = statSync(path);
            return `${path}:${info.size}:${Math.round(info.mtimeMs)}`;
          })
          .join("|");
        res.setHeader("content-type", "text/plain");
        res.end(stamp);
      });
      server.middlewares.use("/__engine", (req, res) => {
        // A cross-site form can't send this content type, and fromThisPage
        // turns away scripts on other sites.
        const json = (req.headers["content-type"] ?? "").split(";")[0].trim().toLowerCase() === "application/json";
        if (req.method !== "POST" || !json || !fromThisPage(req)) {
          res.statusCode = 403;
          res.setHeader("content-type", "application/json");
          res.end(JSON.stringify({ ok: false, error: "Only the preview page can run engine commands." }));
          req.resume();
          return;
        }
        let body = "";
        req.on("data", (chunk: Buffer) => (body += chunk.toString()));
        req.on("end", () => {
          const send = (value: unknown) => {
            res.setHeader("content-type", "application/json");
            res.end(JSON.stringify(value));
          };
          if (!existsSync(exe)) {
            send({ ok: false, error: `Build the CLI first: cargo build -p denkocut-cli (${exe} is missing).` });
            return;
          }
          try {
            const call = JSON.parse(body) as { name: string; args: Record<string, unknown>; author?: string; autoApply?: string };
            const autoApply = call.autoApply === "small" || call.autoApply === "all" ? ["--auto-apply", call.autoApply] : [];
            execFile(
              exe,
              ["--as", call.author ?? "human", ...autoApply, "--json", "call", call.name, "--input", JSON.stringify(call.args ?? {})],
              { maxBuffer: 64 * 1024 * 1024, windowsHide: true },
              (_error, stdout) => {
                try {
                  send(JSON.parse(stdout));
                } catch {
                  send({ ok: false, error: `The engine printed no result for ${call.name}.` });
                }
              },
            );
          } catch {
            send({ ok: false, error: "Bad request." });
          }
        });
      });
    },
  };
}

// Tauri expects a fixed port and no screen clearing.
export default defineConfig({
  plugins: [react(), liveEngine()],
  clearScreen: false,
  server: { port: PORT, strictPort: true },
  build: { target: "es2021" },
});

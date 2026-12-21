#!/usr/bin/env node
// Puts the programs and small models the app ships with in src-tauri/bundled/,
// with the Tauri config a release build merges in:
//   node scripts/bundle-tools.mjs [--target <rust target triple>]
// Every download is pinned and checked against its SHA-256.

import { createHash } from "node:crypto";
import { execFileSync } from "node:child_process";
import { copyFileSync, createReadStream, existsSync, mkdirSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const desktop = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const repo = resolve(desktop, "../..");
const cache = join(repo, "target", "bundle-tools-cache");
const out = join(desktop, "src-tauri", "bundled");

const FFMPEG_WINDOWS = {
  url: "https://github.com/GyanD/codexffmpeg/releases/download/9.1/ffmpeg-9.1-essentials_build.zip",
  sha256: "b9bbbb3acece000cbeec994f856649354e52c773807841e78908374b24d658fd",
};
const FFMPEG_MACOS = {
  "aarch64-apple-darwin": {
    folder: "https://ffmpeg.martin-riedl.de/download/macos/arm64/1795207104_9.1",
    ffmpeg: "1f66e9a690a7f1c9e60b012379f8869c11818d1797f45b21dbb2f2564ba61ae1",
    ffprobe: "6ef2df5f575042923a28537ab37adf936f28bf3e7b85de23a1447ed447ec1dbd",
  },
  "x86_64-apple-darwin": {
    folder: "https://ffmpeg.martin-riedl.de/download/macos/amd64/1795212433_9.1",
    ffmpeg: "35b3d82cccc2c1d644d49d15f5e57eb913a08ef68f798042c90eecec62c51f1e",
    ffprobe: "41ca7b7cba7992e33f1da3f1bf54db8ec103a4d387b1bfac3162062e8b1074ad",
  },
};
// whisper.cpp v1.9.5: the Windows build from its release, the macOS one built from its source.
const WHISPER_WINDOWS = {
  url: "https://github.com/ggml-org/whisper.cpp/releases/download/b5454/whisper-blas-bin-x64.zip",
  sha256: "b1158bd10edf92c9799149a6fc5d3e58da3f495241d6fb3423088130e88ffbf3",
};
const WHISPER_SOURCE = {
  url: "https://github.com/ggml-org/whisper.cpp/archive/refs/tags/v1.9.5.tar.gz",
  sha256: "ff1a9053feb509ff9d7729703355541ae9690073a6b1c40eb692c962e0dc1720",
  folder: "whisper.cpp-1.9.5",
};
const MODELS = [
  {
    to: "ggml-silero-v5.1.2.bin",
    url: "https://huggingface.co/ggml-org/whisper-vad/resolve/9ffd54a1e1ee413ddf265af9913beaf518d1639b/ggml-silero-v5.1.2.bin",
    sha256: "29940d98d42b91fbd05ce489f3ecf7c72f0a42f027e4875919a28fb4c04ea2cf",
  },
  {
    to: "face_detection_yunet_2023mar.onnx",
    url: "https://huggingface.co/opencv/face_detection_yunet/resolve/3cc26e7f1014a5ee5d74a42acee58bafc9d0a310/face_detection_yunet_2023mar.onnx",
    sha256: "8f2383e4dd3cfbb4553ea8718107fc0423210dc964f9f4280604804ed2552fa4",
  },
  {
    to: "selfie-segmentation/model.onnx",
    url: "https://huggingface.co/onnx-community/mediapipe_selfie_segmentation/resolve/be49485c8e027524be38591817fc5cd31bd9d00e/onnx/model.onnx",
    sha256: "3241ac4ad8aa35bdaf33946776db29f7c283a413aa0b0dacb9483594b4531aad",
  },
];
const TARGETS = ["x86_64-pc-windows-msvc", "aarch64-apple-darwin", "x86_64-apple-darwin"];

function hostTarget() {
  if (process.platform === "win32" && process.arch === "x64") return "x86_64-pc-windows-msvc";
  if (process.platform === "darwin") return process.arch === "arm64" ? "aarch64-apple-darwin" : "x86_64-apple-darwin";
  throw new Error(`No bundled tools for ${process.platform} ${process.arch}.`);
}

function targetArg() {
  const i = process.argv.indexOf("--target");
  const target = i > 0 ? process.argv[i + 1] : process.env.TAURI_ENV_TARGET_TRIPLE || hostTarget();
  if (!TARGETS.includes(target)) throw new Error(`Unsupported target ${target}: use one of ${TARGETS.join(", ")}.`);
  return target;
}

async function sha256Of(file) {
  const hash = createHash("sha256");
  for await (const chunk of createReadStream(file)) hash.update(chunk);
  return hash.digest("hex");
}

async function download(url, sha256, name) {
  const file = join(cache, name);
  if (existsSync(file) && (await sha256Of(file)) === sha256) return file;
  console.log(`Downloading ${url}`);
  const response = await fetch(url);
  if (!response.ok) throw new Error(`${url} answered ${response.status}.`);
  writeFileSync(file, Buffer.from(await response.arrayBuffer()));
  const got = await sha256Of(file);
  if (got !== sha256) {
    rmSync(file);
    throw new Error(`${url} has SHA-256 ${got}, not the pinned ${sha256}.`);
  }
  return file;
}

// bsdtar reads zip files too. On Windows, Git's GNU tar may come first on PATH and reads "D:" as a host.
const TAR = process.platform === "win32" ? join(process.env.SystemRoot ?? "C:\\Windows", "System32", "tar.exe") : "tar";

function extract(archive, into) {
  rmSync(into, { recursive: true, force: true });
  mkdirSync(into, { recursive: true });
  execFileSync(TAR, ["-xf", archive, "-C", into], { stdio: "inherit" });
  return into;
}

function run(program, args, cwd = repo) {
  execFileSync(program, args, { cwd, stdio: "inherit" });
}

function sidecar(from, name, target) {
  const exe = target.includes("windows") ? ".exe" : "";
  copyFileSync(from, join(out, "bin", `${name}-${target}${exe}`));
}

async function windowsTools(target) {
  const ffmpeg = extract(await download(FFMPEG_WINDOWS.url, FFMPEG_WINDOWS.sha256, "ffmpeg-9.1-windows.zip"), join(cache, "ffmpeg-windows"));
  const ffmpegBin = join(ffmpeg, "ffmpeg-9.1-essentials_build", "bin");
  sidecar(join(ffmpegBin, "ffmpeg.exe"), "ffmpeg", target);
  sidecar(join(ffmpegBin, "ffprobe.exe"), "ffprobe", target);

  const whisper = join(extract(await download(WHISPER_WINDOWS.url, WHISPER_WINDOWS.sha256, "whisper-1.9.5-windows.zip"), join(cache, "whisper-windows")), "Release");
  sidecar(join(whisper, "whisper-cli.exe"), "whisper-cli", target);
  sidecar(join(whisper, "whisper-vad-speech-segments.exe"), "whisper-vad-speech-segments", target);
  // The programs load these from their own folder, which is the app's.
  mkdirSync(join(out, "libs"));
  for (const dll of readdirSync(whisper).filter((f) => /^(whisper|ggml.*|libopenblas)\.dll$/.test(f))) {
    copyFileSync(join(whisper, dll), join(out, "libs", dll));
  }
}

async function macosTools(target) {
  const pinned = FFMPEG_MACOS[target];
  for (const name of ["ffmpeg", "ffprobe"]) {
    const zip = await download(`${pinned.folder}/${name}.zip`, pinned[name], `${name}-9.1-${target}.zip`);
    sidecar(join(extract(zip, join(cache, `${name}-${target}`)), name), name, target);
  }

  const source = join(extract(await download(WHISPER_SOURCE.url, WHISPER_SOURCE.sha256, "whisper-1.9.5-source.tar.gz"), join(cache, `whisper-${target}`)), WHISPER_SOURCE.folder);
  const arch = target.startsWith("aarch64") ? "arm64" : "x86_64";
  // Static, with Metal's shaders inside, so each program is one file that runs on any Mac of its kind.
  run("cmake", ["-B", "build", "-DCMAKE_BUILD_TYPE=Release", "-DBUILD_SHARED_LIBS=OFF", "-DGGML_NATIVE=OFF", "-DGGML_METAL_EMBED_LIBRARY=ON", "-DWHISPER_BUILD_TESTS=OFF", `-DCMAKE_OSX_ARCHITECTURES=${arch}`, "-DCMAKE_OSX_DEPLOYMENT_TARGET=12.0"], source);
  run("cmake", ["--build", "build", "--config", "Release", "-j", "--target", "whisper-cli", "whisper-vad-speech-segments"], source);
  for (const name of ["whisper-cli", "whisper-vad-speech-segments"]) sidecar(join(source, "build", "bin", name), name, target);
}

const target = targetArg();
mkdirSync(cache, { recursive: true });
rmSync(out, { recursive: true, force: true });
mkdirSync(join(out, "bin"), { recursive: true });

if (target.includes("windows")) await windowsTools(target);
else await macosTools(target);

run("cargo", ["build", "--release", "-p", "denkocut-cli", "--target", target]);
sidecar(join(repo, "target", target, "release", target.includes("windows") ? "denkocut.exe" : "denkocut"), "denkocut", target);

for (const model of MODELS) {
  const to = join(out, "models", model.to);
  mkdirSync(dirname(to), { recursive: true });
  copyFileSync(await download(model.url, model.sha256, model.to.replace("/", "-")), to);
}

const licenses = join(out, "licenses");
mkdirSync(licenses);
for (const file of readdirSync(join(desktop, "licenses"))) copyFileSync(join(desktop, "licenses", file), join(licenses, file));
for (const [from, name] of [
  ["LICENSE", "DenkoCut-AGPL-3.0.txt"],
  ["crates/denkocut-motion/fonts/OFL-Geist.txt", "OFL-Geist.txt"],
  ["crates/denkocut-motion/fonts/OFL-InstrumentSerif.txt", "OFL-InstrumentSerif.txt"],
  ["crates/denkocut-motion/fonts/OFL-Oswald.txt", "OFL-Oswald.txt"],
  ["crates/denkocut-motion/icons/LICENSE-phosphor.txt", "LICENSE-phosphor.txt"],
  ["apps/desktop/src/ui/LICENSE-lobe-icons.txt", "LICENSE-lobe-icons.txt"],
]) {
  copyFileSync(join(repo, from), join(licenses, name));
}

const resources = { "bundled/models/": "models/", "bundled/licenses/": "licenses/" };
if (existsSync(join(out, "libs"))) resources["bundled/libs/*"] = "./";
const config = {
  bundle: {
    externalBin: ["denkocut", "ffmpeg", "ffprobe", "whisper-cli", "whisper-vad-speech-segments"].map((name) => `bundled/bin/${name}`),
    resources,
  },
};
writeFileSync(join(out, "tauri.bundled.json"), `${JSON.stringify(config, null, 2)}\n`);
console.log(`Bundled tools for ${target} are in ${out}`);

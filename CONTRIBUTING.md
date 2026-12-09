# Contributing to DenkoCut

Thanks for helping. You can:

- [report a bug](https://github.com/denkocut/denkocut/issues/new) with the steps to reproduce it and the output of `denkocut doctor`;
- suggest a feature in an issue, saying the video you were trying to make;
- open a pull request. For anything bigger than a small fix, open an issue first so we agree on the approach before you write it.

The rules the code follows are in [AGENTS.md](AGENTS.md), written for people and coding agents alike. The words for the parts of an edit (clip, piece, placed item, proposal) are in [GLOSSARY.md](GLOSSARY.md).

By submitting a contribution, you license it under Apache-2.0. There's nothing to sign.

## Set up

| | Windows | macOS |
|---|---|---|
| Build tools | [Microsoft C++ Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) ("Desktop development with C++") | `xcode-select --install` |
| Rust | Stable, from [rustup](https://rustup.rs/) | Stable, from [rustup](https://rustup.rs/) |
| Node.js and pnpm | Node.js 22+, then `corepack enable` for pnpm 10 | Same |
| FFmpeg 7 or later | `winget install Gyan.FFmpeg` | `brew install ffmpeg` |
| whisper.cpp | See below | `brew install whisper-cpp` |

The desktop app also needs [Tauri's prerequisites](https://v2.tauri.app/start/prerequisites/). The CLI needs only Rust and the build tools.

**whisper.cpp on Windows:** from [whisper.cpp's releases](https://github.com/ggml-org/whisper.cpp/releases), take `whisper-bin-x64.zip` (or `whisper-blas-bin-x64.zip`, faster on most CPUs, or a CUDA build for an NVIDIA card) from a numbered pre-release such as `b5907`. Unzip it into `tools/whisper/`, so you get `tools/whisper/Release/whisper-cli.exe`.

Then build and fetch a speech model:

```sh
pnpm install
cargo build                                              # CLI at target/debug/denkocut
cargo run -p denkocut-cli -- transcription --download whisper
cargo run -p denkocut-cli -- doctor                      # what's found and what's missing
pnpm desktop                                             # the desktop app
```

### Optional models

Each is found under `models/`, or from the environment variable shown. `denkocut doctor` reports them.

| For | Model | Where |
|---|---|---|
| Parakeet transcription | `transcription --download parakeet-v2` or `parakeet-v3`, plus sherpa-onnx's `sherpa-onnx-offline` from [its releases](https://github.com/k2-fsa/sherpa-onnx/releases) | `tools/sherpa-onnx/`, `DENKOCUT_SHERPA` |
| Faces (vertical framing, keeping graphics off the face) | OpenCV Zoo's YuNet | `models/face_detection_yunet_2023mar.onnx`, `DENKOCUT_FACE_MODEL` |
| Finding footage by what's in it | An 8-bit ONNX export of CLIP ViT-B/32, downloaded by the first `find` search | `models/clip-vit-b32/`, `DENKOCUT_FIND_MODEL` |
| Graphics behind the speaker | MediaPipe selfie segmentation | `models/selfie-segmentation/model.onnx`, `DENKOCUT_CUTOUT_MODEL` |
| Reference videos from links | yt-dlp and Deno | `denkocut reference --action setup` |

Programs are looked for in an environment variable (`DENKOCUT_FFMPEG`, `DENKOCUT_WHISPER` and so on), then beside the running program, then in the repository's `tools/` folder, then on your PATH.

### Working on the interface

With `pnpm --filter desktop dev` running, http://localhost:1420 shows the app in a normal browser, answered by a recorded copy of the test project. Every panel can be clicked through without the desktop window.

## Before you open a pull request

```sh
pnpm check
```

It runs everything CI runs, stopping at the first failure: TypeScript's type check, ESLint and Vitest, then `cargo fmt --check`, clippy with warnings as errors, and `cargo test --workspace`. The Rust tests generate media with FFmpeg, so FFmpeg must be on your PATH.

If you changed rendering, export, the checks or captions, also run the end-to-end golden test. It needs FFmpeg, whisper and a whisper model:

```sh
powershell -File tests/golden/run.ps1    # Windows
pwsh tests/golden/run.ps1                # macOS
```

Keep footage for manual testing in the git-ignored `samples/` folder. Never commit footage, keys or `.env` files.

## Pull requests

- One change per pull request, with a test at its public seam: a command's `--json` output, the edit rules, the player's timing. A bug fix comes with a test that fails without it.
- Say what changed and why, and how you tested it. Add screenshots for interface changes.
- Name any new dependency, its licence and why it's needed. Which licences are allowed is in [AGENTS.md](AGENTS.md#dependencies-and-licences).
- Update the agent guide, the format spec or the README when your change affects them.

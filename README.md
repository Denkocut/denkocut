<p align="center">
  <img alt="DenkoCut" src="https://raw.githubusercontent.com/denkocut/denkocut/main/.github/assets/logo-for-light.png#gh-light-mode-only" width="300">
  <img alt="DenkoCut" src="https://raw.githubusercontent.com/denkocut/denkocut/main/.github/assets/logo-for-dark.png#gh-dark-mode-only" width="300">
  &nbsp;
  <img alt="" src=".github/assets/wolf-wave.svg" width="104">
</p>

<p align="center">
  <strong>A free, open-source, local-first video editor for talking-head videos, podcasts and tutorials.</strong><br>
  Tell the AI what you want or edit the transcript yourself. Every edit is listed with its reason and you can undo any single one. A full timeline, colour and sound tools are there when you want them.
</p>

<p align="center">
  <a href="https://denkocut.com">Website</a>
  ·
  <a href="https://github.com/denkocut/denkocut/releases">Download</a>
  ·
  <a href="plugins/denkocut/skills/denkocut/SKILL.md">Agent guide</a>
</p>

<p align="center">
  <a href="LICENSE"><img alt="License: AGPL-3.0" src="https://img.shields.io/badge/license-AGPL--3.0-blue"></a>
  <img alt="Windows and macOS" src="https://img.shields.io/badge/platform-Windows%20%7C%20macOS-lightgrey">
  <a href="https://discord.gg/bJdeXQUuKJ"><img alt="Join the Discord" src="https://img.shields.io/badge/discord-join-5865F2?logo=discord&logoColor=white"></a>
</p>

<p align="center"><strong>Edit with your favourite AI agent or model</strong></p>
<p align="center">
  <a href="plugins/denkocut" title="Claude Code"><img alt="Claude Code" src=".github/agents/claude-code.svg" width="36"></a>
  <a href="#use-it-from-an-agent" title="Codex"><img alt="Codex" src=".github/agents/codex.svg" width="36"></a>
  <a href="#use-it-from-an-agent" title="OpenClaw"><img alt="OpenClaw" src=".github/agents/openclaw.svg" width="36"></a>
  <a href="#use-it-from-an-agent" title="Hermes Agent"><img alt="Hermes Agent" src=".github/agents/hermes-agent.svg" width="36"></a>
  <a href="#use-it-from-an-agent" title="Any MCP client"><img alt="Any MCP client" src=".github/agents/mcp.svg" width="36"></a>
  <a href="#use-it-from-an-agent" title="Claude, with your API key"><img alt="Claude" src=".github/agents/claude.svg" width="36"></a>
  <a href="#use-it-from-an-agent" title="OpenRouter"><img alt="OpenRouter" src=".github/agents/openrouter.svg" width="36"></a>
  <a href="#use-it-from-an-agent" title="Ollama, on your computer"><img alt="Ollama" src=".github/agents/ollama.svg" width="36"></a>
  <a href="#use-it-from-an-agent" title="LM Studio, on your computer"><img alt="LM Studio" src=".github/agents/lm-studio.svg" width="36"></a>
</p>

<img alt="The DenkoCut editor on a talking-head take: the transcript with cut words marked, the speaker cut out in front of a designed set with the $97,000 figure from his speech and captions, the agent's reply to a brief, and the timeline." src=".github/assets/hero.webp">

<br>

<a href="https://denkocut.com">DenkoCut</a> turns a folder of talking-head takes into a finished, captioned video. Say what you want in the chat or edit the transcript, and the agent makes each change with a reason you can undo. Claude Code, Codex and other agents drive the same engine through a CLI and an MCP server.

## Why DenkoCut

<img align="right" width="150" alt="" src=".github/assets/wolf.svg">

- **Cut the words, cut the video.** The transcript is the timeline.
- **Every change has a reason and an undo.** Nothing is ever lost.
- **It reads the footage first:** word timings, pauses, filler words, repeated takes.
- **Checked before you see it:** cut points, caption timing, loudness, black frames.
- **One engine for people and agents:** the app, the CLI and MCP.
- **Local by default.** No uploads, no telemetry.
- **Plain JSON projects** you can diff and script.

## See it at work

**B-roll drawn for what you say.** The agent draws diagrams, code, product shots, titles and logos in your colours, timed to your words. Every graphic is text and shapes, so you can change a word or a colour and keep the rest.

<img alt="Five clips playing: a man at his desk talking about starting projects with AI, with a curve that drops from Excited to Bored and a desktop filling with folders drawn for his words, a tilted app screenshot, highlighted code, a diagram and the DenkoCut logo." src=".github/assets/broll-reel.webp">

<sub>Talk: [Rafael Negron](https://www.youtube.com/watch?v=KtiBuABUx54) (CC BY), cut and given its B-roll in DenkoCut.</sub>

**Every change has a reason.** The agent's edits land in Changes, each with the words it took out, why, and an Undo.

<img alt="The Changes panel with a false start open: the struck words, the agent's reason and Undo, beside a coding screencast and the agent's summary." src=".github/assets/changes.webp">

**B-roll on the right words.** Screen recordings and graphics go on the track above, timed to what you say. A title can be built round you, with you cut out in front of it.

<img alt="A designed opening title: the headline with its key words highlighted, an illustrated video player, and the speaker cut out in front with a white outline, beside the B-roll panel and the agent's reply." src=".github/assets/broll.webp">

**Colour from the scopes.** The agent grades from measurements of the face and the frame, and the scopes show what changed.

<img alt="The Color panel with exposure, contrast and temperature set, the scopes showing skin tone against the skin line, and the agent's activity." src=".github/assets/color.webp">

**Vertical, with captions people read on mute.** 9:16 follows the face; captions sit under it with the spoken word picked out.

<img alt="A 9:16 preview with upper-case captions under the speaker's face, the spoken word in yellow, and the caption settings beside it." src=".github/assets/vertical.webp">

## What it does

| Area | What you get |
|---|---|
| **Clean-up** | Pauses, filler words, repeated takes and silent clips in one pass |
| **Transcripts** | Local Whisper or Parakeet, timed to the word |
| **Timeline** | B-roll, music, J and L cuts, punch-ins, speed, transitions, keyframes |
| **Graphics** | Titles, lower thirds, stats, quotes, charts, diagrams, code, product shots and logos that keep clear of the speaker's face |
| **Captions** | Burned in or SRT, five styles |
| **Colour** | Looks, wheels, curves, HSL, LUTs, take matching, scopes |
| **Sound** | Voice clean-up, levels, room tone, loudness for social |
| **Export** | 16:9, 9:16, square, 4K, ProRes, MP3, WAV; vertical follows the face |

## Install

**Windows**: the app and the CLI, in PowerShell:

```powershell
irm https://denkocut.com/install.ps1 | iex
```

**macOS**: download the `.dmg` from [the latest release](https://github.com/denkocut/denkocut/releases/latest).

## Build from source

Needs Rust, Node.js 22+, pnpm, FFmpeg and whisper.cpp ([setup](CONTRIBUTING.md#set-up)).

```sh
pnpm install
cargo build                                  # CLI at target/debug/denkocut
cargo run -p denkocut-cli -- transcription --download whisper
pnpm desktop
```

## Use it from an agent

Agents with a shell use the CLI; `denkocut --help` is their guide.

```sh
denkocut analyze ./clips
denkocut transcript ./clips
denkocut cut ./clips --words m1.w10..m1.w15 --reason "off-topic"
denkocut export ./clips --target 9x16
```

Or connect over MCP:

```sh
claude mcp add denkocut -- denkocut mcp                    # Claude Code
codex mcp add denkocut -- denkocut mcp                     # Codex
openclaw mcp add denkocut --command denkocut --arg mcp     # OpenClaw
hermes mcp add denkocut --command denkocut --args mcp      # Hermes Agent
```

Other MCP clients run `denkocut mcp`. The [Claude Code plugin](plugins/denkocut) adds editing skills. In the app, the built-in agent runs on Claude, OpenRouter, Ollama, LM Studio or llama.cpp.

## Repository

| Path | What's there |
|---|---|
| [`crates/denkocut-engine`](crates/denkocut-engine) | Project format, history, analysis, rendering, checks, commands |
| [`crates/denkocut-motion`](crates/denkocut-motion) | Graphics renderer |
| [`crates/denkocut-cli`](crates/denkocut-cli) | CLI and MCP server |
| [`apps/desktop`](apps/desktop) | Desktop app (Tauri, React) |
| [`spec`](spec) | Project format spec |
| [`plugins/denkocut`](plugins/denkocut) | Agent guide and skills |

## Cloud

Everything on your computer is free. Paid plans add hosted AI, review links and sharing. Nothing here needs an account.

## Join the Discord

Ask questions, share what you made and tell what to build next: [discord.gg/bJdeXQUuKJ](https://discord.gg/bJdeXQUuKJ).

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). Coding agents start at [AGENTS.md](AGENTS.md).

## License

[AGPL-3.0](LICENSE), except `spec/` and `plugins/` (Apache-2.0). Contributions are accepted under Apache-2.0.

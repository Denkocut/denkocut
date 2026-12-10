# AGENTS.md

DenkoCut is an AI video editor for videos where a real person does the talking. A Rust engine holds the edit; the `denkocut` CLI, its MCP server and the Tauri desktop app all drive that one engine. [README.md](README.md) maps the repository; [GLOSSARY.md](GLOSSARY.md) defines the words for an edit (clip, piece, placed item, moment, proposal). Use those words in docs, interface text and comments; JSON field names stay as they are.

## Done means `pnpm check` passes

`pnpm check` is the gate for every change: `tsc`, ESLint with no warnings, Vitest, then `cargo fmt --check`, clippy with `-D warnings` and `cargo test --workspace` (which needs FFmpeg on PATH). A change is done when it passes, and when:

- **a bug fix** comes with a test that fails without the fix;
- **new behaviour** comes with a test at its public seam: an engine command through its `--json` output, the rules in `edit.rs` and `layout.rs`, app logic in a `model.ts` or store through Vitest. Snapshots and coverage numbers aren't the goal;
- **rendering, export, checks or captions** also pass the golden test (`tests/golden/run.ps1`);
- **engine Rust** also compiles for the other platform: `cargo check --target aarch64-apple-darwin -p denkocut-engine -p denkocut-cli` from Windows.

Fix the code to pass a check. Lints, `tsconfig` flags and tests stay as strict as they are; a rule changes only in `eslint.config.js`, `Cargo.toml` or `clippy.toml`, with the reason beside it. A suppression carries its reason on the same line or the one above: `// eslint-disable-next-line <rule> -- <why>`, `#[allow(<lint>)] // <why>`.

## Principles the code keeps

- **One engine.** The interface calls the same commands agents call. No feature exists only in the UI.
- **Nothing is lost.** `history.jsonl` is append-only; every change is a proposal that can be applied, rejected or undone.
- **Analyze copies, render originals.** Footage is referenced by path, never copied, changed or uploaded unless the person asks.
- **Local by default.** Footage, faces and voices are processed on the computer. No telemetry.
- **Checked before done.** Exports run the quality checks before they're reported as finished.
- **Plain format.** A project is documented JSON in `<folder>/.denkocut/`. [`spec/README.md`](spec/README.md) is its source of truth; change it in the same change as the code.

## Comments

Code is written bare. A comment carries only what the code can't: why a non-obvious approach was chosen, an outside tool's quirk being worked around, an invariant or ordering the code doesn't show, units the names don't give, or why a security check exists. One line where possible.

The deletion test: delete the comment and reread the code as a newcomer. If nothing is lost, it stays deleted. What a change did belongs in the pull request, not the code. Always kept: licence headers, a suppression's reason, and the `///` docs on types deriving `JsonSchema` or clap, which are the contract agents read. A doc comment stays directly on the item it describes.

## Rust

- Keep it boring: owned data and `.clone()` over clever lifetimes; no `unsafe`; async only where a library needs it. The engine and the MCP server (`crates/denkocut-cli/src/mcp.rs`, a plain stdio loop) are synchronous.
- Errors: `thiserror` in libraries, `anyhow` in binaries. `unwrap()`, `expect()`, `panic!` and `todo!` are denied outside tests; return an error instead.
- Every error carries one code from a fixed set (`invalid_input`, `not_found`, `locked`, `conflict`, `tool_missing`, `io`, `failed`), chosen through the helpers in `crates/denkocut-engine/src/error.rs`.
- Run FFmpeg and every other program with `std::process::Command` and an argument list. Paths contain spaces.
- Deterministic output: stable ordering, and no wall-clock times in project content (history entries excepted).
- Platform code uses `cfg(windows)`, `cfg(target_os = "macos")` or `cfg(unix)`.
- The engine stays small: project model, history, probing and clean-up, render planning, FFmpeg, checks and local AI. Everything else belongs in TypeScript.

### Adding or changing an engine command

A command is defined once, in `crates/denkocut-engine/src/commands.rs`, as a struct deriving `clap::Args`, `Deserialize` and `JsonSchema`. That one definition is the CLI command, the MCP tool and the desktop call. Adding one takes five edits:

1. the struct and its `Command` impl in `commands.rs`;
2. its entry in the `registry!` list there;
3. a `Cmd` variant and a `run()` arm in `crates/denkocut-cli/src/main.rs`;
4. a row with every input in the agent guide's command table, `plugins/denkocut/skills/denkocut/SKILL.md`;
5. the recorded contract: `DENKOCUT_UPDATE_CONTRACT=1 cargo test -p denkocut-engine --test command_contract`, then read the diff of `crates/denkocut-engine/tests/fixtures/commands.json`.

Step 5 also applies when an existing command's inputs or descriptions change. Commands are a contract agents rely on:

- `--json` answers `{"ok": true, "result": ...}` or `{"ok": false, "error": "...", "code": "..."}`, even for bad arguments. Exit codes: 0 success, 1 failed, 2 bad arguments, 3 an `export` or `check` whose error-level check failed.
- Expensive or destructive commands take `--dry-run`, which says what would happen and what it would cost, and creates nothing, not even folders.
- MCP tools mirror the CLI one to one. The agent guide is also the `denkocut --help` text and the MCP server's instructions, so update it with any change to a command's inputs or output.

## TypeScript and the desktop app

- Strict mode with `noUncheckedIndexedAccess`, no `any`. Write `xs[i]!` only where the index is in range by construction; where a value can be missing, handle it.
- Validate data crossing a boundary (engine output, files, network) with zod.
- Claude calls use the official `@anthropic-ai/sdk`. Other AI services are reached with the same SDK through their Anthropic-compatible endpoints, sending only standard Messages API fields.
- API keys live in the operating system's keychain and never reach JavaScript: the web view asks `has_api_key`, and the Rust command `ai_fetch` attaches the key and sends it only to its own service's address.
- Colours, type and spacing come from the tokens in `apps/desktop/src/styles/tokens.css`. Animate only `transform` and `opacity`, and nothing on the editing path.
- Every change to the edit shows the same highlighter mark on its words, on the timeline and on its row in Changes. A new feature that changes the edit shows up in all three.
- Interface text helps a first-time user or goes: labels, errors with their fix, why something is unavailable, what leaves the computer, what a destructive action loses.
- The browser preview (`pnpm --filter desktop dev`, then http://localhost:1420) answers engine calls from the recorded fixtures in `apps/desktop/src/dev/fixtures/`. Re-record them from the CLI's `--json` output when the engine's output changes, with local paths replaced.

## Dependencies and licences

Use a well-maintained open-source package (recent releases, real users, a clear licence; the small one) before writing your own. Check every new dependency's licence before it lands: `cargo tree -e normal -f "{p} {l}"` and `pnpm licenses list` show them.

- **AGPL parts** (`crates/`, `apps/`, `tests/`) link only permissive code: MIT, Apache-2.0, BSD (including 0BSD), ISC, Zlib, Unicode-3.0, Unlicense, CC0 or MPL-2.0. Where a package offers a choice, take the permissive one. The engine may also be offered under a commercial licence, so no GPL, AGPL or LGPL code is linked in.
- **Apache-2.0 parts** (`spec/`, `plugins/`): permissive only.
- **GPL or LGPL programs** such as FFmpeg run beside DenkoCut as separate processes.
- **No source-available or non-commercial licences**, for code or model weights, in anything that ships. Fonts, icons and assets: OFL, MIT, Apache-2.0 or CC0.

Contributions are accepted under Apache-2.0 and distributed with the rest of DenkoCut ([README](README.md#license)). The root `LICENSE` (AGPL-3.0) covers every file without a header of its own, so files in `crates/`, `apps/` and `tests/` have none. Files in `spec/` and `plugins/` start with `SPDX-License-Identifier: Apache-2.0`, and a file mixing licences says so in its header.

## Where code reaches outside the computer

`crates/denkocut-cli/tests/fixtures/outbound.txt` records every internet address in the shipped code, with what is sent there, and the web view's content security policy. A new address or a changed policy fails the tests until its line is added. Treat that file, `apps/desktop/src-tauri/` (`lib.rs`, `tauri.conf.json`, `capabilities/`) and the engine's network and process code as security-sensitive: they decide where keys, sign-in and footage go.

Never commit API keys, tokens, `.env` files or footage. Test media is generated by scripts (`tests/golden/`); real footage for manual testing goes in the git-ignored `samples/` folder.

## Commands

| Command | What it does |
|---|---|
| `pnpm check` | The full gate (`pnpm check:ts` or `pnpm check:rust` for one half) |
| `cargo fmt --all` | Fix Rust formatting |
| `cargo run -p denkocut-cli -- <command>` | Run any CLI command, e.g. `doctor`, `init <folder>`, `analyze <folder>` |
| `pnpm desktop` | The desktop app in development; set `DENKOCUT_OPEN=<folder>` to open a project at start |
| `powershell -File tests/golden/run.ps1` | The end-to-end golden test (`pwsh` on macOS) |

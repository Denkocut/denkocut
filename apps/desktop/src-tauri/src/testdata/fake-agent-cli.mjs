// SPDX-License-Identifier: AGPL-3.0-only
// Tests only (agents_cli.rs): stands in for `claude` or `codex`.
// FAKE_CLI_HANG waits forever so Stop has something to kill. With
// FAKE_CLI_SESSION set it acts as a kept Claude Code session instead.

import { readFileSync, writeFileSync } from "node:fs";

const eventLines = () => (process.env.FAKE_CLI_EVENTS ? readFileSync(process.env.FAKE_CLI_EVENTS, "utf8").split(/\r?\n/).filter(Boolean) : []);

function record(fields) {
  if (!process.env.FAKE_CLI_RECORD) return;
  writeFileSync(
    process.env.FAKE_CLI_RECORD,
    JSON.stringify({ args: process.argv.slice(2), cwd: process.cwd(), claudecode: process.env.CLAUDECODE ?? null, ...fields }),
  );
}

function print(lines) {
  return new Promise((done) => {
    let i = 0;
    const next = () => {
      if (i < lines.length) {
        process.stdout.write(`${lines[i++]}\n`);
        setTimeout(next, 5);
      } else done();
    };
    next();
  });
}

if (process.env.FAKE_CLI_SESSION) {
  const lines = eventLines();
  const messages = [];
  let buffer = "";
  let answered = Promise.resolve();
  process.stdin.on("data", (chunk) => {
    buffer += chunk;
    let end;
    while ((end = buffer.indexOf("\n")) >= 0) {
      const line = buffer.slice(0, end);
      buffer = buffer.slice(end + 1);
      messages.push(JSON.parse(line));
      record({ messages });
      answered = answered.then(() => print(lines));
    }
  });
  process.stdin.on("end", () => answered.then(() => process.exit(0)));
} else {
  const chunks = [];
  let ran = false;
  const run = () => {
    if (ran) return;
    ran = true;
    record({ stdin: Buffer.concat(chunks).toString("utf8") });
    void print(eventLines()).then(() => {
      if (process.env.FAKE_CLI_HANG) {
        setInterval(() => undefined, 60_000);
        return;
      }
      process.stderr.write("fake cli finished\n");
      process.exit(Number(process.env.FAKE_CLI_EXIT ?? 0));
    });
  };
  process.stdin.on("data", (c) => chunks.push(c));
  process.stdin.on("end", run);
  process.stdin.on("error", run);
  // Closed or null stdin ends at once; a pipe nobody closes would hang, so give up after a second.
  setTimeout(run, 1000);
}

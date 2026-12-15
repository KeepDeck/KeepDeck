import { spawnSync } from "node:child_process";
import { chmodSync, cpSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { REPO } from "./lint/cliNames.mjs";

/**
 * The task store's codegen (scripts/regen-task-store.sh) leans on rustfmt:
 * `diesel print-schema` formats schema.rs through it, and without it writes
 * the same schema unformatted and says nothing. CI's "Generated code is
 * current" then fails on a diff nobody made — which is how pinning the
 * toolchain with clippy alone turned main red.
 */
describe("regen-task-store", () => {
  it("runs on a pinned Rust that carries rustfmt", () => {
    // A runner installs the pin with the minimal profile: a component that
    // is not listed does not arrive.
    const toolchain = readFileSync(join(REPO, "rust-toolchain.toml"), "utf8");
    expect(toolchain).toMatch(/^components = \[.*"rustfmt".*\]$/m);
  });

  it("refuses to regenerate when rustfmt does not run, instead of writing an unformatted schema", () => {
    // What a runner holds when the toolchain lacks the component: rustup's
    // proxy, which is on PATH and fails.
    const bin = mkdtempSync(join(tmpdir(), "regen-task-store-"));
    try {
      const rustfmt = join(bin, "rustfmt");
      writeFileSync(rustfmt, "#!/bin/sh\necho \"error: 'rustfmt' is not installed for the toolchain\" >&2\nexit 1\n");
      chmodSync(rustfmt, 0o755);
      const run = spawnSync("/bin/bash", [join(REPO, "scripts/regen-task-store.sh")], {
        env: { PATH: `${bin}:/usr/bin:/bin` },
        encoding: "utf8",
      });
      expect(run.stderr).toContain("rustfmt does not run here");
      expect(run.status).toBe(1);
    } finally {
      rmSync(bin, { recursive: true, force: true });
    }
  });
  // The script and its subprocesses over every wire directory: past the
  // default limit when the whole suite loads the machine, well inside this one.
  it("checks all wire directories from one fresh export without running Cargo again", { timeout: 15_000 }, () => {
    const dir = mkdtempSync(join(tmpdir(), "kd-exports-"));
    const fresh = join(dir, "generated");
    try {
      // The two tools are the only boundary. Use the actual committed files.
      for (const [command, body] of [
        ["rustfmt", "exit 0"],
        ["diesel", 'if [ "$1" = print-schema ]; then cat src/infrastructure/store/schema.rs; fi'],
        ["cargo", "exit 99"],
      ]) {
        writeFileSync(join(dir, command), "#!/bin/sh\n" + body + "\n", { mode: 0o755 });
      }
      const run = () => spawnSync("/bin/bash", [join(REPO, "scripts/regen-task-store.sh"), "--check", fresh], {
        env: { ...process.env, PATH: dir + ":/usr/bin:/bin" }, encoding: "utf8",
      });
      cpSync(join(REPO, "src/ipc/generated"), fresh, { recursive: true });
      const pass = run();
      expect(pass.status, pass.stdout + pass.stderr).toBe(0);
      const extra = join(fresh, "terminal", "Extra.ts");
      writeFileSync(extra, "export type Extra = bigint;");
      expect(run().stderr).toContain("bigint");
      writeFileSync(extra, "export type Extra = number;");
      expect(run().status).toBe(1);
      rmSync(extra);
      rmSync(join(fresh, "lifecycle", "Answer.ts"));
      expect(run().status).toBe(1);
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });
});

import { spawnSync } from "node:child_process";
import { chmodSync, existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { REPO } from "./lint/cliNames.mjs";

/**
 * The window's smoke (scripts/smoke-window.sh) builds KeepDeck from the
 * worktree it is given and starts it. A directory that is no KeepDeck
 * worktree is refused as a usage error before anything is built, cloned or
 * started — the only path of the script a test may run: the others build and
 * launch the app.
 */
describe("smoke-window", () => {
  it("refuses a directory with no src-tauri/tauri.conf.json, building nothing", () => {
    const scratch = mkdtempSync(join(tmpdir(), "smoke-window-"));
    try {
      // Every tool a build, a seed or a start would call first: each notes
      // that it ran and fails, so nothing goes further.
      const bin = join(scratch, "bin");
      const ran = join(scratch, "ran");
      mkdirSync(bin);
      for (const tool of ["pnpm", "cargo", "cp", "mktemp", "mkdir"]) {
        const stub = join(bin, tool);
        writeFileSync(stub, `#!/bin/sh\necho "${tool} $*" >> "${ran}"\nexit 1\n`);
        chmodSync(stub, 0o755);
      }
      const elsewhere = join(scratch, "not-a-worktree");
      mkdirSync(join(elsewhere, "src-tauri"), { recursive: true });
      const run = spawnSync(join(REPO, "scripts/smoke-window.sh"), [elsewhere], {
        env: { PATH: `${bin}:/usr/bin:/bin` },
        encoding: "utf8",
      });
      expect(run.stderr).toContain("no src-tauri/tauri.conf.json");
      expect(run.status).toBe(2);
      expect(existsSync(ran)).toBe(false);
    } finally {
      rmSync(scratch, { recursive: true, force: true });
    }
  });
});

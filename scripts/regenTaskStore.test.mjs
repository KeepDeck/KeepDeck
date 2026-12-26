import { spawnSync } from "node:child_process";
import { appendFileSync, copyFileSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, it } from "vitest";
import { REPO } from "./lint/cliNames.mjs";

const WIRE = "src/ipc/generated";
const SCHEMA = "crates/tasks/impl/src/infrastructure/store/schema.rs";

/** Stand-ins for a tool that runs and for one that does not. The system's own
 * programs, linked: macOS spends a tenth of a second on the first run of an
 * executable it has not seen, and a stub written per test is always new. */
const RUNS = "/usr/bin/true";
const FAILS = "/usr/bin/false";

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
      symlinkSync(FAILS, join(bin, "rustfmt"));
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

  describe("checking a fresh export", () => {
    /** @type {string} */
    let bin;
    // The tools are the only boundary; a Cargo run would fail the check.
    beforeAll(() => {
      bin = mkdtempSync(join(tmpdir(), "regen-task-store-"));
      symlinkSync(RUNS, join(bin, "rustfmt"));
      symlinkSync(FAILS, join(bin, "cargo"));
      const diesel = join(bin, "diesel");
      // The schema the migrations make, whatever the checkout under test holds.
      writeFileSync(diesel, `#!/bin/sh\nif [ "$1" = print-schema ]; then cat '${join(REPO, SCHEMA)}'; fi\n`, { mode: 0o755 });
      spawnSync(diesel); // its slow first run, once for them all
    });
    afterAll(() => rmSync(bin, { recursive: true, force: true }));

    /** @param {string} root the checkout whose script runs @param {string} fresh @param {string} [mode] */
    const check = (root, fresh, mode = "--check") => spawnSync("/bin/bash", [join(root, "scripts/regen-task-store.sh"), mode, fresh], {
      env: { ...process.env, PATH: bin + ":/usr/bin:/bin" }, encoding: "utf8",
    });

    it("passes on the committed files themselves, without running Cargo again", () => {
      const pass = check(REPO, join(REPO, WIRE));
      expect(pass.status, pass.stdout + pass.stderr).toBe(0);
    });

    // What it refuses, over one file per wire directory: the script reads its
    // checkout from its own place, and the committed files are the case above.
    describe("in a small checkout", () => {
      /** @type {string} */
      let fresh;
      /** @type {string} */
      let root;
      /** @type {string} */
      let dir;
      beforeEach(() => {
        dir = mkdtempSync(join(tmpdir(), "kd-exports-"));
        root = join(dir, "checkout");
        fresh = join(dir, "generated");
        for (const file of ["scripts/regen-task-store.sh", SCHEMA]) {
          mkdirSync(dirname(join(root, file)), { recursive: true });
          copyFileSync(join(REPO, file), join(root, file));
        }
        for (const group of readdirSync(join(REPO, WIRE))) {
          for (const types of [join(root, WIRE), fresh]) {
            mkdirSync(join(types, group), { recursive: true });
            writeFileSync(join(types, group, "Answer.ts"), "export type Answer = number;\n");
          }
        }
      });
      afterEach(() => rmSync(dir, { recursive: true, force: true }));

      it("refuses a bigint on the wire", () => {
        writeFileSync(join(fresh, "terminal", "Extra.ts"), "export type Extra = bigint;");
        const run = check(root, fresh);
        expect(run.stderr).toContain("bigint");
        expect(run.status).toBe(1);
      });

      it("refuses a type whose committed file says something else", () => {
        writeFileSync(join(fresh, "tasks", "Answer.ts"), "export type Answer = string;\n");
        const run = check(root, fresh);
        expect(run.stdout).toMatch(/^-export type Answer = number;\n\+export type Answer = string;$/m);
        expect(run.status).toBe(1);
      });

      it("refuses a schema.rs the migrations no longer make", () => {
        appendFileSync(join(root, SCHEMA), "// by hand\n");
        const run = check(root, fresh);
        expect(run.stdout).toMatch(/^-\/\/ by hand$/m);
        expect(run.status).toBe(1);
      });

      it("refuses a type exported and not committed", () => {
        writeFileSync(join(fresh, "terminal", "Extra.ts"), "export type Extra = number;");
        const run = check(root, fresh);
        expect(run.stdout).toMatch(/^Only in .*terminal: Extra\.ts$/m);
        expect(run.status).toBe(1);
      });

      it("refuses a type committed and no longer exported", () => {
        rmSync(join(fresh, "lifecycle", "Answer.ts"));
        const run = check(root, fresh);
        expect(run.stdout).toMatch(/^Only in .*lifecycle: Answer\.ts$/m);
        expect(run.status).toBe(1);
      });

      it("compares only what some of the crates exported, when told so", () => {
        for (const group of readdirSync(fresh).filter((name) => name !== "roles")) rmSync(join(fresh, group), { recursive: true });
        const pass = check(root, fresh, "--check-exported");
        expect(pass.status, pass.stdout + pass.stderr).toBe(0);
        expect(check(root, join(dir, "no-types"), "--check-exported").status).toBe(0);

        writeFileSync(join(fresh, "roles", "Answer.ts"), "export type Answer = string;\n");
        writeFileSync(join(fresh, "roles", "Extra.ts"), "export type Extra = number;\n");
        const run = check(root, fresh, "--check-exported");
        expect(run.stdout).toContain("+export type Answer = string;");
        expect(run.stdout).toMatch(/^Only in .*roles: Extra\.ts$/m);
        expect(run.status).toBe(1);
      });
    });
  });
});

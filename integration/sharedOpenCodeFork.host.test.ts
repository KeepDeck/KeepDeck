// @vitest-environment happy-dom
import { copyFileSync, existsSync, mkdirSync, readFileSync, realpathSync, writeFileSync } from "node:fs";
import { unlink, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { runOpencode } from "../plugins/opencode-common/src/exec";
import { forkInto, type ForkPorts } from "../plugins/opencode-common/src/fork";
import { recipeV2 } from "../plugins/opencode-common/src/forkRecipe";
import { forkService } from "../plugins/opencode-common/src/forkService.test-support";
import { startDeck } from "../src/testing/host/deck";
import { useHost } from "../src/testing/host/host";

// Opt in with KEEPDECK_TEST_OPENCODE=/absolute/path/to/opencode (2.6.4+).
// Start with *no pane*. Each helper exits before the next one starts.
const binary = process.env.KEEPDECK_TEST_OPENCODE;
describe("OpenCode relocating fork", () => {
  const host = useHost();
  it.skipIf(!binary || process.platform !== "darwin")("hands one authenticated server from the fork to its pane", async () => {
    if (!binary) return;
    const h = host();
    const target = realpathSync(h.work);
    const home = join(target, "profile");
    const source = join(target, "source directory");
    const seed = join(target, "seed.json");
    const scratch = join(target, "scratch.json");
    const starts = join(target, "starts");
    const exe = join(target, "opencode");
    const launcher = join(target, "fixture.cjs");
    mkdirSync(home);
    mkdirSync(source);
    copyFileSync(binary, exe);
    const sessionId = "ses_0db9e24cbffej1WlbsRKynAHf3";
    writeFileSync(seed, JSON.stringify({
      info: {
        id: sessionId, title: "Synthetic fork", location: { directory: source },
        projectID: "global", cost: 0, time: { created: 1, updated: 1 },
        tokens: { input: 0, output: 0, reasoning: 0, cache: { read: 0, write: 0 } },
      },
      messages: [],
    }));

    // Substitute the same isolated binary for the server and all clients.
    // The host alone supplies the connection details to those processes.
    writeFileSync(launcher, `
      const args = process.argv.slice(2);
      const env = {
        PATH: "/usr/bin:/bin", TERM: "xterm-256color",
        HOME: ${JSON.stringify(home)}, TMPDIR: ${JSON.stringify(home)},
        OPENCODE_DISABLE_MODELS_FETCH: "1", OPENCODE_DISABLE_AUTOUPDATE: "1",
        OPENCODE_PASSWORD: process.env.OPENCODE_PASSWORD,
      };
      if (!env.OPENCODE_PASSWORD || args.includes("--standalone")) process.exit(21);
      if (args[0] === "serve") {
        require("node:fs").appendFileSync(${JSON.stringify(starts)}, process.pid + "\\n");
      } else if (args[0] !== "--server") process.exit(22);
      const sandbox = '(version 1)(allow default)(deny network-outbound)(allow network-outbound (remote ip "localhost:*") (remote unix-socket))';
      process.execve("/usr/bin/sandbox-exec", ["sandbox-exec","-p",sandbox,${JSON.stringify(exe)}, ...args], env);
    `);
    const service = {
      ...forkService, command: "node", args: [launcher, ...forkService.args], clientArgIndex: 1,
    };
    const deck = await startDeck(h);
    try {
      await deck.workspaceUp();
      const sessions = deck.stub.sessions;
      if (!sessions) throw new Error("Missing session service");
      const ports: ForkPorts = {
        service: forkService,
        log: { warn: () => {} },
        services: {
          fs: { readDir: async () => [] },
          fsWrite: {
            writeFile: (_path, text) => writeFile(scratch, text),
            remove: () => unlink(scratch),
          },
          sessions: {
            spawn(opts, emit) {
              expect(opts.command).toBe("opencode");
              expect(opts.service).toEqual(forkService);
              const args = (opts.args ?? []).map((arg) =>
                arg.startsWith("/tmp/keepdeck-opencode/") ? scratch : arg);
              return sessions.spawn({ ...opts, command: "node", args: [launcher, ...args], service }, emit);
            },
          },
        },
      };
      const seeded = await runOpencode(ports, recipeV2.importArgs(seed, source), source);
      expect(recipeV2.readImport(seeded, sessionId)).toEqual({ kind: "imported" });
      const clone = await forkInto(ports, recipeV2, {
        paneId: "pane-1", cwd: target, sessionId, missing: "missing seed",
      });
      expect(clone).not.toBe(sessionId);
      expect(existsSync(scratch)).toBe(false);
      deck.stub.shared = { command: "node", args: [launcher, "-s", clone], service };
      const pane = await deck.addAgent({ role: "lead", asker: "user" });
      await h.until("fork opened in the TUI", () => deck.output(pane).includes("Synthetic fork (fork)"), 30000);

      for (const [id, directory] of [[sessionId, source], [clone, target]]) {
        const run = await runOpencode(ports, recipeV2.exportArgs(id), target);
        expect(recipeV2.readExport(run)).toMatchObject({
          kind: "document", document: { info: { id, location: { directory } } },
        });
      }
      expect(readFileSync(starts, "utf8").trim()).toMatch(/^\d+$/);
      await deck.closeAgent(pane);
    } finally {
      deck.dispose();
    }
  }, 90000);
});

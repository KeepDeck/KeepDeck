// @vitest-environment happy-dom
import { copyFileSync, mkdirSync, readFileSync, realpathSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { seedFork } from "./openCodeForkFixture";
import { forkService } from "../plugins/opencode-common/src/forkService.test-support";
import { servicePreparation } from "../src/ipc/session";
import { STUB_PLUGIN_ID } from "../src/testing/host/stubPlugin";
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
    const starts = join(target, "starts");
    const exe = join(target, "opencode");
    const launcher = join(target, "fixture.cjs");
    mkdirSync(home);
    copyFileSync(binary, exe);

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
      if (!service.handoff) throw new Error("Missing handoff");
      await servicePreparation(STUB_PLUGIN_ID, service.handoff, true);
      const fork = await seedFork("opencode", target, sessions, launcher, service);
      await fork.cancel(async (id) => {
        deck.stub.shared = { command: "node", args: [launcher, "-s", id], service };
        const failed = await deck.addAgent({ role: "lead", asker: "user" });
        await h.until("TUI started without a binding", () => deck.output(failed).includes("Synthetic fork (fork)"), 30000);
        await deck.closeAgent(failed);
        // Outlive the compatibility handoff window with no pane or helper.
        await new Promise((resolve) => setTimeout(resolve, 5500));
      });
      const clone = await fork.keep();
      deck.stub.shared = { command: "node", args: [launcher, "-s", clone], service };
      const pane = await deck.addAgent({ role: "lead", asker: "user" });
      await h.until("fork opened in the TUI", () => deck.output(pane).includes("Synthetic fork (fork)"), 30000);

      expect(readFileSync(starts, "utf8").trim()).toMatch(/^\d+$/);
      await servicePreparation(STUB_PLUGIN_ID, service.handoff, false);
      const pid = Number(readFileSync(starts, "utf8"));
      await deck.closeAgent(pane);
      await h.until("last lease released", () => {
        try { process.kill(pid, 0); return false; } catch { return true; }
      }, 15000);
      expect(readFileSync(starts, "utf8").trim()).toBe(String(pid));
      console.info("opencode fork: cancelled before and after import, opened, reaped", pid);
    } finally {
      deck.dispose();
    }
  }, 90000);
});

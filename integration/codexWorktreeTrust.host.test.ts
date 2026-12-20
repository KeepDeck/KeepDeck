// @vitest-environment happy-dom
import { execFileSync } from "node:child_process";
import { copyFileSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { describe, expect, it } from "vitest";
import { startDeck } from "../src/testing/host/deck";
import { useHost } from "../src/testing/host/host";
import { fixture } from "./codexFixture";

// Opt in with KEEPDECK_TEST_CODEX=/path/to/native/codex (0.177.0 or later).
// The copied executable runs without network; no model is contacted.
const binary = process.env.KEEPDECK_TEST_CODEX;

describe("a shared Codex pane in a linked worktree", () => {
  const host = useHost();
  const enabled = binary && process.platform === "darwin";
  // openai/codex#69696: the remote TUI checks trust only under the exact
  // folder. The pane inherits its main checkout's decision through the
  // adapter, and the user's configuration file stays as it was.
  it.skipIf(!enabled)("starts when its main checkout is trusted and a folder above both is not", async () => {
    if (!binary) return;
    const h = host();
    const home = join(h.work, ".profile");
    const exe = join(h.work, ".codex-bin");
    const launcher = join(h.work, ".fixture.cjs");
    mkdirSync(home);
    copyFileSync(binary, exe);
    const git = (...args: string[]) => execFileSync("git", ["-c", "user.name=kd", "-c", "user.email=kd@localhost", ...args], {
      cwd: h.work, stdio: "pipe",
    });
    writeFileSync(join(h.work, ".gitignore"), ".*\n");
    git("init", "-q", "-b", "main");
    git("commit", "-q", "--allow-empty", "-m", "init");
    const worktree = join(h.trees, "member");
    git("worktree", "add", "-q", worktree, "-b", "member");
    const config = [
      'model = "gpt-5.4"', 'model_provider = "fixture"', "check_for_update_on_startup = false",
      "[model_providers.fixture]", 'name = "Fixture"', 'base_url = "http://127.0.0.1:9/v1"',
      'wire_api = "responses"', "requires_openai_auth = false",
      // Both the checkout and its worktrees live in this folder.
      "[projects." + JSON.stringify(dirname(h.work)) + "]", 'trust_level = "untrusted"',
      "[projects." + JSON.stringify(h.work) + "]", 'trust_level = "trusted"',
    ].join("\n");
    writeFileSync(join(home, "config.toml"), config);
    const env = { PATH: "/usr/bin:/bin", HOME: home, CODEX_HOME: home, TMPDIR: home, TERM: "xterm-256color", LANG: "en_US.UTF-8" };
    writeFileSync(launcher, `
      const env = ${JSON.stringify(env)};
      if (process.env.KEEPDECK_BRIDGE) env.KEEPDECK_BRIDGE = process.env.KEEPDECK_BRIDGE;
      const sandbox = '(version 1)(allow default)(deny network-outbound)(allow network-outbound (remote ip "localhost:*") (remote unix-socket))';
      process.execve("/usr/bin/sandbox-exec", ["sandbox-exec", "-p", sandbox, ${JSON.stringify(exe)}, ...process.argv.slice(2)], env);
    `);
    const d = await startDeck(h, {}, { plugins: [fixture(launcher, true, () => ({ mode: "start" }))] });
    try {
      await h.until("MCP listening", () => !!d.runtime.mcp.status().socket);
      await d.workspaceUp();
      const pane = await d.addAgent({ agentType: "codex", role: "lead", asker: "user", site: { kind: "existing", cwd: worktree } });
      await h.until("the Codex TUI is ready in the worktree", () => d.output(pane).includes("gpt-5.4"), 20000);
      expect(d.output(pane)).not.toContain("explicitly untrusted");
      // Codex itself notes its screen reader check on a first start; no
      // folder's decision is written.
      const saved = readFileSync(join(home, "config.toml"), "utf8");
      expect(saved.startsWith(config)).toBe(true);
      expect(saved).not.toContain(worktree);
    } finally {
      d.dispose();
    }
  });
});

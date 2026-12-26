// @vitest-environment happy-dom
import { execFileSync } from "node:child_process";
import { copyFileSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { describe, expect, it } from "vitest";
import { keys, startDeck } from "../src/testing/host/deck";
import { type Host, useHost } from "../src/testing/host/host";
import { fixture } from "./codexFixture";

// Opt in with KEEPDECK_TEST_CODEX=/path/to/native/codex (0.177.0 or later).
// The copied executable runs without network; no model is contacted.
const binary = process.env.KEEPDECK_TEST_CODEX;

const git = (h: Host, ...args: string[]) =>
  execFileSync("git", ["-c", "user.name=kd", "-c", "user.email=kd@localhost", ...args], { cwd: h.work, stdio: "pipe" });

/** Each makes the folder the pane starts in, and names it. */
const plain = (h: Host) => h.work;

function repository(h: Host) {
  writeFileSync(join(h.work, ".gitignore"), ".*\n");
  git(h, "init", "-q", "-b", "main");
  git(h, "commit", "-q", "--allow-empty", "-m", "init");
  return h.work;
}

function worktree(h: Host) {
  repository(h);
  const member = join(h.trees, "member");
  git(h, "worktree", "add", "-q", member, "-b", "member");
  return member;
}

// openai/codex#69696: the remote TUI checks trust only under the exact
// folder, and exits when a folder above it is untrusted. Through the adapter
// it does what it does with a server of its own.
describe("a shared Codex pane in a folder without a trust decision", () => {
  const host = useHost();
  const enabled = binary && process.platform === "darwin";
  it.skipIf(!enabled).each([
    { where: "a worktree of a trusted checkout", place: worktree, above: "untrusted", checkout: "trusted", yolo: false, asks: false },
    { where: "a plain folder", place: plain, above: "untrusted", yolo: false, asks: false },
    { where: "an undecided repository", place: repository, above: "untrusted", yolo: false, asks: true },
    // Opening the conversation makes the server trust the main checkout.
    { where: "a YOLO worktree of an undecided repository", place: worktree, yolo: true, asks: false },
  ])("starts in $where", async ({ place, above, checkout, yolo, asks }) => {
    if (!binary) return;
    const h = host();
    const home = join(h.work, ".profile");
    const exe = join(h.work, ".codex-bin");
    const launcher = join(h.work, ".fixture.cjs");
    mkdirSync(home);
    copyFileSync(binary, exe);
    const cwd = place(h);
    const decision = (folder: string, level?: string) =>
      level ? ["[projects." + JSON.stringify(folder) + "]", "trust_level = " + JSON.stringify(level)] : [];
    const config = [
      'model = "gpt-5.4"', 'model_provider = "fixture"', "check_for_update_on_startup = false",
      "[model_providers.fixture]", 'name = "Fixture"', 'base_url = "http://127.0.0.1:9/v1"',
      'wire_api = "responses"', "requires_openai_auth = false",
      // Both the checkout and its worktrees live in this folder.
      ...decision(dirname(h.work), above),
      ...decision(h.work, checkout),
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
    const decisions = () => readFileSync(join(home, "config.toml"), "utf8").slice(config.length);
    try {
      await h.until("MCP listening", () => !!d.runtime.mcp.status().socket);
      await d.workspaceUp();
      const site = cwd === h.work ? { kind: "root" as const } : { kind: "existing" as const, cwd };
      const pane = await d.addAgent({ agentType: "codex", role: "lead", asker: "user", site, yolo });
      if (asks) {
        await h.until("Codex asks about the folder", () => d.output(pane).includes("Trust and continue"), 20000);
        expect(decisions()).not.toContain("[projects.");
        await d.press(pane, keys.enter);
      }
      await h.until("the Codex TUI is ready", () => d.output(pane).includes("gpt-5.4"), 20000);
      expect(d.output(pane)).not.toContain("explicitly untrusted");
      expect(d.output(pane)).not.toContain("Trust and continue");
      // Codex itself notes its screen reader check on a first start. A
      // folder's decision is written when the user gives one, and by the
      // server in YOLO.
      expect(readFileSync(join(home, "config.toml"), "utf8").startsWith(config)).toBe(true);
      expect(decisions().includes("[projects.")).toBe(asks || yolo);
    } finally {
      d.dispose();
    }
  });
});

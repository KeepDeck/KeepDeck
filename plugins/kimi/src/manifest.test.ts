import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { renderKimiMail } from "./status";
import mcp from "../resources/keepdeck/kimi.plugin.json";

/**
 * kimi arms its hooks from a SHIPPED manifest rather than from code, so
 * nothing type-checks it and nothing else in this suite reads it. That is
 * exactly why it is pinned here: the reporter is silent on failure, so a
 * wrong command in this file stops status — or mail — with no error
 * anywhere.
 */
const manifest: { hooks: { event: string; command: string; timeout: number }[] } =
  JSON.parse(
    readFileSync(
      new URL(
        "../resources/keepdeck-session-reporter/kimi.plugin.json",
        import.meta.url,
      ),
      "utf8",
    ),
  );

const commandFor = (event: string) =>
  manifest.hooks.find((hook) => hook.event === event)?.command;

describe("kimi companion manifest", () => {
  it("asks the deck back only where an answer can be acted on", () => {
    // Text returned from UserPromptSubmit is appended to the turn, and that
    // hook runs only for the user's own prompts — the main agent's; a session
    // start is asked about below. Stop
    // could carry mail too, but it fires for subagents with no agent
    // identity, so mail handed out there could land in a subagent. The rest
    // report a fact and read nothing back.
    expect(commandFor("UserPromptSubmit")).toBe(
      "/bin/sh ./kd-status-hook.sh kimi --ask",
    );
    for (const event of ["Stop", "StopFailure", "Interrupt", "PermissionRequest", "PermissionResult"]) {
      expect(commandFor(event), event).toBe("/bin/sh ./kd-status-hook.sh kimi");
    }
  });

  it("binds a starting session before it asks for its mail, in one hook", () => {
    // Two hooks would run together, and the ask overtook the binding that
    // makes the deck re-state the brief: on `/new` it found nothing. The
    // status half also reads a resumed or `/new` pane Ready before its first
    // turn (task-570).
    const sessionStart = manifest.hooks.filter((hook) => hook.event === "SessionStart");
    expect(sessionStart.map((hook) => hook.command)).toEqual([
      "/bin/sh ./kd-session-hook.sh kimi --then ./kd-status-hook.sh kimi --ask",
    ]);
    // Two round trips, each of at most SEND_MAX (3s).
    expect(sessionStart[0].timeout).toBeGreaterThan(6);
  });

  it("arms exactly the events its renderer can answer", () => {
    // kimi declares its arming in a shipped JSON and its rendering in code,
    // so the two can only be held together from outside. Armed but
    // unrendered: the reporter waits out its whole window on every fire and
    // the deck takes messages out of the queue to put them straight back.
    // Rendered but unarmed: that event's mail falls back to a terminal nudge
    // somebody pays a turn for. Both are silent.
    const messages = [
      { id: "mail-1", kind: "task", body: "take the parser", from: "lead" },
    ];
    const asks = new Set(manifest.hooks.filter((hook) => hook.command.includes("--ask")).map((hook) => hook.event));
    for (const event of new Set(manifest.hooks.map((hook) => hook.event))) {
      const rendered = renderKimiMail({
        event: { hook_event_name: event },
        messages,
        cliVersion: null,
      });
      expect(
        rendered !== null,
        `${event}: armed=${asks.has(event)}, renders=${rendered !== null}`,
      ).toBe(asks.has(event));
    }
  });

  it("claims no mid-turn channel, because kimi's hooks offer none to deliver through", () => {
    // The one agent of the four that mail cannot reach while it works (kimi
    // itself steers a turn from its own input line, Ctrl+S, since 2.5.3), and
    // the manifest says so by leaving `mail.mid-turn` out — Settings then
    // renders "Not supported" from the catalog the other three build.
    //
    // Pinned because absence is silent, and because the temptation to "fix"
    // it by declaring the feature would produce a page that lies. What is
    // missing is not the declaration: kimi reads what a hook answers
    // on a session start and a prompt, and neither is mid-turn; a tool's hook
    // can rewrite the call or its result, not add to the conversation. The routes that exist — a running turn steered over kimi
    // web's REST, or the unmerged PR that would let PreToolUse stdout in —
    // are outside this pane: one needs the pane to stop being a terminal
    // session, the other is somebody else's patch.
    const declared: {
      contributes: { agents: { features?: { id: string }[] }[] };
    } = JSON.parse(
      readFileSync(new URL("../manifest.json", import.meta.url), "utf8"),
    );
    const ids = declared.contributes.agents.flatMap((agent) =>
      (agent.features ?? []).map((feature) => feature.id),
    );
    expect(ids).toContain("mail.turn-end");
    expect(ids).not.toContain("mail.mid-turn");
  });

  it("leaves every hook room to wait for the deck", () => {
    // The ask loop waits ~2s before giving up. A timeout below that would
    // kill the hook mid-wait and mail would never arrive — and kimi
    // enforces its timeout with a signal, so the reporter would die rather
    // than degrade.
    for (const hook of manifest.hooks) {
      expect(hook.timeout, hook.event).toBeGreaterThanOrEqual(5);
    }
  });
});

/** The companion that carries KeepDeck's own MCP server. */
describe("kimi mcp manifest", () => {
  it("starts the launcher that ships beside it, in the one form kimi takes", () => {
    // kimi drops a plugin's server whose command is an absolute path, with a
    // warning only its own log has, and starts the rest in the plugin's folder.
    for (const [name, { command, args }] of Object.entries(mcp.mcpServers)) {
      expect([command, ...args]).toEqual(["sh", "./mcp.sh", name]);
    }
    expect(readFileSync(new URL("../resources/keepdeck/mcp.sh", import.meta.url), "utf8")).toMatch(/^#!\/bin\/sh\n/);
  });

  it("leaves a tool's name room under kimi's 64 characters", () => {
    // Past them kimi cuts the name and ends it in a hash.
    for (const server of Object.keys(mcp.mcpServers)) {
      expect(64 - `mcp__plugin-${mcp.name}_${server}__`.length, server).toBeGreaterThanOrEqual(32);
    }
  });
});

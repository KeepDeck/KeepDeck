import { describe, expect, it, vi } from "vitest";
import type { PluginSessionEvent, PluginSpawnOptions } from "@keepdeck/plugin-api";
import {
  claudeLiveSessions,
  type LiveSessionsPorts,
} from "../plugins/claude/src/liveSessions";
import {
  askBackgroundCarriers,
  askLiveRegistry,
} from "../src/app/liveSessions";
import { closeMessageFor } from "../src/presentation/closeWords";
import type { SpawnPluginAccess } from "../src/app/spawnSpecs";
import {
  agentContribution,
  createSpawnPluginsFake,
  spawnPluginsWith,
} from "../src/app/spawnSpecs/planTestSupport";

/**
 * The return path's spine, end to end with REAL pieces: the claude plugin's
 * own registry implementation (over a session-service double that speaks the
 * documented --json shape) and the REAL application seam — the answer the
 * lifecycle machine decides a refused resume on. What stays doubled is the
 * process itself — the double replaces a PTY, not any of the decisions under
 * test.
 */
function claudeWithAgentsJson(
  rows: unknown,
  exitCode = 0,
): { plugins: SpawnPluginAccess; spawns: Pick<PluginSpawnOptions, "args">[] } {
  const spawns: Pick<PluginSpawnOptions, "args">[] = [];
  const ctx: LiveSessionsPorts = {
    services: {
      sessions: {
        spawn: vi.fn(
          async (
            opts: PluginSpawnOptions,
            cb: (event: PluginSessionEvent) => void,
          ) => {
            spawns.push({ args: opts.args });
            queueMicrotask(() => {
              const bytes = new TextEncoder().encode(JSON.stringify(rows));
              cb({ type: "output", bytes });
              cb({ type: "exit", code: exitCode });
            });
            return {
              id: "child",
              write: vi.fn(async () => {}),
              resize: vi.fn(async () => {}),
              close: vi.fn(async () => {}),
            };
          },
        ),
      },
    },
  };
  const { plugins } = spawnPluginsWith(
    [agentContribution({ id: "claude", liveSessions: claudeLiveSessions(ctx) })],
    "keepdeck.claude",
  );
  return { plugins, spawns };
}

describe("the refused-resume return path (real plugin, real seam)", () => {
  it("a session the CLI reports live reads live", async () => {
    const { plugins, spawns } = claudeWithAgentsJson([
      { sessionId: "s-1", kind: "background", name: "Fix the build", state: "working" },
    ]);
    const answer = await askLiveRegistry(plugins, "claude", "s-1");
    expect(answer).toBe("live");
    expect(spawns[0]).toEqual({ args: ["agents", "--json"] });
  });

  it("a session missing from the registry reads absent", async () => {
    const { plugins } = claudeWithAgentsJson([
      { sessionId: "other", kind: "interactive" },
    ]);
    const answer = await askLiveRegistry(plugins, "claude", "s-1");
    expect(answer).toBe("absent");
  });

  it("a CLI that cannot answer reads UNKNOWN", async () => {
    const { plugins } = claudeWithAgentsJson([], 2); // the query itself dies
    const answer = await askLiveRegistry(plugins, "claude", "s-1");
    expect(answer).toBe("unknown");
  });

  it("an agent without the capability never runs the query: no answer at all", async () => {
    const { plugins } = createSpawnPluginsFake();
    const answer = await askLiveRegistry(plugins, "codex", "s-1");
    expect(answer).toBe(null);
  });

  it("the close-flow carrier fact rides the same real registry", async () => {
    // The `agents --json` shape verbatim: a background worker holds the
    // MAIN conversation's sessionId with kind "background" — the exact row
    // the close warning keys on. Through the real plugin, the real seam,
    // and into the real sentence.
    const { plugins } = claudeWithAgentsJson([
      {
        pid: 65464,
        id: "0ad021f5",
        cwd: "/repo",
        kind: "background",
        startedAt: 1786886054594,
        sessionId: "c5b109c5",
        name: "Fix animation stuttering",
        status: "idle",
        state: "done",
      },
    ]);
    const [carried] = await askBackgroundCarriers(plugins, [
      { agentType: "claude", sessionId: "c5b109c5" },
    ]);
    expect(carried).toBe("background");
    // The sentence a close dialog would paint once the answer lands.
    const message = closeMessageFor(
      {
        kind: "agent",
        pane: {
          provisioning: false,
          rising: false,
          stopped: false,
          canSuspend: true,
        },
        last: null,
      },
      0,
      carried === "background" ? { kind: "background" } : null,
    );
    expect(message).toContain("carried by a background agent");
    expect(message).toContain("not the work");

    // And the interactive row — the pane holding its own conversation —
    // stays an ordinary close through the same real registry.
    const { plugins: plain } = claudeWithAgentsJson([
      { pid: 91348, cwd: "/repo", kind: "interactive", startedAt: 1, sessionId: "c5b109c5", name: "s", status: "idle" },
    ]);
    await expect(
      askBackgroundCarriers(plain, [
        { agentType: "claude", sessionId: "c5b109c5" },
      ]),
    ).resolves.toEqual(["none"]);
  });
});

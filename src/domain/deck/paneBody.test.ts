import { describe, expect, it } from "vitest";
import { paneBody, type PaneBodyEnv } from "./paneBody";
import type { Pane } from "./panes";

/** A workspace with its root team, in a directory that stands. */
const ROOT = { teams: [{ id: "team-r", name: "root", location: { kind: "attached" as const, cwd: "/repo" } }] };
/** An agent on ROOT's team. */
const pane = (over: Partial<Pane> = {}): Pane => ({
  id: "pane-1",
  agentType: "claude",
  team: { roleId: null, teamId: "team-r", role: "lead" },
  ...over,
});

const env = (over: Partial<PaneBodyEnv> = {}): PaneBodyEnv => ({
  agentAvailable: true,
  hasPlan: true,
  planFailed: false,
  ...over,
});

describe("paneBody", () => {
  it("mounts a terminal once a plan exists", () => {
    expect(paneBody(ROOT,pane(), env())).toBe("terminal");
  });

  it("waits when there is no plan yet — the honest reading of not knowing", () => {
    expect(paneBody(ROOT,pane(), env({ hasPlan: false }))).toBe("waiting");
  });

  it("shows the error tile when the build FAILED, not the waiting card", () => {
    // A permanent "Waking up…" hides a retry the user needs.
    expect(paneBody(ROOT,pane(), env({ hasPlan: false, planFailed: true }))).toBe(
      "plan-failed",
    );
  });

  it("shows the error tile over a plan left from before, when the plan made again failed", () => {
    // The failure is the machine's, of the attempt it shows now: a plan it
    // made again that succeeded is no failure any more.
    expect(paneBody(ROOT,pane(), env({ planFailed: true }))).toBe("plan-failed");
  });

  it("shows the error tile over a marker still saying the pane rises — its plan failed before the marker was cleared", () => {
    expect(paneBody(ROOT,pane({ idle: { reason: "waking", origin: "restore" } }), env({ hasPlan: false, planFailed: true }))).toBe("plan-failed");
    expect(paneBody(ROOT,pane({ idle: { reason: "waking", origin: "restore" } }), env({ hasPlan: false }))).toBe("stopped");
  });

  it("reads a stopped pane by its marker, whatever its plan says", () => {
    expect(paneBody(ROOT,pane({ idle: { reason: "parked" } }), env())).toBe(
      "stopped",
    );
  });

  it("names an absent agent over a stopped marker — the same order the run decision uses", () => {
    expect(
      paneBody(
        ROOT,
        pane({ idle: { reason: "suspended", at: "2026-07-26" } }),
        env({ agentAvailable: false }),
      ),
    ).toBe("agent-unavailable");
  });

  it("shows the error tile over a stopped marker only when the pane is NOT stopped", () => {
    // The pair the closed set exists to order: a stopped pane reads by its
    // marker, whatever its plan did.
    expect(
      paneBody(
        ROOT,
        pane({ idle: { reason: "parked" } }),
        env({ hasPlan: false, planFailed: true }),
      ),
    ).toBe("stopped");
  });

  it("reads a WAKING pane as stopped — the commonest marker there is", () => {
    expect(
      paneBody(ROOT,pane({ idle: { reason: "waking", origin: "restore" } }), env()),
    ).toBe("stopped");
  });

  it("puts provisioning first: nothing else can be acted on without a directory", () => {
    // The create is the TEAM's; the pane's own record says nothing of it.
    const creating = {
      teams: [
        {
          id: "team-1",
          name: "making",
          location: {
            kind: "provisioning" as const,
            intent: { repo: "/repo", path: "/wt/a", index: 1 },
          },
        },
      ],
    };
    expect(
      paneBody(
        creating,
        pane({
          idle: { reason: "suspended", at: "2026-07-26" },
          team: { roleId: null, teamId: "team-1", role: "lead" },
        }),
        env({ agentAvailable: false, hasPlan: false, planFailed: true }),
      ),
    ).toBe("provisioning");
  });
});

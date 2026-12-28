import { beforeEach, describe, expect, it, vi } from "vitest";
import type { Workspace } from "../domain/deck";
import { workspace } from "../domain/deck/reducer.testSupport";
import type { SessionBound } from "../ipc/sessions";

const logged = vi.hoisted(() => ({ info: vi.fn() }));
vi.mock("../ipc/log", () => ({
  log: { info: logged.info, warn: vi.fn(), debug: vi.fn(), error: vi.fn() },
}));

import { bindingOrigin, createPaneAttribution } from "./paneAttribution";

/**
 * The owner, not the rule — the rule is covered on plain values in
 * src/domain/agents/sessionAttribution.test.ts. What can only be tested here
 * is the mutable half: which generation is pinned to which process, and that
 * the two lifecycle calls open the door again in the right circumstances.
 */
const workspaces: Workspace[] = [workspace("ws-1", ["pane-1", "pane-2"])];

/** The words the agents in these cases declare for a continued session. */
const CONTINUED = ["resume", "clear", "compact", "fork"];

const attribution = () =>
  createPaneAttribution({
    workspaces: () => workspaces,
    reports: () => true,
    swapSources: () => CONTINUED,
  });

const report = (over: Partial<SessionBound> = {}): SessionBound => ({
  paneId: "pane-1",
  sessionId: "s-1",
  agent: "claude",
  source: "startup",
  reporter: "4021",
  ...over,
});

describe("bindingOrigin", () => {
  it("reads a word as a continuation only when the pane's agent declares it", () => {
    for (const word of CONTINUED) expect(bindingOrigin(word, CONTINUED), word).toBe("swap");
    // One agent's `new` is a continuation, another's is not a word it uses.
    expect(bindingOrigin("new", ["resume", "new"])).toBe("swap");
    expect(bindingOrigin("new", CONTINUED)).toBe("startup");
  });

  it("treats a word it does not know, or an agent that declared none, as a fresh start", () => {
    // The strict side: an unknown word can then only be refused as a second
    // start. Read as a continuation it would overwrite the pane's identity.
    expect(bindingOrigin("teleported", CONTINUED)).toBe("startup");
    expect(bindingOrigin(undefined, CONTINUED)).toBe("startup");
    expect(bindingOrigin("resume", [])).toBe("startup");
  });
});

describe("createPaneAttribution", () => {
  beforeEach(() => {
    logged.info.mockClear();
  });

  it("says out loud when the pane's agent moves process, and only then", () => {
    // What turns the frozen-pane symptom into one line of log: a refusal says
    // a report came from the wrong process, never when the right one changed.
    // A rebind by the SAME process is the ordinary case — logging it too would
    // bury the one line worth finding.
    const owner = attribution();
    owner.recordBinding("pane-1", "22422");
    owner.recordBinding("pane-1", "22422");
    owner.recordBinding("pane-1", undefined);
    expect(logged.info).not.toHaveBeenCalled();

    owner.recordBinding("pane-1", "920");
    expect(logged.info).toHaveBeenCalledTimes(1);
    expect(logged.info).toHaveBeenCalledWith(
      "web:bridge",
      expect.stringContaining("pane-1: reporting process moved 22422 → 920"),
    );
  });

  it("refuses a late binding and mail request from a replaced terminal even with the same reporter", () => {
    const owner = createPaneAttribution({
      workspaces: () => workspaces,
      reports: () => true,
      swapSources: () => CONTINUED,
      slot: () => ({ kind: "live", session: 17 }),
    });
    expect(owner.judge(report({ terminalId: 16 })).accepted).toBe(false);
    expect(owner.admitsReport("pane-1", "claude", "4021", 16)).toBe(false);
    expect(owner.judge(report({ terminalId: 17 })).accepted).toBe(true);
    expect(owner.admitsReport("pane-1", "claude", "4021", 17)).toBe(true);
    expect(owner.judge(report()).accepted).toBe(true);
  });

  it("rejects terminal reports before opening but keeps the exiting terminal's final report", () => {
    const owner = createPaneAttribution({
      workspaces: () => workspaces,
      reports: () => true,
      swapSources: () => CONTINUED,
      slot: (pane) => pane === "pane-1" ? { kind: "none" } : { kind: "exited", code: 0, session: 17 },
    });
    expect(owner.judge(report({ terminalId: 17 })).accepted).toBe(false);
    expect(owner.admitsReport("pane-1", "claude", "4021", 17)).toBe(false);
    expect(owner.admitsReport("pane-2", "claude", "4021", 17)).toBe(true);
    expect(owner.admitsReport("pane-2", "claude", "4021", 16)).toBe(false);
  });

  it("keeps released terminals out of both bindings and reports across plan changes", () => {
    const owner = attribution();
    owner.releaseTerminal("pane-1", 17);
    owner.retire("pane-1");
    owner.forget(new Set(["pane-1", "pane-2"]));
    for (const terminalId of [15, 17]) {
      expect(owner.judge(report({ terminalId })).accepted).toBe(false);
      expect(owner.admitsReport("pane-1", "claude", "4021", terminalId)).toBe(false);
    }
    expect(owner.admitsReport("pane-2", "claude", "4021", 16)).toBe(true);
    expect(owner.judge(report({ terminalId: 18 })).accepted).toBe(true);
    expect(owner.admitsReport("pane-1", "claude", "4021", 18)).toBe(true);
    expect(owner.admitsReport("pane-1", "claude", "4021")).toBe(true);
  });

  it("pins the generation to the process that bound it", () => {
    const owner = attribution();
    expect(owner.judge(report())).toEqual({ accepted: true });
    owner.recordBinding("pane-1", "4021");

    // The same process may rebind as often as its conversation changes id.
    expect(owner.judge(report({ source: "clear", sessionId: "s-2" }))).toEqual({
      accepted: true,
    });
    // Another process may not START one there.
    expect(owner.judge(report({ reporter: "9137" }))).toEqual({
      accepted: false,
      refusal: "foreign-process",
    });
    // And the same process may not start a SECOND fresh session.
    expect(owner.judge(report({ sessionId: "s-3" }))).toEqual({
      accepted: false,
      refusal: "second-startup",
    });
  });

  it("asks the pane's agent whether a second fresh start from its own process is the user's /new", () => {
    // codex and kimi report `/new` as `startup` (task-449): only the agent
    // can tell its user's new conversation from a teammate's session.
    const asked: unknown[] = [];
    const owner = createPaneAttribution({
      workspaces: () => workspaces,
      reports: () => true,
      swapSources: () => CONTINUED,
      restartsConversation: (agent, given) => {
        asked.push([agent, given]);
        return given.facts.originator === "tui";
      },
    });
    owner.recordBinding("pane-1", "4021");

    expect(owner.judge(report({ sessionId: "s-2", facts: { originator: "tui" } }))).toEqual({
      accepted: true,
    });
    expect(asked).toEqual([["claude", { source: "startup", facts: { originator: "tui" } }]]);
    // The agent's "no" keeps the teammate refusal...
    expect(owner.judge(report({ sessionId: "s-3", facts: { originator: "exec" } }))).toEqual({
      accepted: false,
      refusal: "second-startup",
    });
    // ...and its "yes" never waives the process rule.
    expect(
      owner.judge(report({ sessionId: "s-4", reporter: "9137", facts: { originator: "tui" } })),
    ).toEqual({ accepted: false, refusal: "foreign-process" });
  });

  it("reads an agent whose word throws as having said no", () => {
    // Its contribution is a plugin's code; a throw there costs the binding
    // nothing but the agent's word.
    const owner = createPaneAttribution({
      workspaces: () => workspaces,
      reports: () => true,
      swapSources: () => CONTINUED,
      restartsConversation: () => {
        throw new Error("plugin bug");
      },
    });
    owner.recordBinding("pane-1", "4021");
    expect(owner.judge(report({ sessionId: "s-2" }))).toEqual({
      accepted: false,
      refusal: "second-startup",
    });
  });

  it("keeps the pin a report that cannot name its process would erase", () => {
    // The four-step theft this guards: pin 4021 · the pane's own agent
    // rebinds after a `ps` failure (no reporter, so the process rule cannot
    // speak) · a nested run rebinds and becomes the new pin · the pane's own
    // agent is refused as foreign for the rest of the generation.
    const owner = attribution();
    owner.recordBinding("pane-1", "4021");
    owner.recordBinding("pane-1", undefined);

    expect(owner.judge(report({ reporter: "9137" }))).toEqual({
      accepted: false,
      refusal: "foreign-process",
    });
    // And the consequence the pin exists for: the pane's OWN agent is still
    // admitted on the lanes — the half a continuation's verdict, accepted
    // whatever the pin holds, can no longer show.
    expect(owner.admitsReport("pane-1", "claude","4021")).toBe(true);
  });

  it("follows the pane's agent to the process it re-hosts its session in", () => {
    // Claude's answer to a full context window: fork the conversation into a
    // daemon-hosted process, new group. The continuation is accepted, the pin
    // moves with it — and BOTH lanes have to move, or the pane keeps its
    // identity while its usage and status stay refused.
    const owner = attribution();
    owner.recordBinding("pane-1", "22422");
    expect(
      owner.judge(report({ source: "fork", sessionId: "s-2", reporter: "920" })),
    ).toEqual({ accepted: true });
    owner.recordBinding("pane-1", "920");

    expect(owner.admitsReport("pane-1", "claude","920")).toBe(true);
    // The process it left speaks for nothing now: whatever still runs there is
    // no longer the conversation this pane is having.
    expect(owner.admitsReport("pane-1", "claude","22422")).toBe(false);
    // A fresh session from a third process is still somebody else's.
    expect(owner.judge(report({ reporter: "9137" }))).toEqual({
      accepted: false,
      refusal: "foreign-process",
    });
  });

  it("does not adopt a process a later report names when the first could not", () => {
    // Nothing distinguishes "the agent could not name itself, then could"
    // from "the agent could not, and something else answered instead", so a
    // generation that started blind stays blind rather than pinning to a
    // process it cannot vouch for.
    const owner = attribution();
    owner.recordBinding("pane-1", undefined);
    owner.recordBinding("pane-1", "9137");

    // Asked where the pin actually speaks. A continuation is accepted whatever
    // the pin says, so it can no longer show this: blind admits every process
    // on the report lanes, while an adopted 9137 would have locked out the
    // pane's own agent...
    expect(owner.admitsReport("pane-1", "claude","4021")).toBe(true);
    expect(owner.admitsReport("pane-1", "claude","9137")).toBe(true);
    // ...and a fresh session is then refused for the GENERATION, which is the
    // rule that has something to say, rather than for its process.
    expect(owner.judge(report({ reporter: "4021" }))).toEqual({
      accepted: false,
      refusal: "second-startup",
    });
  });

  it("re-opens the door when the pane's process retires", () => {
    // The one thing a paneLifecycle.retire spy cannot show: that retiring
    // actually lets the pane's NEXT process bind, rather than leaving it
    // refusing its own agent for the rest of the session.
    const owner = attribution();
    owner.recordBinding("pane-1", "4021");
    expect(owner.judge(report({ reporter: "9137" }))).toEqual({
      accepted: false,
      refusal: "foreign-process",
    });

    owner.retire("pane-1");
    expect(owner.judge(report({ reporter: "9137" }))).toEqual({
      accepted: true,
    });
  });

  it("forgets panes the deck no longer holds, and keeps the ones it does", () => {
    const owner = attribution();
    owner.recordBinding("pane-1", "4021");
    owner.forget(new Set(["pane-2"]));
    // Forgotten: a fresh session from a different process is its own again.
    expect(owner.judge(report({ reporter: "9137" }))).toEqual({
      accepted: true,
    });

    owner.recordBinding("pane-1", "4021");
    owner.forget(new Set(["pane-1", "pane-2"]));
    expect(owner.judge(report({ reporter: "9137" }))).toEqual({
      accepted: false,
      refusal: "foreign-process",
    });
  });

  it("reads a pane's agent through the catalog's default, not the raw field", () => {
    // `pane-2` has no recorded type, so it RUNS the default agent and arms
    // its reporter under that name. Reading the field raw would refuse every
    // report such a pane makes — binding, usage and status alike.
    const owner = attribution();
    expect(owner.judge(report({ paneId: "pane-2" }))).toEqual({
      accepted: true,
    });
    expect(owner.admitsReport("pane-2", "claude","4021")).toBe(true);
  });

  it("admits a report only from the pane's own agent, while the pane holds a plan that reports", () => {
    let current = workspaces;
    const owner = createPaneAttribution({ workspaces: () => current, reports: () => true, swapSources: () => CONTINUED });
    expect(owner.admitsReport("pane-1", "claude", "4021")).toBe(true);
    expect(owner.admitsReport("pane-1", "kimi", "4021")).toBe(false);
    expect(owner.admitsReport("pane-1", undefined, "4021")).toBe(false);
    // A pane the deck no longer holds has no agent to speak for.
    expect(owner.admitsReport("pane-gone", "claude", "4021")).toBe(false);
    // The same pane id now runs another agent.
    current = workspaces.map((ws) => ({
      ...ws, panes: ws.panes.map((pane) => pane.id === "pane-1" ? { ...pane, agentType: "kimi" } : pane),
    }));
    expect(owner.admitsReport("pane-1", "claude", "4021")).toBe(false);
    expect(owner.admitsReport("pane-1", "kimi", "4021")).toBe(true);
    // A teardown retired the plan before stopping the process: the door still
    // takes what that process says, and the pane takes none of it.
    const retired = createPaneAttribution({ workspaces: () => workspaces, reports: () => false, swapSources: () => CONTINUED });
    expect(retired.admitsReport("pane-1", "claude", "4021")).toBe(false);
    expect(retired.judge(report())).toEqual({ accepted: false, refusal: "no-plan" });
  });

  it("refuses a report from a process the pane's generation is not pinned to", () => {
    // The lane the identity rule does not cover: a nested run refused a
    // binding still runs in the pane's terminal and names the pane's own
    // agent, and its statusline would otherwise write this pane's usage and
    // context.
    const owner = attribution();
    owner.recordBinding("pane-1", "4021");
    expect(owner.admitsReport("pane-1", "claude","9137")).toBe(false);
    expect(owner.admitsReport("pane-1", "claude","4021")).toBe(true);
    // Before anything bound, and from a reporter that cannot name itself,
    // the pin has nothing to say and the other two rules decide alone.
    expect(owner.admitsReport("pane-2", "claude","9137")).toBe(true);
    expect(owner.admitsReport("pane-1", "claude",undefined)).toBe(true);
  });
});

describe("pane attribution — companions", () => {
  it("counts a companion only for the process the pane is pinned to", () => {
    const a = attribution();
    a.recordCompanion("pane-1", "4021");
    // Not bound yet: nothing to read it against.
    expect(a.hasCompanion("pane-1")).toBe(false);
    a.recordBinding("pane-1", "4021");
    expect(a.hasCompanion("pane-1")).toBe(true);
    // The conversation moved to another process (claude's daemon): the old
    // hello says nothing about the new one.
    a.recordBinding("pane-1", "5000");
    expect(a.hasCompanion("pane-1")).toBe(false);
  });

  it("tells its readers when a hello or a retirement changes the answer, once", () => {
    const a = attribution();
    const told: string[] = [];
    a.subscribeCompanions((paneId) => told.push(paneId));
    a.recordBinding("pane-1", "4021");
    a.recordCompanion("pane-1", "4021");
    a.recordCompanion("pane-1", "4021");
    expect(told).toEqual(["pane-1"]);
    a.retire("pane-1");
    expect(a.hasCompanion("pane-1")).toBe(false);
    expect(told).toEqual(["pane-1", "pane-1"]);
  });

  it("forgets panes that left the deck", () => {
    const a = attribution();
    a.recordBinding("pane-1", "4021");
    a.recordCompanion("pane-1", "4021");
    a.forget(new Set());
    a.recordBinding("pane-1", "4021");
    expect(a.hasCompanion("pane-1")).toBe(false);
  });
});

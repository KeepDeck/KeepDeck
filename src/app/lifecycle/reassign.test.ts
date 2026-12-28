import { afterEach, describe, expect, it, vi } from "vitest";
import type { StartView } from "../../ipc/generated/lifecycle/StartView";
import type { AcceptedBinding } from "../sessionBinding";
import type { PaneSessionState } from "../ptyManager";
import type { PaneActivity } from "../../domain/status";
import { createAssignmentPort } from "./reassign";

const change = {
  kind: "reassign" as const, workspace: "w", pane: "p",
  assignment: { caller: "lead", from: "impl-1", fromRoleId: null, role: "reviewer", terminal: 7, activity: "done" as const },
};

function setup() {
  let binding = (_event: AcceptedBinding) => {};
  const view: StartView = {
    run: 42, status: { kind: "running" }, cause: "running", actions: { canWake: false, canStop: true, restart: null, suspendBlock: null }, missingDir: null,
    failedBuild: null, wakeFailed: null, occupied: null, permit: null,
  };
  const facts: { process: PaneSessionState; activity?: PaneActivity } = {
    process: { kind: "live", session: 7 }, activity: { state: "done", at: 1, interrupted: false },
  };
  const unbind = vi.fn();
  const send = vi.fn(async () => ({
    kind: "answered" as const,
    answer: { kind: "accepted" as const, op: 42, minted: { workspace: null, team: null, panes: [] } },
  }));
  const port = createAssignmentPort({
    state: () => facts.process, activity: () => facts.activity, view: () => view,
    onBound: (take) => { binding = take; return unbind; },
    subscribe: () => () => {}, send,
  });
  const bind = (terminalId: number) => binding({ paneId: "p", terminalId, sessionId: "session" });
  return { port, view, facts, bind, unbind, send };
}

afterEach(() => { vi.useRealTimers(); });

describe("confirming a change of role", () => {
  it("never stops a busy, unobserved, starting or replaced process", async () => {
    const h = setup();
    h.facts.activity = { state: "working", since: 9 };
    expect(await h.port.assign(change)).toBe("refused");
    delete h.facts.activity;
    expect(await h.port.assign(change)).toBe("refused");
    h.facts.process = { kind: "starting" };
    expect(await h.port.assign(change)).toBe("refused");
    h.facts.process = { kind: "live", session: 8 };
    h.facts.activity = { state: "ready", since: 1 };
    expect(await h.port.assign(change)).toBe("refused");
    expect(h.send).not.toHaveBeenCalled();
  });

  it("accepts a binding received before the lifecycle answer only for the new terminal and run", async () => {
    const h = setup();
    const result = h.port.assign(change);
    h.facts.process = { kind: "live", session: 8 };
    h.bind(8);
    expect(await result).toBe("running");
    expect(h.unbind).toHaveBeenCalledOnce();
  });

  it("reports an unconfirmed start when only the old launch is known", async () => {
    vi.useFakeTimers();
    for (const [run, terminal] of [[42, 7], [41, 8]]) {
      const h = setup();
      h.view.run = run;
      const result = h.port.assign(change);
      h.facts.process = { kind: "live", session: 8 };
      h.bind(terminal);
      await vi.advanceTimersByTimeAsync(2500);
      expect(await result).toBe("starting");
      expect(h.unbind).toHaveBeenCalledOnce();
    }
  });

  it("does not confirm the previous conversation under a new terminal", async () => {
    vi.useFakeTimers();
    const h = setup();
    const result = h.port.assign(change, "session");
    h.facts.process = { kind: "live", session: 8 };
    h.bind(8);
    await vi.advanceTimersByTimeAsync(2500);
    expect(await result).toBe("starting");
  });

  it("reports a failed launch separately from a saved assignment", async () => {
    const h = setup();
    h.view.status = { kind: "failed-to-start" };
    h.view.cause = "failed";
    expect(await h.port.assign(change)).toBe("failed");
  });
});

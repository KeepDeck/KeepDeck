import { describe, expect, it } from "vitest";
import { startFailureText } from "./lifecycleWords";
import { paneExitView, type PaneExitInput, type PaneExitView } from "./paneExitView";

const exited: PaneExitInput = {
  ended: { kind: "exited", code: 1 },
  occupied: null,
  idle: false,
  unavailable: false,
  canStart: true, canStartFresh: false,
  restart: { restarting: false, failed: false, refusal: null },
  canLeave: true,
};

const view = (over: Partial<PaneExitInput>) => paneExitView({ ...exited, ...over });
const shown = (over: Partial<PaneExitInput>): PaneExitView => {
  const strip = view(over);
  if (!strip) throw new Error("no strip");
  return strip;
};
const labels = (strip: PaneExitView) => strip.actions.map((action) => action.label);

describe("paneExitView — whether there is a strip", () => {
  it("keeps the explicit fresh choice after leaving an occupied session or losing a binding", () => {
    const onlyFresh = { canStart: false, canStartFresh: true };
    expect(labels(shown(onlyFresh))).toEqual(["Start new session"]);
    expect(labels(shown({ ...onlyFresh, needsChoice: true, ended: null }))).toEqual(["Start new session"]);
    expect(labels(shown({ canStart: true, canStartFresh: false }))).toEqual(["Start agent"]);
  });

  it("is none while the program runs, or never ran", () => {
    expect(view({ ended: null })).toBeNull();
    expect(view({ ended: null, occupied: { registry: "live", name: null } })).toBeNull();
  });

  it("is none on a stopped or unavailable pane, whose card already says why nothing runs", () => {
    expect(view({ idle: true })).toBeNull();
    expect(view({ unavailable: true })).toBeNull();
  });

  it("says a conversation held outside the pane whatever its body shows", () => {
    const occupied = { registry: "live" as const, name: null };
    expect(shown({ occupied, idle: true }).title).toBe("This conversation runs in the background");
    expect(shown({ occupied, unavailable: true }).title).toBe("This conversation runs in the background");
  });
});

describe("paneExitView — an ended program", () => {
  it("says how it ended: the exit code, terminated, or why it did not start", () => {
    expect(shown({}).title).toBe("Agent exited");
    expect(shown({}).detail).toBe("exit code 1");
    expect(shown({ ended: { kind: "exited", code: 0 } }).detail).toBe("exit code 0");
    expect(shown({ ended: { kind: "exited", code: null } }).detail).toBe("terminated");
    const failed = shown({ ended: { kind: "failed", message: "spawn codex: ENOENT" } });
    expect(failed.title).toBe("Agent didn't start");
    expect(failed.detail).toBe("spawn codex: ENOENT");
    expect(shown({ ended: { kind: "failed", message: "model-choice-not-carried" } }).detail).toBe(startFailureText("model-choice-not-carried"));
  });

  it("restarts fresh when there is no session to come back to", () => {
    expect(shown({}).actions).toEqual([
      { act: { kind: "restart", mode: "start" }, label: "Start agent", tone: "primary", disabled: false },
    ]);
  });

  it("resumes the session, and offers a fresh one beside it", () => {
    expect(shown({ canStartFresh: true }).actions).toEqual([
      { act: { kind: "restart", mode: "start" }, label: "Start agent", tone: "primary", disabled: false },
      { act: { kind: "restart", mode: "fresh" }, label: "Start new session", tone: "secondary", disabled: false },
    ]);
  });

  it("holds both choices while a restart is in flight", () => {
    const strip = shown({ canStartFresh: true, restart: { restarting: true, failed: false, refusal: null } });
    expect(labels(strip)).toEqual(["Starting…", "Start new session"]);
    expect(strip.actions.every((action) => action.disabled)).toBe(true);
  });

  it("says a restart that failed and the machine's refusal", () => {
    expect(shown({}).alerts).toEqual([]);
    expect(shown({ restart: { restarting: false, failed: true, refusal: null } }).alerts).toEqual(["Start failed"]);
    expect(shown({ restart: { restarting: false, failed: false, refusal: "The pane is closing" } }).alerts).toEqual([
      "The pane is closing",
    ]);
  });

  it("offers no restart, and says none, where the pane has none", () => {
    const strip = shown({ restart: null, canStartFresh: true });
    expect(strip.actions).toEqual([]);
    expect(strip.alerts).toEqual([]);
  });
});

describe("paneExitView — a conversation held outside the pane", () => {
  it("names the live agent's conversation and offers a fork, then leaving it", () => {
    const strip = shown({ occupied: { registry: "live", name: "Fix the build" } });
    expect(strip.detail).toBe("“Fix the build” is held by a live agent outside this pane.");
    expect(strip.actions).toEqual([
      { act: { kind: "fork" }, label: "Fork a copy", tone: "primary", disabled: false },
      { act: { kind: "leave" }, label: "Leave it", tone: "secondary", disabled: false },
    ]);
    expect(shown({ occupied: { registry: "live", name: null } }).detail).toBe(
      "It is held by a live agent outside this pane.",
    );
  });

  it("is worded honestly when the registry could not say, and erases nothing", () => {
    const strip = shown({ occupied: { registry: "unknown", name: "Fix the build" } });
    expect(strip.title).toBe("This conversation may still run in the background");
    expect(strip.detail).toBe("Its agent could not be reached to say either way — nothing was erased.");
  });

  it("offers no restart, and leaving only where it can be let go", () => {
    const occupied = { registry: "live" as const, name: null };
    expect(labels(shown({ occupied, canStartFresh: true }))).toEqual(["Fork a copy", "Leave it"]);
    expect(labels(shown({ occupied, canLeave: false }))).toEqual(["Fork a copy"]);
    expect(shown({ occupied, restart: { restarting: false, failed: true, refusal: "no" } }).alerts).toEqual([]);
  });
});

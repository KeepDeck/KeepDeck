import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Workspace } from "../domain/deck";
import { createWorkspaceInstance, UNMINTED_INSTANCE } from "../domain/workspaceInstance";
import {
  initActivityNotifications,
  initUnconnectedLaunchNotifications,
  initUpdateNotifications,
  type PanePlansPort,
  notifyAgentCrashed,
  notifyAgentSpawnFailed,
  pluginNotificationSource,
  resetUpdateNotifications,
} from "./notificationProducers";
import { createAgentStatusTracker } from "./agentStatusTracker";
import { startFailureText } from "../presentation/lifecycleWords";
import { maybeRecord, statusEdge } from "../testing/values.test-support";

const center = vi.hoisted(() => ({
  notify: vi.fn(),
}));

/** The input of the notify call #i — for assertions on the WHOLE shape
 * (objectContaining cannot see a key that must be ABSENT). */
const callArg = (i: number): Record<string, unknown> | undefined =>
  maybeRecord(center.notify.mock.calls[i]?.[0]);
vi.mock("./notificationCenter", () => center);

const settings = vi.hoisted(() => ({
  enabled: true,
}));
vi.mock("./settingsManager", () => ({
  getSettings: () => ({
    notifications: { enabled: settings.enabled, mode: "system-and-app", mutedPlugins: [] },
  }),
}));

const updates = vi.hoisted(() => {
  const listeners = new Set<() => void>();
  return {
    state: { phase: "idle", version: null as string | null },
    subscribeUpdates: (listener: () => void) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    getUpdateState: () => updates.state,
    fire(phase: string, version: string | null) {
      updates.state = { phase, version };
      for (const listener of [...listeners]) listener();
    },
  };
});
vi.mock("./updateManager", () => ({
  subscribeUpdates: updates.subscribeUpdates,
  getUpdateState: updates.getUpdateState,
}));

const agents = [
  {
    id: "claude",
    label: "Claude",
    command: "claude",
    features: [],
    installed: true,
    path: null,
  },
];
const workspaceInstance = createWorkspaceInstance();

function deckWith(paneName?: string): Workspace[] {
  return [
    {
      id: "ws-1",
      instance: workspaceInstance,
      name: "Alpha",
      folders: [{ id: "root", path: "/repo" }],
      worktreeBaseDir: null,
      teams: [{ id: "team-1", name: "Alpha", location: { kind: "attached", cwd: "/repo" } }],
      panes: [
        {
          id: "pane-1",
          agentType: "claude",
          team: { roleId: null, teamId: "team-1", role: "lead" },
          ...(paneName !== undefined ? { name: paneName } : {}),
        },
      ],
    },
  ];
}

describe("unconnected launch notices", () => {
  beforeEach(() => center.notify.mockClear());

  /** A plan cache the test writes: one plan per pane, announced on change. */
  const plansOf = () => {
    const listeners = new Set<() => void>();
    const plans = new Map<string, ReturnType<PanePlansPort["peek"]>>();
    const port: PanePlansPort = {
      subscribe: (listener) => {
        listeners.add(listener);
        return () => listeners.delete(listener);
      },
      peek: (paneId) => plans.get(paneId),
    };
    const set = (paneId: string, plan: ReturnType<PanePlansPort["peek"]>) => {
      plans.set(paneId, plan);
      for (const listener of [...listeners]) listener();
    };
    return { port, set };
  };

  it("announces a launch without KeepDeck's setup once, with its cause, tagged by the pane", () => {
    const { port, set } = plansOf();
    const stop = initUnconnectedLaunchNotifications(port, () => ({ workspaces: deckWith(), agents }));
    const bare = { unconnected: { cause: "plan-failed", error: "boom" } } as const;
    set("pane-1", bare);
    set("pane-1", bare);
    expect(center.notify).toHaveBeenCalledTimes(1);
    expect(center.notify).toHaveBeenCalledWith({
      title: "Claude 1 — not connected to KeepDeck",
      body: "KeepDeck could not set this agent up: boom. KeepDeck's tools, status, mail and resume won't work until the agent restarts. · Alpha",
      severity: "error",
      source: {
        type: "pane",
        workspace: { id: "ws-1", instance: workspaceInstance },
        paneId: "pane-1",
      },
      tag: "pane:pane-1:unconnected",
    });
    // A restart that fails the same way is a new launch: announced again,
    // and its tag replaces the entry rather than stacking a second.
    set("pane-1", { unconnected: { cause: "plan-failed", error: "boom" } });
    expect(center.notify).toHaveBeenCalledTimes(2);
    stop();
  });

  it("says nothing for a connected launch", () => {
    const { port, set } = plansOf();
    const stop = initUnconnectedLaunchNotifications(port, () => ({ workspaces: deckWith(), agents }));
    set("pane-1", {});
    expect(center.notify).not.toHaveBeenCalled();
    stop();
  });
});

describe("pane producers", () => {
  beforeEach(() => center.notify.mockClear());

  it("crash: titles by the pane's display title, tags by the pane", () => {
    notifyAgentCrashed(deckWith(), "ws-1", "pane-1", 137, agents);
    expect(center.notify).toHaveBeenCalledWith({
      title: "Claude 1 crashed",
      body: "Exit code 137 · Alpha",
      severity: "error",
      source: {
        type: "pane",
        workspace: { id: "ws-1", instance: workspaceInstance },
        paneId: "pane-1",
      },
      tag: "pane:pane-1:crash",
    });
  });

  it("crash: a null code reads as terminated; manual names win the title", () => {
    notifyAgentCrashed(deckWith("builder"), "ws-1", "pane-1", null, agents);
    expect(center.notify).toHaveBeenCalledWith(
      expect.objectContaining({
        title: "builder crashed",
        body: "Terminated · Alpha",
      }),
    );
  });

  it("crash: silent when the pane is already gone", () => {
    notifyAgentCrashed(deckWith(), "ws-1", "missing", 1, agents);
    notifyAgentCrashed([], "ws-1", "pane-1", 1, agents);
    expect(center.notify).not.toHaveBeenCalled();
  });

  it("spawn failure carries the message", () => {
    notifyAgentSpawnFailed(deckWith(), "ws-1", "pane-1", "ENOENT", agents);
    expect(center.notify).toHaveBeenCalledWith(
      expect.objectContaining({
        title: "Claude 1 failed to start",
        body: "ENOENT · Alpha",
        tag: "pane:pane-1:spawn",
      }),
    );
    notifyAgentSpawnFailed(deckWith(), "ws-1", "pane-1", "model-choice-not-carried", agents);
    expect(center.notify).toHaveBeenLastCalledWith(
      expect.objectContaining({ body: `${startFailureText("model-choice-not-carried")} · Alpha` }),
    );
  });
});

describe("plugin notification source", () => {
  it("captures the current workspace lifetime", () => {
    expect(
      pluginNotificationSource(
        "git",
        { id: "ws-1", instance: workspaceInstance },
        "changes",
      ),
    ).toEqual({
      type: "plugin",
      pluginId: "git",
      workspace: { id: "ws-1", instance: workspaceInstance },
      viewId: "changes",
    });
  });

  it("carries a lifetime this app never minted as one that names nothing", () => {
    expect(
      pluginNotificationSource("git", { id: "ws-1", instance: "forged" }).workspace,
    ).toEqual({ id: "ws-1", instance: UNMINTED_INSTANCE });
  });

  it("preserves a stale lifetime instead of resolving by reusable id", () => {
    expect(
      pluginNotificationSource("git", {
        id: "ws-1",
        instance: workspaceInstance,
      }),
    ).toEqual({
      type: "plugin",
      pluginId: "git",
      workspace: { id: "ws-1", instance: workspaceInstance },
    });
  });
});

describe("update producer", () => {
  beforeEach(() => {
    center.notify.mockClear();
    settings.enabled = true;
    resetUpdateNotifications();
  });

  it("a version found while notifications are off is announced after re-enabling", () => {
    const stop = initUpdateNotifications();
    settings.enabled = false;
    updates.fire("available", "1.2.3");
    expect(center.notify).not.toHaveBeenCalled();

    // Re-enabled: the version was NOT burned as announced — the next check
    // (periodic or manual) surfaces it.
    settings.enabled = true;
    updates.fire("available", "1.2.3");
    expect(center.notify).toHaveBeenCalledTimes(1);
    stop();
  });

  it("announces a found version once across repeated checks", () => {
    const stop = initUpdateNotifications();
    updates.fire("available", "1.2.3");
    updates.fire("idle", null); // dismissed
    updates.fire("available", "1.2.3"); // 4-hourly re-check finds it again
    expect(center.notify).toHaveBeenCalledTimes(1);
    expect(center.notify).toHaveBeenCalledWith(
      expect.objectContaining({
        title: "KeepDeck 1.2.3 is available",
        source: { type: "app" },
        tag: "app:update",
      }),
    );
    stop();
  });

  it("a newer version is news again", () => {
    const stop = initUpdateNotifications();
    updates.fire("available", "1.2.3");
    updates.fire("available", "1.3.0");
    expect(center.notify).toHaveBeenCalledTimes(2);
    stop();
  });

  it("ignores every other phase", () => {
    const stop = initUpdateNotifications();
    updates.fire("checking", null);
    updates.fire("downloading", "1.2.3");
    expect(center.notify).not.toHaveBeenCalled();
    stop();
  });
});

describe("activity notifications", () => {
  const edgeNormalizer = (payload: unknown) =>
    statusEdge(payload);
  let tracker: ReturnType<typeof createAgentStatusTracker>;
  let stop: () => void;

  beforeEach(() => {
    center.notify.mockClear();
    // The factory's whole point: each test builds its own tracker.
    tracker = createAgentStatusTracker();
    tracker.registerNormalizer("claude", edgeNormalizer);
    stop = initActivityNotifications(tracker, () => ({
      workspaces: deckWith(),
      agents,
    }));
  });

  afterEach(() => stop());

  const edge = (e: Record<string, unknown>) =>
    tracker.report("pane-1", { agent: "claude", edge: e });

  it("announces a wait once; a re-assert is silent, a changed question is its own entry", () => {
    edge({ kind: "waiting", at: 100, reason: "permission" });
    expect(center.notify).toHaveBeenCalledWith({
      title: "Claude 1 — needs approval",
      body: "Alpha",
      severity: "warning",
      source: {
        type: "pane",
        workspace: { id: "ws-1", instance: workspaceInstance },
        paneId: "pane-1",
      },
    });
    // Same question again (claude's idle nudge repeats): nothing to say.
    edge({ kind: "waiting", at: 200, reason: "permission" });
    expect(center.notify).toHaveBeenCalledTimes(1);
    // A DIFFERENT question announces as its own dated entry — the history
    // keeps both questions, so no tag and no replacement.
    edge({ kind: "waiting", at: 300, reason: "question" });
    expect(center.notify).toHaveBeenCalledTimes(2);
    expect(center.notify).toHaveBeenLastCalledWith(
      expect.objectContaining({
        title: "Claude 1 — needs your input",
      }),
    );
    expect(callArg(1)?.tag).toBeUndefined();
  });

  it("announces a finished turn, but never one the user cut themselves", () => {
    edge({ kind: "turn-start", at: 100 });
    edge({ kind: "turn-end", at: 200 });
    expect(center.notify).toHaveBeenCalledWith(
      expect.objectContaining({
        title: "Claude 1 finished",
        body: "Alpha",
      }),
    );
    // Every activity branch appends history — none of them may carry a
    // tag, or the entries would start replacing each other again.
    expect(callArg(0)?.tag).toBeUndefined();

    center.notify.mockClear();
    edge({ kind: "turn-start", at: 300 });
    edge({ kind: "interrupted", at: 400 });
    expect(center.notify).not.toHaveBeenCalled();
  });

  it("a done with no running turn behind it announces nothing", () => {
    edge({ kind: "turn-end", at: 100 });
    expect(center.notify).not.toHaveBeenCalled();
  });

  it("an answered wait announces nothing — the dated entry stands as history", () => {
    edge({ kind: "waiting", at: 100, reason: "permission" });
    expect(center.notify).toHaveBeenCalledTimes(1);
    // Resumed turn: the wait is a past fact now, not a lie to withdraw.
    edge({ kind: "resumed", at: 200 });
    expect(center.notify).toHaveBeenCalledTimes(1);

    // The user's own interrupt cutting a wait is equally silent.
    edge({ kind: "waiting", at: 300, reason: "question" });
    edge({ kind: "interrupted", at: 400 });
    expect(center.notify).toHaveBeenCalledTimes(2);
  });

  it("a pane leaving the store announces nothing — its entries are history", () => {
    edge({ kind: "waiting", at: 100, reason: "permission" });
    expect(center.notify).toHaveBeenCalledTimes(1);
    // The pane's process retires (suspend/close/crash): nothing to say; the
    // standing entries keep their dates.
    tracker.clear("pane-1");
    expect(center.notify).toHaveBeenCalledTimes(1);
  });

  it("a wait that ends in an announcement adds an entry, never withdraws one", () => {
    edge({ kind: "waiting", at: 100, reason: "permission" });
    edge({ kind: "turn-end", at: 200 });
    expect(center.notify).toHaveBeenCalledTimes(2);
    expect(center.notify).toHaveBeenLastCalledWith(
      expect.objectContaining({
        title: "Claude 1 finished",
      }),
    );
  });

  it("clarifies the same terminal error without another notification", () => {
    edge({ kind: "turn-start", at: 100 });
    center.notify.mockClear();
    edge({ kind: "turn-failed", at: 300, error: "unknown" });
    edge({ kind: "turn-failed", at: 250, error: "APIError", httpStatus: 429 });
    expect(tracker.getSnapshot().panes.get("pane-1")).toEqual({
      state: "failed", at: 300, error: "APIError", httpStatus: 429,
    });
    expect(center.notify).toHaveBeenCalledTimes(1);
  });

  it("announces a failed turn with its prose", () => {
    edge({ kind: "turn-start", at: 100 });
    center.notify.mockClear();
    edge({
      kind: "turn-failed",
      at: 200,
      error: "rate_limit",
      detail: "Weekly limit reached",
    });
    expect(center.notify).toHaveBeenCalledWith(
      expect.objectContaining({
        title: "Claude 1 — rate limited",
        body: "Weekly limit reached · Alpha",
        severity: "error",
      }),
    );
    expect(callArg(0)?.tag).toBeUndefined();
  });

  it("stays silent for a pane the deck no longer names", () => {
    stop();
    stop = initActivityNotifications(tracker, () => ({
      workspaces: [],
      agents,
    }));
    edge({ kind: "waiting", at: 100, reason: "permission" });
    expect(center.notify).not.toHaveBeenCalled();
  });
});

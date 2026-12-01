import { describe, expect, it } from "vitest";
import {
  paneBlock,
  paneCanPark,
  paneCanSuspend,
  paneHasProcess,
  paneIdleIsDurable,
  idleReadsAsStopped,
  paneSuspendBlock,
  paneSuspendRefusal,
  paneResumeBlock,
  paneResumeSessionId,
  paneSessionHandle,
  paneWakeOrigin,
  paneWakesAutomatically,
  sessionClaimant,
  type Pane,
} from ".";
import type { Workspace } from "../workspaces";
import { createWorkspaceInstance } from "../../workspaceInstance";

/** A workspace whose one team is still creating its directory, and that
 * team's member: the pane's own record says nothing about the create. */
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
const creatingMember: Pane = { id: "p", agentType: "claude", team: { roleId: null, teamId: "team-1", role: "lead" } };
/** A workspace with only its root team, and a seat on it: where every agent
 * that is not on a team of its own runs. */
const root = { teams: [{ id: "team-r", name: "root", location: { kind: "attached" as const, cwd: "/repo" } }] };
const ON_ROOT = { roleId: null, teamId: "team-r", role: "p" };

describe("paneHasProcess", () => {
  it("false for every reason a pane has none, true only for a plain pane", () => {
    expect(paneHasProcess(root, { id: "p", agentType: "claude", team: ON_ROOT })).toBe(true);
    // Exited is still "has a process" to the model: the marker is runtime
    // state the durable shape deliberately doesn't carry.
    expect(paneHasProcess(root, { id: "p", agentType: "claude", team: ON_ROOT, session: { id: "s", boundAt: "t" } })).toBe(
      true,
    );
    // Every idle reason, including the one on its way UP — a rising pane has
    // no session YET, which is what the telemetry lanes need to know.
    expect(paneHasProcess(root, { id: "p", agentType: "claude", team: ON_ROOT, idle: { reason: "parked" } })).toBe(false);
    expect(
      paneHasProcess(root, { id: "p", agentType: "claude", team: ON_ROOT, idle: { reason: "suspended", at: "t" } }),
    ).toBe(false);
    expect(
      paneHasProcess(root, { id: "p", agentType: "claude", team: ON_ROOT, idle: { reason: "waking", origin: "manual" } }),
    ).toBe(false);
    // The half the limits poller used to drop: mid-create, never ran.
    expect(paneHasProcess(creating, creatingMember)).toBe(false);
  });
});

describe("paneSuspendRefusal — the one decision a single and a team's Suspend ask", () => {
  const live: Pane = { id: "p", agentType: "claude", team: ON_ROOT };
  const parked: Pane = { ...live, idle: { reason: "parked" } };
  const remote: Pane = { ...live, location: { kind: "remote", endpoint: "ssh://box" } };
  const reaping = { blocked: false, suspending: true };
  const free = { blocked: false, suspending: false };

  it("refuses a pane another suspend is still reaping BEFORE any block — it may be rising again", () => {
    expect(paneSuspendRefusal(root,{ ...live, idle: { reason: "waking", origin: "manual" } }, reaping)).toBe("in-flight");
    expect(paneSuspendRefusal(root,parked, reaping)).toBe("in-flight");
    expect(paneSuspendRefusal(root,remote, reaping)).toBe("in-flight");
    expect(paneSuspendRefusal(creating, creatingMember, reaping)).toBe("in-flight");
  });

  it("is otherwise the pane's own block, or nothing", () => {
    expect(paneSuspendRefusal(root,parked, free)).toBe("stopped");
    // The sweep's folder verdict on a pane it was waking: going nowhere.
    expect(paneSuspendRefusal(root,{ ...live, idle: { reason: "waking", origin: "restore" } }, { blocked: true, suspending: false })).toBe("stopped");
    expect(paneSuspendRefusal(root,remote, free)).toBe("remote");
    expect(paneSuspendRefusal(creating, creatingMember, free)).toBe("provisioning");
    expect(paneSuspendRefusal(root,live, free)).toBeNull();
  });
});

describe("paneCanSuspend", () => {
  it("true for a running pane, and for one whose process already exited", () => {
    // Exit is runtime state the durable model doesn't carry, so an exited pane
    // is indistinguishable here — deliberately: parking a dead agent is
    // meaningful, its card just becomes the honest stopped one.
    expect(paneCanSuspend(root, { id: "p", agentType: "claude", team: ON_ROOT }, false)).toBe(true);
    expect(
      paneCanSuspend(root, { id: "p", agentType: "claude", team: ON_ROOT, session: { id: "s", boundAt: "t" } }, false),
    ).toBe(true);
  });

  it("false only for a pane already STAYING down", () => {
    expect(paneCanSuspend(root, { id: "p", agentType: "claude", team: ON_ROOT, idle: { reason: "parked" } }, false)).toBe(
      false,
    );
    expect(
      paneCanSuspend(root, { id: "p", agentType: "claude", team: ON_ROOT, idle: { reason: "suspended", at: "t" } }, false),
    ).toBe(false);
  });

  it("true for a pane on its way up — stopping it cancels the wake", () => {
    // Panes in a workspace the user isn't looking at stay `waking` until it is
    // activated; refusing them made those agents impossible to park.
    expect(
      paneCanSuspend(root,
        { id: "p", agentType: "claude", team: ON_ROOT, idle: { reason: "waking", origin: "restore" } },
        false,
      ),
    ).toBe(true);
    expect(
      paneCanSuspend(root,
        { id: "p", agentType: "claude", team: ON_ROOT, idle: { reason: "waking", origin: "manual" } },
        false,
      ),
    ).toBe(true);
  });

  it("names the reason it refuses, so every surface says the same thing", () => {
    expect(paneSuspendBlock(root, { id: "p", agentType: "claude", team: ON_ROOT }, false)).toBeNull();
    expect(paneSuspendBlock(root, { id: "p", agentType: "claude", team: ON_ROOT, idle: { reason: "parked" } }, false)).toBe(
      "stopped",
    );
    expect(paneSuspendBlock(creating, creatingMember, false)).toBe("provisioning");
    expect(
      paneSuspendBlock(root,
        { id: "p", agentType: "claude", team: ON_ROOT, location: { kind: "remote", endpoint: "ws://vps:4500" } },
        false,
      ),
    ).toBe("remote");
    // Precedence matters: it decides which sentence the user reads.
    expect(
      paneSuspendBlock(root,
        {
          id: "p",
          agentType: "claude",
          team: ON_ROOT,
          idle: { reason: "parked" },
          location: { kind: "remote", endpoint: "ws://vps:4500" },
        },
        false,
      ),
    ).toBe("stopped");
  });

  it("refuses a RISING pane once the sweep reports its folder gone", () => {
    // The block is runtime state the model can't see, so it arrives as an
    // argument — the same one `idleReadsAsStopped` takes, so the dialog, the
    // tile and the tray cannot disagree about which panes are dead.
    const rising = {
      id: "p",
      agentType: "claude",
      team: ON_ROOT,
      idle: { reason: "waking", origin: "restore" },
    } as const;
    expect(paneSuspendBlock(root, rising, false)).toBeNull();
    expect(paneSuspendBlock(root, rising, true)).toBe("stopped");
    // A LIVE pane is never stopped by a stale entry: it has no idle marker,
    // and a running agent is not "already stopped" whatever the map says.
    expect(paneSuspendBlock(root, { id: "p", agentType: "claude", team: ON_ROOT }, true)).toBeNull();
    // Already-down panes answer the same with or without a block — the
    // argument can only ADD a reason to refuse, never remove one.
    for (const idle of [
      { reason: "parked" },
      { reason: "suspended", at: "t" },
    ] as const) {
      expect(paneSuspendBlock(root, { id: "p", agentType: "claude", team: ON_ROOT, idle }, false)).toBe("stopped");
      expect(paneSuspendBlock(root, { id: "p", agentType: "claude", team: ON_ROOT, idle }, true)).toBe("stopped");
    }
  });

  it("false while the team's worktree create is in flight — no process to stop", () => {
    expect(paneCanSuspend(creating, creatingMember, false)).toBe(false);
  });

  it("false for a REMOTE pane — its conversation lives on the server", () => {
    expect(
      paneCanSuspend(root, { id: "p", agentType: "claude", team: ON_ROOT, location: { kind: "remote", endpoint: "ws://vps:4500" } }, false),
    ).toBe(false);
  });
});

describe("paneResumeBlock — the one reading behind a single Resume and a team's", () => {
  const AT = "2026-11-19T10:00:00.000Z";
  const parked: Pane = { id: "p", agentType: "claude", team: ON_ROOT, idle: { reason: "parked" } };
  const suspended: Pane = { id: "p", agentType: "claude", team: ON_ROOT, idle: { reason: "suspended", at: AT } };
  const live: Pane = { id: "p", agentType: "claude", team: ON_ROOT };
  const archived = { archived: { at: AT, phase: "archived" as const } };

  it("asks back a pane that is down — parked, suspended or rising — when its agent is there", () => {
    expect(paneResumeBlock(root,parked, true)).toBeNull();
    expect(paneResumeBlock(root,suspended, true)).toBeNull();
    expect(paneResumeBlock(root,{ ...live, idle: { reason: "waking", origin: "restore" } }, true)).toBeNull();
  });

  it("names why not, in the order the person needs it", () => {
    // An archived workspace outranks everything: restoring comes first.
    expect(paneResumeBlock(archived, live, false)).toBe("archived");
    // A directory still being created outranks "it is not down".
    expect(paneResumeBlock(creating, { ...creatingMember }, true)).toBe("provisioning");
    expect(paneResumeBlock(root,live, false)).toBe("running");
    expect(paneResumeBlock(root,parked, false)).toBe("unavailable");
  });
});

describe("paneIdleIsDurable", () => {
  it("names the one reason that reaches disk", () => {
    // Asked in two layers — the codec decides what to WRITE, the save
    // scheduler decides what may not wait for a debounce — and they were two
    // copies of one literal. A fifth durable reason added to the codec alone
    // would still be saved, but only on the timer, so a quit inside that
    // window would lose it.
    expect(paneIdleIsDurable({ reason: "suspended", at: "t" })).toBe(true);
    expect(paneIdleIsDurable({ reason: "parked" })).toBe(false);
    expect(paneIdleIsDurable({ reason: "waking", origin: "restore" })).toBe(false);
    expect(paneIdleIsDurable({ reason: "waking", origin: "manual" })).toBe(false);
    expect(paneIdleIsDurable(undefined)).toBe(false);
  });
});

describe("paneWakeOrigin / paneWakesAutomatically", () => {
  it("names WHO asked, and answers null when nobody is bringing the pane up", () => {
    // The accessor exists so the sweep never re-derives the origin with a
    // `: "restore"` fallback: that fallback would hand a future auto-waking
    // reason the one origin allowed to become a different conversation.
    expect(
      paneWakeOrigin({ id: "p", agentType: "claude", team: ON_ROOT, idle: { reason: "waking", origin: "restore" } }),
    ).toBe("restore");
    expect(
      paneWakeOrigin({ id: "p", agentType: "claude", team: ON_ROOT, idle: { reason: "waking", origin: "manual" } }),
    ).toBe("manual");
    expect(paneWakeOrigin({ id: "p", agentType: "claude", team: ON_ROOT, idle: { reason: "parked" } })).toBeNull();
    expect(
      paneWakeOrigin({ id: "p", agentType: "claude", team: ON_ROOT, idle: { reason: "suspended", at: "t" } }),
    ).toBeNull();
    expect(paneWakeOrigin({ id: "p", agentType: "claude", team: ON_ROOT })).toBeNull();
  });

  it("agrees with the predicate the sweep guards on", () => {
    for (const idle of [
      undefined,
      { reason: "waking", origin: "restore" },
      { reason: "waking", origin: "manual" },
      { reason: "parked" },
      { reason: "suspended", at: "t" },
    ] as const) {
      const pane = { id: "p", agentType: "claude" as const, team: ON_ROOT, ...(idle && { idle }) };
      expect(paneWakeOrigin(pane) !== null).toBe(paneWakesAutomatically(pane));
    }
  });

  it("a live pane is not the sweep's business", () => {
    expect(paneWakesAutomatically({ id: "p", agentType: "claude", team: ON_ROOT })).toBe(false);
    expect(paneWakesAutomatically({ id: "p", agentType: "claude", team: ON_ROOT, idle: { reason: "waking", origin: "restore" } })).toBe(
      true,
    );
    expect(
      paneWakesAutomatically({ id: "p", agentType: "claude", team: ON_ROOT, idle: { reason: "suspended", at: "t" } }),
    ).toBe(false);
  });
});

describe("idleReadsAsStopped", () => {
  it("true only when nothing is bringing the pane back on its own", () => {
    expect(idleReadsAsStopped(undefined, false)).toBe(false); // running
    expect(idleReadsAsStopped({ reason: "waking", origin: "restore" }, false)).toBe(false);
    expect(idleReadsAsStopped({ reason: "waking", origin: "manual" }, false)).toBe(false);
    expect(idleReadsAsStopped({ reason: "parked" }, false)).toBe(true);
    expect(idleReadsAsStopped({ reason: "suspended", at: "t" }, false)).toBe(true);
  });

  it("counts the sweep's gone-folder verdict as stopped too", () => {
    // A rising pane that will never rise. This is the whole reason the
    // predicate takes the verdict rather than deriving from the marker alone.
    expect(idleReadsAsStopped({ reason: "waking", origin: "restore" }, true)).toBe(true);
    // But a LIVE pane is not stopped by a stale entry.
    expect(idleReadsAsStopped(undefined, true)).toBe(false);
  });
});

describe("paneSessionHandle", () => {
  const ws: Workspace = {
    id: "ws-1",
    instance: createWorkspaceInstance(),
    name: "ws",
    cwd: "/repo",
    worktreeBaseDir: null,
    teams: [
      { id: "team-1", name: "api", location: { kind: "attached" as const, cwd: "/wt/a", branch: "kd/a" } },
      { id: "team-2", name: "making", location: { kind: "provisioning" as const, intent: { repo: "/repo", path: "/wt/b", index: 2 } } },
    ],
    panes: [],
  };

  it("is the pane's bound session where its team runs, as a continuation takes it", () => {
    expect(
      paneSessionHandle(ws, {
        id: "p",
        agentType: "codex",
        yolo: true,
        session: { id: "s-1", boundAt: "t" },
        team: { roleId: null, teamId: "team-1", role: "lead" },
      }),
    ).toEqual({ agent: "codex", sessionId: "s-1", cwd: "/wt/a", branch: "kd/a", yolo: true });
  });

  it("is null with nothing bound, or no directory yet to have run it in", () => {
    expect(paneSessionHandle(ws, { id: "p", agentType: "claude", team: { roleId: null, teamId: "team-1", role: "lead" } })).toBeNull();
    expect(
      paneSessionHandle(ws, { id: "p", agentType: "claude", team: { roleId: null, teamId: "team-2", role: "lead" }, session: { id: "s-1", boundAt: "t" } }),
    ).toBeNull();
  });
});

describe("paneResumeSessionId", () => {
  it("is the binding, or null when the pane would start fresh", () => {
    expect(
      paneResumeSessionId({ id: "p", agentType: "claude", team: ON_ROOT, session: { id: "s-1", boundAt: "t" } }),
    ).toBe("s-1");
    expect(paneResumeSessionId({ id: "p", agentType: "claude", team: ON_ROOT })).toBeNull();
  });

  it("is null for a remote pane even when a stale binding clings to it", () => {
    // Resuming that id locally would be a different conversation from the one
    // living on the server.
    expect(
      paneResumeSessionId({
        id: "p",
        agentType: "claude",
        team: ON_ROOT,
        location: { kind: "remote", endpoint: "ws://vps:4500" },
        session: { id: "stale", boundAt: "t" },
      }),
    ).toBeNull();
  });
});

describe("paneBlock — the head both ladders share", () => {
  it("answers nothing for an ordinary pane", () => {
    expect(paneBlock(root, { id: "p1", agentType: "claude", team: ON_ROOT }, true)).toBeNull();
  });

  it("puts provisioning first — nothing else can be acted on", () => {
    expect(
      paneBlock(creating, { ...creatingMember, id: "p1", idle: { reason: "parked" } }, false),
    ).toEqual({ kind: "provisioning", failed: false });
  });

  it("names an absent agent over a stopped marker", () => {
    expect(
      paneBlock(root, { id: "p1", agentType: "codex", team: ON_ROOT, idle: { reason: "parked" } }, false),
    ).toEqual({ kind: "agent-unavailable", agent: "codex" });
  });

  it("carries the idle marker WHOLE, so a caller can put it back", () => {
    const idle = { reason: "suspended", at: "2026-07-27T10:00:00.000Z" } as const;
    expect(paneBlock(root, { id: "p1", agentType: "claude", team: ON_ROOT, idle }, true)).toEqual({
      kind: "stopped",
      by: idle,
    });
  });
});

describe("sessionClaimant", () => {
  const decks = (panes: Pane[]) => [{ id: "ws-1", panes }];
  const S1 = { agent: "claude", sessionId: "s-1" };
  const free = () => false;

  it("says nothing when no pane holds the session", () => {
    expect(sessionClaimant(decks([{ id: "p1", agentType: "claude", team: ON_ROOT }]), S1, free)).toBeNull();
  });

  it("finds the holder across workspaces and calls a live one running", () => {
    const holder: Pane = { id: "p2", agentType: "claude", team: ON_ROOT, session: { id: "s-1", boundAt: "t" } };
    expect(
      sessionClaimant([{ id: "ws-1", panes: [{ id: "p1", agentType: "claude", team: ON_ROOT }] }, { id: "ws-2", panes: [holder] }], S1, free),
    ).toEqual({ wsId: "ws-2", pane: holder, reads: "running" });
  });

  it("matches the agent as well as the id — another CLI's session of the same id is not this one", () => {
    const codex: Pane = { id: "p1", agentType: "codex", team: ON_ROOT, session: { id: "s-1", boundAt: "t" } };
    expect(sessionClaimant(decks([codex]), S1, free)).toBeNull();
    expect(sessionClaimant(decks([codex]), { agent: "codex", sessionId: "s-1" }, free)?.pane).toBe(codex);
  });

  it("calls a suspended holder stopped — that pane has the button", () => {
    expect(
      sessionClaimant(
        decks([
          {
            id: "p1",
            agentType: "claude",
            team: ON_ROOT,
            idle: { reason: "suspended", at: "t" },
            session: { id: "s-1", boundAt: "t" },
          },
        ]),
        S1,
        free,
      )?.reads,
    ).toBe("stopped");
  });

  it("calls a RISING holder running — it will be, in a moment", () => {
    // Sending the user to resume a pane that is already coming up points at a
    // card with no button on it.
    expect(
      sessionClaimant(
        decks([
          {
            id: "p1",
            agentType: "claude",
            team: ON_ROOT,
            idle: { reason: "waking", origin: "restore" },
            session: { id: "s-1", boundAt: "t" },
          },
        ]),
        S1,
        free,
      )?.reads,
    ).toBe("running");
  });

  it("calls a rising holder STOPPED once the sweep says its folder is gone", () => {
    // Its own marker still says it is rising; only the runtime verdict knows
    // it never will.
    expect(
      sessionClaimant(
        decks([
          {
            id: "p1",
            agentType: "claude",
            team: ON_ROOT,
            idle: { reason: "waking", origin: "restore" },
            session: { id: "s-1", boundAt: "t" },
          },
        ]),
        S1,
        (paneId) => paneId === "p1",
      )?.reads,
    ).toBe("stopped");
  });
});

describe("paneCanPark", () => {
  it("parks a pane still rising by the sweep's own reasons", () => {
    expect(
      paneCanPark({ id: "p1", agentType: "claude", team: ON_ROOT, idle: { reason: "waking", origin: "restore" } }),
    ).toBe(true);
  });

  it("never parks one a user just asked for", () => {
    expect(
      paneCanPark({ id: "p1", agentType: "claude", team: ON_ROOT, idle: { reason: "waking", origin: "manual" } }),
    ).toBe(false);
  });

  it("never parks a running pane — a preference must not stop a live agent", () => {
    expect(paneCanPark({ id: "p1", agentType: "claude", team: ON_ROOT })).toBe(false);
  });

  it("never re-parks one that is already down", () => {
    expect(paneCanPark({ id: "p1", agentType: "claude", team: ON_ROOT, idle: { reason: "parked" } })).toBe(false);
    expect(
      paneCanPark({ id: "p1", agentType: "claude", team: ON_ROOT, idle: { reason: "suspended", at: "t" } }),
    ).toBe(false);
  });

  it("says no for a pane that is not there", () => {
    expect(paneCanPark(undefined)).toBe(false);
  });
});

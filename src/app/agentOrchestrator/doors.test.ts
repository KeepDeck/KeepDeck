import { describe, expect, it, vi } from "vitest";
import type { Pane, Project } from "../../domain/deck";
import { deckState, team, teamedProject } from "../../domain/deck/reducer.testSupport";
import type { SessionHandle } from "../../domain/journal";
import type { Intent } from "../../ipc/generated/lifecycle/Intent";
import type { RestartTarget } from "../../ipc/generated/lifecycle/RestartTarget";
import type { StartPane } from "../../ipc/generated/lifecycle/StartPane";
import type { Reply } from "../../ipc/generated/lifecycle/Reply";
import { createDeckStore } from "../deckStore";
import { landingOf } from "../lifecycle/landingOf";
import { createLifecycleDoors } from "./doors";

/** `pane` bound to the conversation `session`. */
const bound = (pane: Pane, session: string): Pane => ({ ...pane, session: { id: session, boundAt: "2026-12-01T00:00:00Z" } });

/**
 * ws-1: team-1 holding pane-1 — on the conversation s-1 — and pane-2;
 * team-2 holding pane-3, on s-3. Each pane runs claude.
 */
function deck(): Project {
  const one = teamedProject("ws-1", ["pane-1", "pane-2"], "team-1");
  const two = teamedProject("ws-1", ["pane-3"], "team-2");
  const [first, second] = one.panes;
  return { ...one, teams: [team("team-1"), team("team-2")], panes: [bound(first, "s-1"), second, bound(two.panes[0], "s-3")] };
}

/** The machine's answer to every intent: taken. */
const ACCEPTED: Reply = { kind: "answered", answer: { kind: "accepted", op: 1, minted: { project: null, team: null, panes: [] } } };

/** The lifecycle's doors over the deck as a snapshot, their ports stubs:
 * `send` hears each intent the doors ask the machine. */
function doors(project: Project = deck(), take: string[] = []) {
  const store = createDeckStore(deckState({ projects: [project], activeId: "ws-1" }));
  const send = vi.fn(async (_intent: Intent): Promise<Reply> => ACCEPTED);
  const askedBack = vi.fn<(paneIds: readonly string[]) => void>();
  const continuations = { expect: vi.fn() };
  const pane: StartPane = {
    project: project.id, instance: project.instance, agent: "claude", team: "team-1", remote: false,
    available: true, supportsResume: true, cwd: "/tmp", idle: { kind: "ready" },
    conversation: { agent: "claude", session: "s-1" }, bound: true, choice: null, input: 2, sizeEpoch: 0,
    plan: null, slot: { kind: "live", open: { op: 3, index: 0 }, session: 11 },
  };
  const target: RestartTarget = {
    instance: pane.instance, run: 3, input: pane.input, slot: pane.slot, conversation: pane.conversation, canResume: true,
  };
  const projected = vi.fn<() => RestartTarget | null>(() => target);
  const probe = vi.fn(async (_dir: string) => ({ exists: true }));
  const lifecycle = createLifecycleDoors({
    restartTarget: projected,
    startRun: () => null,
    startPane: () => pane,
    probe,
    supportsResume: () => true,
    busyOutside: async () => false,
    deck: store,
    send,
    watchProjectCreation: () => () => {},
    published: () => Promise.resolve(1),
    continuations,
    transcripts: { locateTranscript: async () => null },
    teamActs: () => ({ suspend: { take, skip: [] }, resume: { take, skip: [] }, gates: null }),
    suspendBlock: () => null,
    askedBack,
    startRefused: vi.fn(),
  });
  /** The landing of the member the last intent asked for, as the step
   * that seats it reads it. */
  const landingAsked = () => {
    const intent = send.mock.lastCall?.[0];
    return intent?.kind === "continue" || intent?.kind === "seat" ? landingOf(intent.member) : undefined;
  };
  return { store, lifecycle, send, askedBack, landingAsked, continuations, pane, projected, target, probe };
}

it("can stop a pane elsewhere and suspend the edited project’s team while saving", async () => {
  const project = deck();
  const other = teamedProject("ws-2", ["pane-4"], "team-3");
  const { lifecycle, store, send } = doors(project);
  store.dispatch({ type: "createProject", project: other, at: "2026-12-01T00:00:00Z" });
  let release!: () => void;
  let started!: () => void;
  const editing = new Promise<void>((resolve) => { started = resolve; });
  const held = new Promise<Reply>((resolve) => { release = () => resolve(ACCEPTED); });
  send.mockImplementation(async (intent) => {
    if (intent.kind === "controlTeam") return { kind: "answered", answer: { kind: "members", decisions: [{ pane: "pane-4", refusal: null }] } };
    if (intent.kind !== "editProject") return ACCEPTED;
    started();
    return held;
  });
  const pending = lifecycle.updateProject(other, { name: "new" });
  await editing;
  expect(await lifecycle.stop(project, "pane-1")).toMatchObject({ kind: "accepted" });
  expect(await lifecycle.suspendTeam(other.id, "team-3", ["pane-4"])).toEqual([
    { paneId: "pane-4", outcome: { kind: "suspending" } },
  ]);
  release();
  await pending;
});

describe("one intent for a team", () => {
  it("only sends the confirmed members and reports each refusal", async () => {
    const project = deck();
    const { lifecycle, send } = doors(project, ["pane-1", "pane-2"]);
    send.mockResolvedValueOnce({ kind: "answered", answer: { kind: "members", decisions: [
      { pane: "pane-1", refusal: { kind: "busy" } },
      { pane: "gone", refusal: { kind: "notFound" } },
    ] } });
    expect(await lifecycle.suspendTeam(project.id, "team-1", ["pane-1", "gone"])).toEqual([
      { paneId: "pane-1", outcome: { kind: "refused", refusal: { kind: "busy" } } },
      { paneId: "gone", outcome: { kind: "refused", refusal: { kind: "notFound" } } },
    ]);
    expect(send.mock.calls).toEqual([[{
      kind: "controlTeam", project: project.id, instance: project.instance, team: "team-1", action: "suspend", named: ["pane-1", "gone"],
    }]]);
  });

  it("reports an unanswered request for every selected member without retrying", async () => {
    const project = deck();
    const named = ["pane-1", "pane-2"];
    const { lifecycle, send, askedBack } = doors(project, named);
    send.mockResolvedValueOnce({ kind: "unknown" });
    expect(await lifecycle.resumeTeam(project.id, "team-1")).toEqual(
      named.map((paneId) => ({ paneId, outcome: { kind: "unanswered", reply: { kind: "unknown" } } })),
    );
    expect(askedBack).toHaveBeenCalledWith(named);
    expect(send).toHaveBeenCalledTimes(1);
  });
});

/** A recorded conversation of claude's. */
const record = (sessionId: string, agent = "claude"): SessionHandle => ({ agent, sessionId, cwd: "/tmp" });

const onto = (team: string) => ({ role: "impl-9", team, asker: "user" as const });

describe("the member a continued session lands as", () => {
  it("drops pending creations and continuations when the project id has a new owner", async () => {
    const project = deck();
    const { store, lifecycle, send, continuations } = doors(project);
    const pending = [
      lifecycle.updateProject(project, { name: "stale" }),
      lifecycle.createPane({ project, pane: { agentType: "claude" }, role: "impl", team: "team-1", asker: "user" }),
      lifecycle.createTeam({ project, name: "Team", site: { kind: "existing", cwd: "/repo" } }),
      lifecycle.resumeSession(project.id, record("s-1"), onto("team-1")),
      lifecycle.forkSession(project.id, record("s-1"), onto("team-1")),
    ];
    vi.spyOn(store, "getSnapshot").mockReturnValue(deckState({ projects: [deck()], activeId: project.id }));
    for (const result of await Promise.all(pending)) expect(result).toEqual({ kind: "refused", refusal: { kind: "notFound" } });
    expect(send).not.toHaveBeenCalled();
    expect(continuations.expect).not.toHaveBeenCalled();
  });

  it("stands, for a fork, right after the member of the team it lands on that holds the conversation", async () => {
    const { lifecycle, landingAsked } = doors();
    expect((await lifecycle.forkSession("ws-1", record("s-1"), onto("team-1"))).kind).toBe("accepted");
    expect(landingAsked()).toStrictEqual({ asker: "user", after: "pane-1" });
    await lifecycle.forkSession("ws-1", record("s-3"), onto("team-2"));
    expect(landingAsked()).toStrictEqual({ asker: "user", after: "pane-3" });
  });

  it("stands after nobody for a fork whose conversation no member of that team holds: on another team, another agent's, or nobody's", async () => {
    const { lifecycle, landingAsked } = doors();
    await lifecycle.forkSession("ws-1", record("s-3"), onto("team-1"));
    expect(landingAsked()).toStrictEqual({ asker: "user" });
    await lifecycle.forkSession("ws-1", record("s-1", "codex"), onto("team-1"));
    expect(landingAsked()).toStrictEqual({ asker: "user" });
    await lifecycle.forkSession("ws-1", record("s-9"), onto("team-1"));
    expect(landingAsked()).toStrictEqual({ asker: "user" });
  });

  it("stands after nobody for a resume, nor for a member any other door asks for", async () => {
    const { store, lifecycle, send, landingAsked } = doors();
    await lifecycle.resumeSession("ws-1", record("s-1"), onto("team-1"));
    expect(landingAsked()).toStrictEqual({ asker: "user" });
    const project = store.getSnapshot().projects[0];
    await lifecycle.createPane({ project: { id: project.id, instance: project.instance }, pane: { agentType: "claude" }, role: "impl-9", team: "team-1", asker: "user" });
    expect(send.mock.lastCall?.[0].kind).toBe("seat");
    expect(landingAsked()).toStrictEqual({ asker: "user" });
  });
});

describe("a stopped pane asked back", () => {
  it("is the machine's wake, whatever stopped it — the page's old notes about it gone before it is asked", async () => {
    for (const idle of [{ reason: "parked" as const }, { reason: "suspended" as const, at: "2026-12-01T00:00:00Z" }]) {
      const project = deck();
      const stopped = { ...project, panes: project.panes.map((pane) => (pane.id === "pane-2" ? { ...pane, idle } : pane)) };
      const { lifecycle, send, askedBack } = doors(stopped);
      const order: string[] = [];
      askedBack.mockImplementation(() => order.push("notes"));
      send.mockImplementation(async (intent) => {
        order.push(intent.kind);
        return ACCEPTED;
      });
      expect(await lifecycle.resume("ws-1", "pane-2")).toEqual({ kind: "resuming" });
      expect(send.mock.calls.map(([intent]) => intent)).toEqual([{ kind: "wake", project: "ws-1", pane: "pane-2" }]);
      expect(order).toEqual(["notes", "wake"]);
    }
  });

  it("restarts by the machine alone: the conversation is the machine's to clear, never written at the door", async () => {
    for (const mode of ["fresh", "resume"] as const) {
      const { store, lifecycle, send, target } = doors();
      const before = store.getSnapshot();
      expect((await lifecycle.restart("ws-1", "pane-1", mode)).kind).toBe("accepted");
      expect(send.mock.calls.map(([intent]) => intent)).toEqual([{ kind: "restart", project: "ws-1", pane: "pane-1", mode, target }]);
      expect(store.getSnapshot()).toBe(before);
    }
  });
});

describe("the observed restart target", () => {
  it("does not retarget a request while project edits settle or take a stale menu action", async () => {
    const { lifecycle, projected, target, send, probe } = doors();
    const pending = lifecycle.restart("ws-1", "pane-1", "resume");
    projected.mockReturnValue({ ...target, run: target.run + 1 });
    expect(await pending).toMatchObject({ kind: "refused", refusal: { kind: "changed" } });
    expect(await lifecycle.restart("ws-1", "pane-1", "fresh", target)).toMatchObject({ kind: "refused" });
    expect(probe).not.toHaveBeenCalled();
    expect(send).not.toHaveBeenCalled();
  });

  it.each(["open", "session", "input", "instance", "conversation", "target", "team folder"])(
    "refuses before stopping when the %s changed inside the directory probe", async (change) => {
      const { lifecycle, pane, projected, target, probe, send, store } = doors();
      probe.mockImplementationOnce(async () => {
        switch (change) {
          case "open": pane.slot = { kind: "live", session: 11, open: { op: 5, index: 0 } }; break;
          case "session": pane.slot = { kind: "live", session: 12, open: { op: 3, index: 0 } }; break;
          case "input": pane.input++; break;
          case "instance": pane.instance = "replacement"; break;
          case "conversation": pane.conversation = { agent: "claude", session: "s-2" }; break;
          case "target": projected.mockReturnValue(null); break;
          case "team folder": {
            const project = store.getSnapshot().projects[0];
            const teams = project.teams?.map((row) => row.id === pane.team
              ? { ...row, location: { kind: "attached" as const, cwd: "/next" } } : row);
            store.dispatch({ type: "applyProjectEdit", project: { ...project, teams } });
            break;
          }
        }
        return { exists: true };
      });
      expect(await lifecycle.restart("ws-1", "pane-1", "fresh", target))
        .toEqual({ kind: "refused", refusal: { kind: "changed" } });
      expect(probe).toHaveBeenCalledWith("/tmp");
      expect(send).not.toHaveBeenCalled();
    },
  );

  it("refuses a missing or unreadable folder without asking to stop", async () => {
    const { lifecycle, pane, probe, send } = doors();
    pane.cwd = "/previous";
    probe.mockResolvedValueOnce({ exists: false }).mockRejectedValueOnce(new Error("offline"));
    for (const mode of ["resume", "fresh"] as const) {
      expect(await lifecycle.restart("ws-1", "pane-1", mode))
        .toEqual({ kind: "refused", refusal: { kind: "provisioning" } });
    }
    expect(probe.mock.calls).toEqual([["/previous"], ["/tmp"]]);
    expect(send).not.toHaveBeenCalled();
  });

  it("allows explicit fresh from an exit even without resume support and never falls back to it", async () => {
    const { lifecycle, pane, projected, target, send } = doors();
    pane.supportsResume = false;
    pane.slot = { kind: "exited", open: { op: 3, index: 0 }, session: 11 };
    const exited = { ...target, slot: pane.slot, canResume: false };
    projected.mockReturnValue(exited);
    expect(await lifecycle.restart("ws-1", "pane-1", "resume")).toEqual({
      kind: "refused", refusal: { kind: "agentUnavailable" },
    });
    expect(await lifecycle.restart("ws-1", "pane-1", "fresh", exited)).toMatchObject({ kind: "accepted" });
    expect(send).toHaveBeenCalledExactlyOnceWith({ kind: "restart", project: "ws-1", pane: "pane-1", mode: "fresh", target: exited });
  });
});

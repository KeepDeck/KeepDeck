import { describe, expect, it, vi } from "vitest";
import type { Pane, Workspace } from "../../domain/deck";
import { deckState, team, teamedWorkspace } from "../../domain/deck/reducer.testSupport";
import type { SessionHandle } from "../../domain/journal";
import type { Intent } from "../../ipc/generated/lifecycle/Intent";
import type { Reply } from "../../ipc/generated/lifecycle/Reply";
import { createDeckActions } from "../deckActions";
import { createDeckStore } from "../deckStore";
import { landingOf } from "../lifecycle/landingOf";
import { createLifecycleDoors } from "./doors";

/** `pane` bound to the conversation `session`. */
const bound = (pane: Pane, session: string): Pane => ({ ...pane, session: { id: session, boundAt: "2026-12-01T00:00:00Z" } });

/**
 * ws-1: team-1 holding pane-1 — on the conversation s-1 — and pane-2;
 * team-2 holding pane-3, on s-3. Each pane runs claude.
 */
function deck(): Workspace {
  const one = teamedWorkspace("ws-1", ["pane-1", "pane-2"], "team-1");
  const two = teamedWorkspace("ws-1", ["pane-3"], "team-2");
  const [first, second] = one.panes;
  return { ...one, teams: [team("team-1"), team("team-2")], panes: [bound(first, "s-1"), second, bound(two.panes[0], "s-3")] };
}

/** The machine's answer to every intent: taken. */
const ACCEPTED: Reply = { kind: "answered", answer: { kind: "accepted", op: 1, minted: { workspace: null, team: null, panes: [] } } };

/** The lifecycle's doors over the deck as a snapshot, their ports stubs:
 * `send` hears each intent the doors ask the machine. */
function doors(ws: Workspace = deck()) {
  const store = createDeckStore(deckState({ workspaces: [ws], activeId: "ws-1" }));
  const send = vi.fn(async (_intent: Intent): Promise<Reply> => ACCEPTED);
  const askedBack = vi.fn<(paneIds: readonly string[]) => void>();
  const lifecycle = createLifecycleDoors({
    deck: store,
    actions: createDeckActions(store),
    send,
    opened: () => Promise.resolve(),
    continuations: { expect: vi.fn() },
    transcripts: { locateTranscript: async () => null },
    teamActs: () => null,
    facts: { blocked: () => false, agentAvailable: () => true, suspending: () => false, reach: () => null, gates: () => null },
    askedBack,
    startRefused: vi.fn(),
  });
  /** The landing of the member the last intent asked for, as the step
   * that seats it reads it. */
  const landingAsked = () => {
    const intent = send.mock.lastCall?.[0];
    return intent?.kind === "continue" || intent?.kind === "seat" ? landingOf(intent.member) : undefined;
  };
  return { store, lifecycle, send, askedBack, landingAsked };
}

/** A recorded conversation of claude's. */
const record = (sessionId: string, agent = "claude"): SessionHandle => ({ agent, sessionId, cwd: "/tmp" });

const onto = (team: string) => ({ role: "impl-9", team, asker: "user" as const });

describe("the member a continued session lands as", () => {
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
    const ws = store.getSnapshot().workspaces[0];
    await lifecycle.createPane({ workspace: { id: ws.id, instance: ws.instance }, pane: { agentType: "claude" }, role: "impl-9", team: "team-1", asker: "user" });
    expect(send.mock.lastCall?.[0].kind).toBe("seat");
    expect(landingAsked()).toStrictEqual({ asker: "user" });
  });
});

describe("a stopped pane asked back", () => {
  it("is the machine's wake, whatever stopped it — the page's old notes about it gone before it is asked", async () => {
    for (const idle of [{ reason: "parked" as const }, { reason: "suspended" as const, at: "2026-12-01T00:00:00Z" }]) {
      const ws = deck();
      const stopped = { ...ws, panes: ws.panes.map((pane) => (pane.id === "pane-2" ? { ...pane, idle } : pane)) };
      const { lifecycle, send, askedBack } = doors(stopped);
      const order: string[] = [];
      askedBack.mockImplementation(() => order.push("notes"));
      send.mockImplementation(async (intent) => {
        order.push(intent.kind);
        return ACCEPTED;
      });
      expect(await lifecycle.resume("ws-1", "pane-2")).toEqual({ kind: "resuming" });
      expect(send.mock.calls.map(([intent]) => intent)).toEqual([{ kind: "wake", workspace: "ws-1", pane: "pane-2" }]);
      expect(order).toEqual(["notes", "wake"]);
    }
  });

  it("restarts by the machine alone, forgetting the conversation only for a fresh start", async () => {
    for (const mode of ["fresh", "resume"] as const) {
      const { store, lifecycle, send } = doors();
      expect((await lifecycle.restart("ws-1", "pane-1", mode)).kind).toBe("accepted");
      expect(send.mock.calls.map(([intent]) => intent)).toEqual([{ kind: "restart", workspace: "ws-1", pane: "pane-1", mode }]);
      const pane = store.getSnapshot().workspaces[0].panes.find((candidate) => candidate.id === "pane-1");
      expect(pane?.session?.id ?? null).toBe(mode === "fresh" ? null : "s-1");
    }
  });
});

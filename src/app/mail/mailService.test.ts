import { createCommandRegistry } from "../commands/registry";
import { describe, expect, it } from "vitest";
import type { AgentStatus, MailChannel } from "@keepdeck/plugin-api";
import type { Pane, Workspace } from "../../domain/deck";
import type { WriteSource } from "../../domain/lifecycle";
import type { PaneActivity } from "../../domain/status";
import { createWorkspaceInstance } from "../../domain/workspaceInstance";
import { shipped } from "../../ipc/generated/roles/catalogExamples";
import type { TaskStatus } from "../../ipc/generated/tasks/TaskStatus";
import type { HeldBoard } from "../../presentation/tasks/boardView";
import { boardOf, task } from "../../presentation/tasks/madeBoard.test-support";
import { createMailService } from "./mailService";
import { recordsOf, recordOf } from "../../testing/values.test-support";

const READY: PaneActivity = { state: "done", at: 1, interrupted: false };
const WORKING: PaneActivity = { state: "working", since: 1 };
const APPROVING: PaneActivity = { state: "waiting", since: 1, reason: "permission" };

const SENDER = {
  kind: "external" as const,
  client: "mcp",
  pane: { id: "pane-1", workspaceId: "ws-1", label: "Agent 1" },
};

function setup(
  statusOf: (agentId: string) => AgentStatus | undefined = () => undefined,
  {
    companion = false,
    forgotten = (_source: WriteSource): boolean => false,
    reports = true,
  }: { companion?: boolean; forgotten?: (source: WriteSource) => boolean; reports?: boolean } = {},
) {
  // pane-1 is on a team of its own, so the standing-presence has something
  // to re-state; pane-2 runs on the workspace's root team, so a join is a
  // move onto team-1.
  let panes: Pane[] = [
    { id: "pane-1", agentType: "claude", team: { roleId: null, teamId: "team-1", role: "lead" } },
    { id: "pane-2", agentType: "codex", team: { roleId: null, teamId: "team-r", role: "lead" } },
  ];
  const activity = new Map<string, PaneActivity>([
    ["pane-1", READY],
    ["pane-2", READY],
  ]);
  const paneListeners = new Set<() => void>();
  const activityListeners = new Set<() => void>();
  const woken: string[] = [];
  /** Doorbells rung — the companion's wake, as `woken` is the terminal's. */
  const rung: string[] = [];
  const replies: { paneId: string; id: string; body: string }[] = [];
  const sessionListeners = new Set<(paneId: string) => void>();
  const startListeners = new Set<(paneId: string) => void>();
  let board: HeldBoard | null = null;
  const learned: string[] = [];
  const agentListeners = new Set<() => void>();
  const composerListeners = new Set<(paneId: string) => void>();
  const registry = createCommandRegistry();

  const workspaces = (): Workspace[] => [
    {
      id: "ws-1",
      instance: createWorkspaceInstance(),
      name: "web",
      folders: [{ id: "root", path: "/repo" }],
      worktreeBaseDir: null,
      panes,
      teams: [
        { id: "team-1", name: "api", location: { kind: "attached", cwd: "/repo/.wt/api" } },
        { id: "team-r", name: "web", location: { kind: "attached", cwd: "/repo" } },
      ],
    },
  ];

  const service = createMailService(
    {
      registry,
      deck: {
        workspaces,
        subscribe: (listener) => {
          paneListeners.add(listener);
          return () => paneListeners.delete(listener);
        },
        restoring: () => false,
        reassign: async () => ({ ok: false, refusal: { kind: "gone" } }),
        // Who an address names is the roles domain's, tested there; the one
        // address these cases send to, `lead@team-r`, names pane-2.
        resolve: async () => ({ kind: "found", pane: "pane-2" }),
        agentTypeOf: (paneId) => panes.find((pane) => pane.id === paneId)?.agentType ?? null,
        reachOf: () => ({ kind: "running" }),
      },
      roleCatalog: () => shipped,
      boardOf: () => board,
      agents: {
        // No mail and no wake unless a test says so: a plain terminal CLI,
        // so the manager's default path is the one under test here.
        statusOf,
        versionOf: () => null,
        onAgentsChanged: (listener: () => void) => {
          agentListeners.add(listener);
          return () => agentListeners.delete(listener);
        },
        learnVersion: (agentId: string) => {
          learned.push(agentId);
        },
      },
      status: {
        activityOf: (paneId) => activity.get(paneId),
        reports: () => reports,
        subscribe: (listener) => {
          activityListeners.add(listener);
          return () => activityListeners.delete(listener);
        },
        onContextRebuilt: () => () => {},
      },
      subscribeChannels: () => () => {},
      onSessionBegan: (listener) => {
        sessionListeners.add(listener);
        return () => sessionListeners.delete(listener);
      },
      onProcessStarting: (listener) => {
        startListeners.add(listener);
        return () => startListeners.delete(listener);
      },
      terminal: {
        wake: (paneId: string) => {
          woken.push(paneId);
          return true;
        },
      },
      composer: {
        subscribe: (listener) => {
          composerListeners.add(listener);
          return () => composerListeners.delete(listener);
        },
      },
      bridge: {
        reply: (paneId, id, body) => {
          replies.push({ paneId, id, body });
          return Promise.resolve(true);
        },
        nudge: (paneId) => {
          rung.push(paneId);
        },
        hasCompanion: () => companion,
      },
      lifecycle: { forgotten },
    },
  );

  return {
    service,
    registry,
    woken,
    rung,
    replies,
    learned,
    /** Something went into this pane's composer — a key, a paste, a drop. */
    touches(paneId: string) {
      for (const listener of [...composerListeners]) listener(paneId);
    },
    /** The plugin registry changed — a Rescan, an agent plugin arriving. */
    agentsChanged() {
      for (const listener of [...agentListeners]) listener();
    },
    /** A pane whose agent just opened a conversation with no memory of the
     * last — what the standing-presence listens for. */
    beginsSession(paneId: string) {
      for (const listener of [...sessionListeners]) listener(paneId);
    },
    /** A new process about to open, with or without a conversation. */
    startsProcess(paneId: string) {
      for (const listener of [...startListeners]) listener(paneId);
    },
    /** The board the page holds from now on. Nobody is told: the feed's
     * changes are no business of mail's. */
    boardBecomes(next: HeldBoard) {
      board = next;
    },
    /** What is waiting for a pane through the labelled channel — where a
     * briefing goes, since standing context never touches the terminal. */
    waitingFor: (paneId: string) =>
      (service.current()?.takeAtTurnEnd(paneId) ?? []).map((mail) => mail.kind),
    sessionListeners: () => sessionListeners.size,
    reports(paneId: string, next: PaneActivity | undefined) {
      if (next) activity.set(paneId, next);
      else activity.delete(paneId);
      for (const listener of [...activityListeners]) listener();
    },
    closePanes(kept: Pane[]) {
      panes = kept;
      for (const listener of [...paneListeners]) listener();
    },
    /** The deck's roster after a membership write — a pane landed on a team,
     * left one, or changed role. The deck is the ONE writer of membership,
     * so this is the only signal a briefing may hang off. */
    rosterBecomes(next: Pane[]) {
      panes = next;
      for (const listener of [...paneListeners]) listener();
    },
    /** The bodies waiting for a pane through the labelled channel, so a test
     * can read WHAT a briefing says, not only that one is there. */
    bodiesFor: (paneId: string) =>
      (service.current()?.takeAtTurnEnd(paneId) ?? []).map((mail) => mail.body),
    send: (body: string) =>
      registry.execute("mail.send", { to: "lead@team-r", kind: "note", body }, SENDER),
  };
}

/**
 * The mail is a store of the page's, and the lifecycle's «forgotten» is its
 * fence (integration row B11): the machine forgets a pane before its
 * cleanup runs, and a write that commits after is refused, not swept.
 */
describe("mail service — a forgotten pane writes and receives nothing", () => {
  const inboxOf = async (h: ReturnType<typeof setup>, pane: string) => {
    const read = await h.registry.execute("mail.inbox", {}, {
      kind: "external",
      client: "mcp",
      pane: { id: pane, workspaceId: "ws-1", label: pane },
    });
    return read.ok ? recordsOf(recordOf(read.value, "mail read").messages, "messages") : [];
  };

  it("refuses a send from a forgotten pane and keeps nothing of it", async () => {
    const h = setup(undefined, { forgotten: (source) => source.pane === "pane-1" });
    const sent = await h.send("from a pane on its way out");
    expect(sent.ok).toBe(false);
    expect(await inboxOf(h, "pane-2")).toEqual([]);
  });

  it("refuses a send to a forgotten pane", async () => {
    const h = setup(undefined, { forgotten: (source) => source.pane === "pane-2" });
    const sent = await h.send("to a pane on its way out");
    expect(sent.ok).toBe(false);
    expect(await inboxOf(h, "pane-2")).toEqual([]);
  });

  it("takes mail between panes nobody forgot, as before", async () => {
    const h = setup();
    expect((await h.send("hello")).ok).toBe(true);
    expect(await inboxOf(h, "pane-2")).toHaveLength(1);
  });
});

describe("createMailService", () => {
  it("registers the mail commands as soon as it exists", () => {
    // A registered command IS an MCP tool: the tools exist for exactly as
    // long as the manager behind them.
    const h = setup();
    expect(h.registry.has("mail.send")).toBe(true);
    expect(h.registry.has("mail.inbox")).toBe(true);
  });

  it("does not hand a closed pane's mail to whoever inherits its id", async () => {
    const h = setup();
    await h.send("for the old pane-2");
    // The message landed, so it sits in pane-2's inbox.
    const before = await h.registry.execute("mail.inbox", {}, {
      kind: "external",
      client: "mcp",
      pane: { id: "pane-2", workspaceId: "ws-1", label: "Agent 2" },
    });
    expect(before.ok && recordsOf(recordOf(before.value, "mail read").messages, "messages")).toHaveLength(1);

    // pane-2 closes. `pane-N` is a REUSABLE slot, so the next pane can be
    // handed the same id — and must not inherit a conversation.
    h.closePanes([{ id: "pane-1", agentType: "claude", team: { roleId: null, teamId: "team-1", role: "lead" } }]);
    const after = await h.registry.execute("mail.inbox", {}, {
      kind: "external",
      client: "mcp",
      pane: { id: "pane-2", workspaceId: "ws-1", label: "Agent 2" },
    });
    expect(after.ok && recordsOf(recordOf(after.value, "mail read").messages, "messages")).toEqual([]);
  });

  it("exposes the manager from creation until dispose", () => {
    const h = setup();
    expect(h.service.current()).not.toBeNull();
    h.service.dispose();
    expect(h.service.current()).toBeNull();
  });

  it("leaves nothing registered after dispose", () => {
    const h = setup();
    expect(h.registry.has("mail.send")).toBe(true);
    h.service.dispose();
    expect(h.registry.has("mail.send")).toBe(false);
    expect(h.service.current()).toBeNull();
  });

  it("stops waking the pane after dispose, not just unregistering", async () => {
    // `dispose` runs when the app runtime is torn down — a test harness, a
    // hot reload. Everything it drops is a live subscription into a deck that
    // no longer exists, and the wake half is the one that WRITES: a queue
    // still draining after dispose would nudge panes belonging to a session
    // nobody is watching. Unregistering the commands only stops new sends.
    const h = setup();
    h.reports("pane-2", APPROVING);
    await h.send("held behind a prompt");

    h.service.dispose();
    h.reports("pane-2", READY);
    expect(h.woken).toHaveLength(0);
    // And nothing is left listening for the deck to change under it.
    expect(h.sessionListeners()).toBe(0);
  });

  it("asks a CLI its version as soon as it exists, once per agent type", () => {
    // A version is read by ONE thing — a renderer picking the hook-output
    // schema its release accepts — and asking costs half a second of running
    // the CLI. Asked at boot for every installed plugin it froze the window
    // for about two seconds, for every user, mostly to learn a fact nothing
    // would read. So the question belongs here, with its only consumer.
    const h = setup();
    expect(h.learned).toEqual(["claude", "codex"]);
  });

  it("keeps asking on every deck change, so a forgotten version is learned again", () => {
    // Deliberately NOT memoised here. The port answers from its own cache,
    // and that cache is the only thing that knows when the answer stopped
    // being true — a re-detection drops it, because the CLI underneath may
    // have been upgraded. A memo on this side was invalidated by a different
    // signal than the cache it shadowed, so after a Rescan it reported
    // "already asked" about a version that had just been thrown away and
    // nothing ever asked again.
    //
    // Repeating is what makes that self-healing, and it is free: the port
    // short-circuits on its own cache and spawns nothing (see agentBins).
    const h = setup();
    h.learned.length = 0;

    const seat = (role: string) => ({ teamId: "team-1", role, roleId: null });
    h.rosterBecomes([
      { id: "pane-1", agentType: "claude", team: seat("lead") },
      { id: "pane-2", agentType: "codex", team: seat("impl-1") },
    ]);
    expect(h.learned).toEqual(["claude", "codex"]);

    // A restart can change the agent on pane-2. The new pane-9 runs
    // the same agent as pane-1 and needs no second request.
    h.learned.length = 0;
    h.rosterBecomes([
      { id: "pane-1", agentType: "claude", team: seat("lead") },
      { id: "pane-2", agentType: "kimi", team: seat("impl-1") },
      { id: "pane-9", agentType: "claude", team: seat("impl-2") },
    ]);
    expect(h.learned).toEqual(["claude", "kimi"]);
  });

  it("asks once the agent registry fills, since the boot-time walk found nothing", () => {
    // The registry is EMPTY while the deck hydrates, so the walk that runs
    // when the feature settles has nothing to ask about. Without this edge
    // the answer was only ever learned by the coincidence that waking a
    // restored pane happens to write to the deck.
    const h = setup();
    h.learned.length = 0;

    h.agentsChanged();
    expect(h.learned).toEqual(["claude", "codex"]);
  });

  it("keeps its standing-presence for its life, and takes it down at dispose", () => {
    // The presence re-states a pane's team on a fresh session. It was built
    // BESIDE the service in the composition root once, which meant a
    // teardown destroyed the manager while the presence kept running and
    // no-oped through a dead reference. Nothing in this directory could
    // enforce otherwise, because the collaborator was not its child.
    const h = setup();
    h.beginsSession("pane-1");
    expect(h.waitingFor("pane-1")).toEqual(["team"]);

    h.service.dispose();
    // Unsubscribed outright, not merely inert: a live listener whose every
    // announcement lands on a dead manager is a leak that shows the day
    // somebody makes `announce` do more than nothing.
    expect(h.sessionListeners()).toBe(0);
  });

  it("answers a pane's ask through the labelled channel it owns", () => {
    // The status lane hands questions to `answerAsk`; the service owns the
    // renderer lookup and the reply memory behind it. A hook with no file
    // waits out its whole timeout, so every ask is answered.
    const h = setup();
    h.service.answerAsk("pane-2", {
      agent: "claude",
      reply: "askABC",
      event: { hook_event_name: "Stop" },
    });
    expect(h.replies).toEqual([{ paneId: "pane-2", id: "askABC", body: "" }]);
  });

  it("holds the terminal while a pane's own ask is being answered", async () => {
    // The status lane folds an envelope before answering it, and the fold
    // wakes this manager in the same breath — one call before the answer
    // takes the mail out of the queue. Left alone, the pass types at a pane
    // that is about to be served for free, and the line stays in a composer
    // saying nothing. Measured at 42 of 188 nudged messages.
    const h = setup();
    const answered = h.service.expectAsk("pane-2", {
      agent: "claude",
      reply: "askABC",
      event: { hook_event_name: "Stop" },
    });

    await h.send("hi");
    expect(h.woken).toEqual([]);

    // A refusal is not a loss: the message never left the queue, so the pass
    // has to run again the moment the answer is done — a refused wake arms no
    // timer, and nothing else would come back for it.
    answered();
    expect(h.woken).toEqual(["pane-2"]);
  });

  it("arms nothing for an envelope that only reports", async () => {
    // Most envelopes carry no question at all. Holding the terminal for those
    // would silence the pane for its whole life rather than for one answer.
    const h = setup();
    const answered = h.service.expectAsk("pane-2", {
      agent: "claude",
      event: { hook_event_name: "PostToolUse" },
    });

    await h.send("hi");
    expect(h.woken).toEqual(["pane-2"]);
    answered();
  });

  it("holds until ALL overlapping hook replies settle, with idempotent release", async () => {
    const h = setup();
    const first = h.service.expectAsk("pane-2", { reply: "first" });
    const second = h.service.expectAsk("pane-2", { reply: "second" });
    await h.send("hi");
    first();
    first();
    expect(h.service.answering("pane-2")).toBe(true);
    expect(h.woken).toEqual([]);
    second();
    expect(h.service.answering("pane-2")).toBe(false);
    expect(h.woken).toEqual(["pane-2"]);
  });

  it("types the nudge at once when the companion says its agent started no turn for the ring", async () => {
    // claude after an Esc: its Mod took the ring down and claude refused the
    // turn until the user writes. A typed line is the user writing.
    const companionWake: AgentStatus = { normalize: () => null, attribute: () => null, wake: "companion" };
    const h = setup(() => companionWake, { companion: true });
    await h.send("hi");
    expect(h.rung).toEqual(["pane-2"]);
    expect(h.woken).toEqual([]);
    h.service.wakeDeclined("pane-2", { reason: "the session was stopped", draft: false });
    expect(h.woken).toEqual(["pane-2"]);
    expect(h.rung).toEqual(["pane-2"]);
    // A decline after the feature went down nudges nothing.
    h.service.dispose();
    h.service.wakeDeclined("pane-2", { reason: "the session was stopped", draft: false });
    expect(h.woken).toEqual(["pane-2"]);
  });

  it("never types over words in the composer — the mail waits for the person instead", async () => {
    // The typed line would be glued to the draft and sent with it; after an
    // early Esc, that draft is the prompt the person had just cancelled.
    const companionWake: AgentStatus = { normalize: () => null, attribute: () => null, wake: "companion" };
    const h = setup(() => companionWake, { companion: true });
    await h.send("hi");
    h.service.wakeDeclined("pane-2", { reason: "the session was stopped", draft: true });
    expect(h.woken).toEqual([]);
    // Still queued: the person's own prompt is the boundary that collects it.
    expect(h.bodiesFor("pane-2")).toEqual(["hi"]);
  });

  it("never types at a pane whose composer was touched since the ring — the words may still be there", async () => {
    // The companion read the composer empty, but that reading is older than
    // the line the deck would type: words put in between — typed, pasted,
    // dropped — would be sent with it (reviewer-2, task-589).
    const companionWake: AgentStatus = { normalize: () => null, attribute: () => null, wake: "companion" };
    const h = setup(() => companionWake, { companion: true });
    // A touch BEFORE the ring was seen by the companion's reading.
    h.touches("pane-2");
    await h.send("hi");
    expect(h.rung).toEqual(["pane-2"]);
    h.touches("pane-2");
    // Closing a different pane must leave this composer's protection intact.
    h.touches("pane-1");
    h.closePanes([{ id: "pane-2", agentType: "codex", team: { roleId: null, teamId: "team-r", role: "lead" } }]);
    h.service.wakeDeclined("pane-2", { reason: "stopped", draft: false });
    expect(h.woken).toEqual([]);
    // A touch in ANOTHER pane says nothing about this one.
    const other = setup(() => companionWake, { companion: true });
    await other.send("hi");
    other.touches("pane-1");
    other.service.wakeDeclined("pane-2", { reason: "stopped", draft: false });
    expect(other.woken).toEqual(["pane-2"]);
  });

  it("forgets a touch once the doorbell rings again", async () => {
    const companionWake: AgentStatus = { normalize: () => null, attribute: () => null, wake: "companion" };
    const h = setup(() => companionWake, { companion: true });
    h.touches("pane-2");
    await h.send("hi");
    h.service.wakeDeclined("pane-2", { reason: "stopped", draft: false });
    expect(h.woken).toEqual(["pane-2"]);
  });
});

/**
 * RED until the briefing hangs off MEMBERSHIP rather than off whichever
 * caller happened to write it.
 *
 * Since 65681639 (0.22.0) the doors — "+ Участник", `team.add`,
 * `team.create` — land a pane on a team and nobody tells the agent where it
 * stands: the one roster write a door makes itself is the MCP `team.role`,
 * and the standing-presence re-states only on a session CHANGE. Membership
 * has exactly one writer, the deck, so the fact "this pane is now on that
 * team" is the signal a briefing must follow — whatever door wrote it.
 *
 * Nothing here says HOW: a roster diff on the deck subscription, or an
 * explicit membership port the runtime feeds. What is pinned is the
 * observable contract: land → briefed, join → everyone re-briefed, leave →
 * the rest re-briefed, and an unrelated deck change briefs nobody.
 */
describe("mail service — whether a working pane is held or woken", () => {
  const agentAsking = (channels: MailChannel[]): AgentStatus => ({
    normalize: () => null,
    attribute: () => null,
    mail: { channels, render: () => "rendered" },
  });

  it("holds mail for a working pane whose agent collects at turn end", async () => {
    const h = setup(() => agentAsking([{ event: "Stop", atTurnEnd: true }]));
    h.reports("pane-2", WORKING);
    await h.send("rides the turn's end");
    expect(h.woken).toEqual([]);
  });

  it("wakes a working pane whose agent has a renderer but no turn-end channel", async () => {
    // kimi: it renders mail, but asks only as a turn starts. Holding for a
    // boundary that never asks would strand the message; the deck's nudge
    // queues behind the running turn and opens the next one, whose prompt
    // hook collects it. Before, having a renderer at all read as "collects
    // at turn end".
    const h = setup(() => agentAsking([{ event: "UserPromptSubmit", atTurnEnd: false }]));
    h.reports("pane-2", WORKING);
    await h.send("opens the next turn");
    expect(h.woken).toEqual(["pane-2"]);
  });

  it("types for a starting pane only once it says it is up, unless it never will", async () => {
    // A codex TUI still starting keeps a typed line and loses its Enter; the
    // task a lead sends right after adding a member lands just then.
    const codex = () => agentAsking([{ event: "Stop", atTurnEnd: true }]);
    const h = setup(codex);
    h.reports("pane-2", { state: "started", since: 1 });
    await h.send("take it");
    expect(h.woken).toEqual([]);
    h.reports("pane-2", { state: "ready", since: 1 });
    expect(h.woken).toEqual(["pane-2"]);

    // Launched unable to report, or an agent with no status: nothing will
    // ever say it is up, so nothing waits for it.
    for (const [statusOf, reports] of [[codex, false], [() => undefined, true]] as const) {
      const silent = setup(statusOf, { reports });
      silent.reports("pane-2", undefined);
      await silent.send("take it");
      expect(silent.woken).toEqual(["pane-2"]);
    }
  });
});

describe("mail service — a briefing follows membership", () => {
  const lead = (): Pane => ({ id: "pane-1", agentType: "claude", team: { roleId: null, teamId: "team-1", role: "lead" } });
  const impl = (): Pane => ({ id: "pane-2", agentType: "claude", team: { roleId: null, teamId: "team-1", role: "impl-1" } });

  it("briefs a pane the moment the deck shows it on a team — before any session event", () => {
    // Synchronous with the membership write, on purpose: the briefing has
    // to be in the queue BEFORE the pane's process boots and asks on
    // SessionStart. Queued a moment later, the first ask is answered
    // "nothing waiting" and the brief rides a later boundary — or never,
    // for an agent whose only ask is the first one.
    const h = setup();
    h.rosterBecomes([lead(), impl()]);
    expect(h.waitingFor("pane-2")).toEqual(["team"]);
  });

  it("names the member's open tasks as they stand when the briefing is handed over, and wakes nobody for a resumed pane", () => {
    // A launch resumes its panes before the board is read, and a quiet pane
    // may not take a turn for hours: what was true as the briefing was queued
    // is not what the agent should be told.
    const h = setup();
    h.startsProcess("pane-1");
    const held = (n: number, status: TaskStatus, teamId = "team-1") => task(n, status, {}, { teamId, assignee: "lead" });
    h.boardBecomes(boardOf(held(1, "todo"), held(2, "in-progress"), held(3, "done"), held(4, "in-progress", "team-r")));
    expect(h.woken).toEqual([]);
    const [briefing] = h.bodiesFor("pane-1");
    expect(briefing.match(/task-\d+ \([a-z-]+\)/g)).toEqual(["task-2 (in-progress)", "task-1 (todo)"]);
  });

  it("rings a bridge pane for its briefing at once, and types for a starting terminal pane only once it is up", () => {
    // An idle opencode teammate moved into a team sat an hour without its
    // briefing. A ring types nothing; a typed nudge waits for the TUI.
    const bridge = { normalize: () => null, attribute: () => null, wake: "bridge" } as AgentStatus;
    const rung = setup(() => bridge);
    rung.reports("pane-1", { state: "started", since: 1 });
    rung.reports("pane-2", { state: "started", since: 1 });
    rung.rosterBecomes([lead(), impl()]);
    expect([...rung.rung].sort()).toEqual(["pane-1", "pane-2"]);
    expect(rung.woken).toEqual([]);

    const typed = setup();
    typed.reports("pane-1", { state: "started", since: 1 });
    typed.reports("pane-2", { state: "started", since: 1 });
    typed.rosterBecomes([lead(), impl()]);
    expect(typed.woken).toEqual([]);
    typed.reports("pane-2", { state: "ready", since: 2 });
    expect(typed.woken).toEqual(["pane-2"]);
    expect(typed.rung).toEqual([]);
  });

  it("re-briefs the members already there when one joins, so the roster names the newcomer", () => {
    // A briefing states the roster, and a roster with a member missing sends
    // the lead writing to nobody: everyone already there hears of a join,
    // whichever door it arrives through.
    const h = setup();
    h.rosterBecomes([lead(), impl()]);
    const bodies = h.bodiesFor("pane-1");
    expect(bodies).toHaveLength(1);
    expect(bodies[0]).toContain("impl-1");
  });

  it("re-briefs the rest when a member leaves, so nobody keeps writing to a dead address", () => {
    // Found while reading why teammates under-communicate: no re-brief on a
    // LEAVE, so the roster kept naming an address whose pane was gone.
    const h = setup();
    h.rosterBecomes([lead(), impl()]);
    // Both briefed on the join; take those out of the way.
    h.waitingFor("pane-1");
    h.waitingFor("pane-2");

    h.rosterBecomes([lead()]);
    const bodies = h.bodiesFor("pane-1");
    expect(bodies).toHaveLength(1);
    expect(bodies[0]).not.toContain("impl-1");
  });

  it("re-briefs the roster when a member's role changes — the team.role door", () => {
    // A roster settled over MCP writes roles and nothing else; the briefing
    // follows the write off the deck like every other membership change.
    const h = setup();
    h.rosterBecomes([lead(), impl()]);
    h.waitingFor("pane-1");
    h.waitingFor("pane-2");

    h.rosterBecomes([lead(), { ...impl(), team: { roleId: null, teamId: "team-1", role: "reviewer-1" } }]);
    expect(h.bodiesFor("pane-2")[0]).toContain('as "reviewer-1"');
    const leadBriefs = h.bodiesFor("pane-1");
    expect(leadBriefs).toHaveLength(1);
    expect(leadBriefs[0]).toContain("reviewer-1");
    expect(leadBriefs[0]).not.toContain("impl-1");
  });

  it("briefs nobody on a deck change that moved no membership", () => {
    // GREEN today and the guard for the fix: a naive "re-brief on every deck
    // notification" would hand a teamed pane a briefing per title change,
    // per activity tick, per anything the deck publishes.
    const h = setup();
    h.rosterBecomes([lead(), impl()]);
    h.waitingFor("pane-1");
    h.waitingFor("pane-2");

    h.rosterBecomes([{ ...lead(), name: "renamed" }, impl()]);
    expect(h.waitingFor("pane-1")).toEqual([]);
    expect(h.waitingFor("pane-2")).toEqual([]);
  });
});

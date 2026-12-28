/**
 * The feature, as ONE thing to build — and one thing to take down.
 *
 * Mail has two halves that fail differently: SENDING is a command an agent
 * calls, and DELIVERY is the deck writing into a pane. Owned apart, a
 * teardown could leave a pane receiving messages it has no way to answer —
 * so both halves hang off the same owner here, built together for the life
 * of the app and disposed whole.
 *
 * That is also why the commands are registered from here rather than added
 * to the core set: a registered command IS an MCP tool
 * (`src/app/mcp/index.ts` projects the registry), and a tool must exist for
 * exactly as long as the thing behind it — `mail.send` registered over a
 * disposed manager would advertise a capability that refuses every call.
 *
 * Everything the feature is made of composes INSIDE this file: the queue
 * owner, the commands, the two delivery channels, the labelled channel's
 * reply memory, and the presence that re-states a pane's standing. The
 * composition root gets one create and one dispose. It held them all once —
 * two creates, two disposes, four registry lookups and a private fan-out —
 * and the cost was not tidiness: a teardown destroyed the manager while a
 * collaborator built beside it kept running, and nothing in this directory
 * could enforce otherwise, because the collaborator was not its child.
 */
import { collectsAtTurnEnd, type AgentStatus } from "@keepdeck/plugin-api";
import { log } from "../../ipc/log";
import type { CommandRegistry } from "../../domain/commands";
import { membersOf, teamOfPane, type Workspace } from "../../domain/deck";
import { seatOf } from "../../domain/mail";
import type { PaneActivity } from "../../domain/status";
import { heldByRole, type HeldBoard } from "../../presentation/tasks/boardView";
import type { RoleDelivery } from "../roleDelivery";
import { correlationOf, createHookReplies, type HookReplies } from "./hookReply";
import type { MailCommandDeps } from "./mailCommands";
import { registerMailCommands } from "../systemCommands";
import { createMailManager, type MailManager } from "./mailManager";
import { createMailWake, typesInto } from "./wakeChannel";
import { createMembershipWatch } from "./membershipWatch";
import { createTeamPresence, type TeamPresenceDeps } from "./teamPresence";

/**
 * What mail cannot build for itself.
 *
 * Every member is a port onto something the app owns elsewhere — the deck,
 * the plugin registries, the status lane, the terminal, the bridge. Nothing
 * here is a piece OF the feature; those are all built below.
 */
export interface MailServiceDeps {
  roles?: RoleDelivery;
  registry: CommandRegistry;
  deck: {
    workspaces(): readonly Workspace[];
    subscribe(listener: () => void): () => void;
    /** Whether the deck is still being read back from disk. A restore is
     * not a membership change: the teams it brings were briefed when they
     * formed, and their panes resume sessions that were told. */
    restoring(): boolean;
    reassign: MailCommandDeps["reassign"];
    /** Who a mail address names on the deck — the roles domain's door. */
    resolve: MailCommandDeps["resolve"];
    /** Which CLI a pane runs, or null when the deck no longer holds it. */
    agentTypeOf(paneId: string): string | null;
    /** Whether a pane's agent would read something sent to it now. */
    reachOf: MailCommandDeps["reachOf"];
  };
  /** The role catalog the page holds: what a member is told of its role. */
  roleCatalog: TeamPresenceDeps["catalog"];
  /** A workspace's board as the page holds it now, or null while it holds
   * none. Only read: mail opens no board and waits for none. */
  boardOf(workspaceId: string): HeldBoard | null;
  agents: {
    /** What an agent's plugin contributes about mail — read PER CALL: a
     * plugin can be enabled or disabled while the deck is up, and a pane can
     * be restarted onto another agent. */
    statusOf(agentId: string): AgentStatus | undefined;
    /** What that agent's own binary answered to `--version`, or null. A
     * hook-output schema belongs to a RELEASE, so a renderer may need it. */
    versionOf(agentId: string): string | null;
    /** Every change to the set of agent plugins — one registered, one
     * uninstalled, a Rescan re-activating them all. That is when a version
     * can become knowable (the registry was empty at boot) or become STALE
     * (a Rescan forgets what it cached, because the CLI may have been
     * upgraded under a running app). */
    onAgentsChanged(listener: () => void): () => void;
    /** Go and find that out, if nobody has yet.
     *
     * Returns nothing on purpose: it must be impossible to await. Asking a
     * CLI its version RUNS it — half a second, once — and this is the only
     * feature that ever reads the answer, so the question is asked here
     * rather than at boot for everyone. Until it lands `versionOf` says
     * null, which every renderer already reads as "assume the current
     * schema". */
    learnVersion(agentId: string): void;
  };
  status: {
    activityOf(paneId: string): PaneActivity | undefined;
    /** Whether the pane's process was launched able to report its status
     * (`planReports`): one that was not never says it is up. */
    reports(paneId: string): boolean;
    subscribe(listener: () => void): () => void;
    /** A pane whose context was rebuilt has forgotten where it stands. */
    onContextRebuilt(listener: (paneId: string) => void): () => void;
  };
  /** When a pane's session changes, a live one among them — see
   * `createMailManager`. */
  subscribeChannels(listener: () => void): () => void;
  /** A pane whose agent started a conversation with no memory of the last. */
  onSessionBegan(listener: (paneId: string) => void): () => void;
  /** A new process about to open, with or without a conversation. */
  onProcessStarting(listener: (paneId: string) => void): () => void;
  terminal: {
    wake(paneId: string): boolean;
  };
  /** Every time something may have put words into a pane's composer — a key,
   * a paste, a drop, dictation, another agent's `pane.write`
   * (`subscribePaneComposerTouched`); never the agent's own terminal
   * traffic. */
  composer: {
    subscribe(listener: (paneId: string) => void): () => void;
  };
  bridge: {
    /** Answers whether the reply reached the waiting hook. False means those
     * messages went nowhere and are still the deck's to put back. */
    reply(paneId: string, correlation: string, body: string): Promise<boolean>;
    nudge(paneId: string): void;
    /** Whether the pane's process announced its agent's companion. */
    hasCompanion(paneId: string): boolean;
  };
  /** The lifecycle's fence: a write for a pane, team or workspace it has
   * forgotten — a close under way — is refused, not swept up after. */
  lifecycle: { forgotten: MailCommandDeps["forgotten"] };
}

/** A companion's word that its agent started no turn for a ring. */
export interface DeclinedWake {
  /** The agent's own words, already one clean short line. */
  reason: string;
  /** Whether the composer holds words a typed line would be sent WITH — the
   * person's draft, or a prompt an Esc cancelled and claude put back. */
  draft: boolean;
}

export interface MailService {
  /** The live manager, or null once disposed. The lifecycle owners (pane
   * retire, close) reach it through this rather than holding a reference
   * that outlives the service. */
  current(): MailManager | null;
  /** Answer one asking payload from a pane's reporter. Handed to the status
   * lane, which is where the question arrives. */
  answerAsk: HookReplies["answer"];
  /**
   * Declare that this envelope is about to be ANSWERED, before anything else
   * reacts to it. Returns the disarm; a payload that asks nothing arms
   * nothing and disarms nothing.
   *
   * Holds the terminal door while the status lane previews the event, answers
   * it and publishes the resolved activity. A concurrent queue pass must not
   * type a nudge for mail already travelling through the hook. A failed send
   * restores the mail before this guard is released.
   *
   * Between these two calls the terminal leg of `wake` refuses. Nothing else
   * changes: the bridge doorbell is untouched, the queue is untouched, and a
   * hand-over that fails leaves the message exactly where a refused wake
   * leaves it.
   */
  expectAsk(paneId: string, payload: unknown): () => void;
  /** A hook may already be starting a turn before its reply is folded. */
  answering(paneId: string): boolean;
  /**
   * A pane's companion took its doorbell down, and its agent would not start
   * the turn the ring asked for. The nudge goes again now, through the
   * terminal — unless the composer holds words, which the typed line would
   * send along with itself, or something went into it since the ring that
   * the companion's reading may not have seen: then the mail waits for the
   * person, whose own prompt collects it.
   */
  wakeDeclined(paneId: string, wake: DeclinedWake): void;
  dispose(): void;
}

export function createMailService(deps: MailServiceDeps): MailService {
  let disposed = false;
  /** Several hook correlations can be in flight for one pane. */
  const answering = new Map<string, number>();
  /** Panes whose composer was touched since their doorbell last rang. The
   * companion reads the composer when its agent declines a ring, and a line
   * typed after that reading lands on whatever went in since — so anything
   * in that span counts, the reading's own moment unknowable here. */
  const touchedSinceRing = new Set<string>();

  /** What THIS pane's agent contributes about mail. */
  const statusOfPane = (paneId: string): AgentStatus | undefined => {
    const agentType = deps.deck.agentTypeOf(paneId);
    return agentType ? deps.agents.statusOf(agentType) : undefined;
  };

  /** The panes that exist right now. A closed pane's queue, inbox and the
   * debts drawn on it are swept, or they would sit for the rest of the run
   * with nobody to deliver to. (Pane ids are not reissued within a run;
   * across a restart they can be, and mail does not outlive one.) */
  const livePaneIds = () =>
    new Set(
      deps.deck
        .workspaces()
        .flatMap((workspace) => workspace.panes.map((pane) => pane.id)),
    );

  /**
   * Make sure we know the CLI version of every agent currently on the deck.
   *
   * Asked HERE because mail is the only thing that reads it — a renderer
   * picking the hook-output schema its release accepts. Asking at boot for
   * every installed plugin instead cost every user about two seconds of
   * blocked window, most of them for a fact nothing would ever read.
   *
   * Fire and forget, and deliberately NOT memoised here. The port already
   * answers from its own cache, and that cache is the only thing that knows
   * when the answer stopped being true: a re-detection drops it, because the
   * CLI underneath may have been upgraded. A second memo on this side was
   * invalidated by a different signal than the cache it shadowed, so after a
   * Rescan it went on reporting "already asked" about a version that had
   * just been thrown away — and nothing ever asked again.
   *
   * The cost of not memoising is two array `find`s and a capability check
   * per distinct agent type per notification, against a correctness hole.
   */
  const learnLiveVersions = () => {
    const seen = new Set<string>();
    for (const workspace of deps.deck.workspaces()) {
      for (const pane of workspace.panes) {
        const agentType = deps.deck.agentTypeOf(pane.id);
        if (!agentType || seen.has(agentType)) continue;
        seen.add(agentType);
        deps.agents.learnVersion(agentType);
      }
    }
  };

  /** Where a pane stands, read off the live deck: its workspace, itself and
   * its team — null for a pane the deck does not hold. The one walk the
   * hook channel and the presence both make. */
  const locate = (paneId: string) => {
    for (const workspace of deps.deck.workspaces()) {
      const pane = workspace.panes.find((candidate) => candidate.id === paneId);
      if (!pane) continue;
      return { workspace, pane, team: teamOfPane(workspace, pane) };
    }
    return null;
  };

  const hookReplies: HookReplies = createHookReplies({
    roles: deps.roles,
    mail: () => manager,
    statusFor: deps.agents.statusOf,
    versionOf: deps.agents.versionOf,
    reply: deps.bridge.reply,
    teamOf: (paneId) => locate(paneId)?.team.id ?? null,
  });

  // Membership, read off the deck — its one writer — so a briefing follows
  // a landing whichever door made it: the dialog, `team.add`, `team.create`,
  // a roster settled over MCP. A door used to call the briefing itself, and
  // the call was lost with the door.
  const membership = createMembershipWatch({
    workspaces: deps.deck.workspaces,
    subscribe: deps.deck.subscribe,
    restoring: deps.deck.restoring,
  });

  // States a pane's standing when it is written, and re-states it whenever
  // its memory of it may have gone — a fresh conversation, or a compaction.
  // Built below and torn down with everything else, so a disposed service
  // leaves no subscription at all rather than a live one whose every
  // announcement lands on a dead manager.
  const startPresence = () =>
    createTeamPresence({
      standingOf: (paneId) => {
        const found = locate(paneId);
        if (!found) return null;
        const board = deps.boardOf(found.workspace.id);
        return {
          team: found.team.name,
          seat: seatOf(found.pane),
          everySeat: membersOf(found.workspace, found.team.id).map(seatOf),
          tasks: board && heldByRole(board, found.pane.team, board.facts.open).map((task) => task.head),
        };
      },
      catalog: deps.roleCatalog,
      separateRole: (pane) => deps.roles?.enabled(pane) ?? false,
      announce: (paneId, body, quiet) => manager.announce(paneId, "team", body, quiet),
      onSessionBegan: deps.onSessionBegan,
      onProcessStarting: deps.onProcessStarting,
      onContextRebuilt: deps.status.onContextRebuilt,
      onMembershipChanged: membership.onChanged,
    });

  /** How each pane's agent is woken, read per call. */
  const bell = {
    channelOf: (paneId: string) => statusOfPane(paneId)?.wake,
    hasCompanion: deps.bridge.hasCompanion,
  };
  const manager = createMailManager({
    activityOf: deps.status.activityOf,
    subscribeActivity: deps.status.subscribe,
    subscribeChannels: deps.subscribeChannels,
    wake: createMailWake({
      ...bell,
      // Refuse while this pane's own asking envelope is mid-answer: the
      // words are already leaving through the hook, and a line typed now
      // says nothing and stays. A refusal keeps the message queued, which
      // is exactly where the hand-over is about to find it.
      throughTerminal: (paneId) =>
        answering.has(paneId) ? false : deps.terminal.wake(paneId),
      throughBridge: (paneId) => {
        touchedSinceRing.delete(paneId);
        deps.bridge.nudge(paneId);
      },
    }),
    // A pane whose agent DECLARES a turn-end mail channel will come asking
    // at that boundary, so a running turn is worth waiting out for the
    // labelled channel. Having a renderer is not the same thing: kimi has
    // one and asks only as a turn starts.
    asksAtTurnEnd: (paneId) => collectsAtTurnEnd(statusOfPane(paneId)?.mail),
    typesInto: (paneId, lost) => typesInto(bell, paneId, lost),
    saysWhenUp: (paneId) => statusOfPane(paneId) !== undefined && deps.status.reports(paneId),
    // The lifecycle's fence at the hook's claim and at a hand-over coming
    // back: a pane it forgot, read with its workspace and team off the deck.
    forgotten: (paneId) => {
      const at = locate(paneId);
      return at !== null && deps.lifecycle.forgotten({ workspace: at.workspace.id, team: at.team.id, pane: paneId });
    },
    // The presence is built below, over this manager; nothing is handed over
    // before both are.
    standingNow: (paneId) => presence.statement(paneId),
  });
  const unregister = registerMailCommands(deps.registry, {
    workspaces: deps.deck.workspaces,
    resolve: deps.deck.resolve,
    reassign: deps.deck.reassign,
    reachOf: deps.deck.reachOf,
    forgotten: deps.lifecycle.forgotten,
    mail: manager,
  });
  const presence = startPresence();
  learnLiveVersions();

  // What a closed pane's mail was is the lifecycle's to forget, by command
  // to the mail's owner. Only this service's own view follows the deck.
  const unsubscribePanes = deps.deck.subscribe(() => {
    const live = livePaneIds();
    for (const paneId of [...touchedSinceRing]) {
      if (!live.has(paneId)) touchedSinceRing.delete(paneId);
    }
    // A pane that just appeared may run an agent nobody has asked about.
    learnLiveVersions();
  });
  const unsubscribeComposer = deps.composer.subscribe((paneId) => touchedSinceRing.add(paneId));
  // The registry is EMPTY while the deck hydrates, so the walk above finds
  // nothing to ask about — and without this the answer was only ever learned
  // by the coincidence that waking a restored pane happens to write to the
  // deck. A Rescan is NOT this edge: it re-activates plugins that are already
  // active, which adds no contribution and notifies nobody. What covers a
  // Rescan is the port forgetting what it cached, so the next deck change
  // asks again.
  const unsubscribeAgents = deps.agents.onAgentsChanged(learnLiveVersions);

  return {
    current: () => (disposed ? null : manager),
    answerAsk: hookReplies.answer,
    answering: (pane) => answering.has(pane),
    expectAsk(paneId, payload) {
      if (!correlationOf(payload)) return () => {};
      answering.set(paneId, (answering.get(paneId) ?? 0) + 1);
      let finished = false;
      return () => {
        if (finished) return;
        finished = true;
        const pending = (answering.get(paneId) ?? 1) - 1;
        if (pending > 0) {
          answering.set(paneId, pending);
          return;
        }
        answering.delete(paneId);
        // A pass that ran while we refused reached no conclusion, and a
        // refusal arms no timer — so the walk has to be re-run by hand. The
        // usual case finds an empty queue and does nothing; the case that
        // matters is a hand-over that gave the messages back, which must not
        // sit on an idle pane until something else happens to drive a pass.
        manager.reconsider();
      };
    },
    wakeDeclined(paneId, { reason, draft }) {
      // Measured, not feared (task-589 probe, claude 2.1.316): a typed line
      // lands at the cursor glued to whatever the composer holds, and its
      // Enter sends both — after an early Esc, the very prompt the person
      // had just cancelled. The companion's reading covers what was there;
      // a touch since the ring covers what may have gone in after it.
      const words = draft
        ? "its composer holds unsent words"
        : touchedSinceRing.has(paneId)
          ? "its composer was touched since the ring"
          : null;
      if (words !== null) {
        log.info(
          "web:mail",
          `${paneId} started no turn for its doorbell (${reason}); ${words}, so a typed line could send them and the mail waits for the person`,
        );
        return;
      }
      log.info("web:mail", `${paneId} started no turn for its doorbell (${reason})`);
      manager.wakeLost(paneId);
    },
    /**
     * Take the feature down, in the one order that is safe.
     *
     * The service's own subscriptions first, so nothing drives the manager
     * while it goes. Then the commands: an in-flight call must not reach a
     * manager that is already disposed, and unregistering is what makes the
     * tool stop existing for anyone still holding a `tools/list` from a
     * moment ago. Then the presence, so nothing announces into what is
     * about to go. Then the manager itself.
     */
    dispose() {
      if (disposed) return;
      disposed = true;
      unsubscribePanes();
      unsubscribeComposer();
      unsubscribeAgents();
      unregister();
      presence.dispose();
      membership.dispose();
      manager.dispose();
    },
  };
}

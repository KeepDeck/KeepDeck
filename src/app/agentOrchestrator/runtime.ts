import type { ResumeOrigin } from "../../domain/agents";
import {
  agentReach,
  findPane,
  findTeam,
  findWorkspace,
  paneExecutionCwd,
  paneResumeSessionId,
  paneRunIntent,
  paneWakeOrigin,
  remoteEndpointOf,
  teamActsOf,
  type AgentReach,
  type Pane,
  type PaneRunIntent,
  type TeamActFacts,
  type TeamActs,
  type Workspace,
} from "../../domain/deck";
import type { TileAnswer } from "../../ipc/arrangement";
import type { ExitReport } from "../../ipc/generated/lifecycle/ExitReport";
import type { LaunchOwner } from "../../ipc/generated/lifecycle/LaunchOwner";
import type { PanePhase } from "../../ipc/generated/lifecycle/PanePhase";
import type { Reply } from "../../ipc/generated/lifecycle/Reply";
import type { Grid } from "../../ipc/generated/terminal/Grid";
import { log } from "../../ipc/log";
import { createDeckActions, type DeckActions } from "../deckActions";
import {
  askedPlanOf,
  buildLivePaneSpec,
  buildResumeSpec,
  buildStartPlan,
  dropPaneSpawnSpec,
  markPaneResumeOrigin,
  paneSpawnFacts,
  peekPaneSpawnSpec,
  planSecrets,
  subscribeSpawnSpecs,
  type SpawnPlan,
  type SpawnPlanContext,
} from "../spawnSpecs";
import type { PaneLaunch } from "../ptyManager";
import { askLiveRegistry } from "../liveSessions";
import { postbackCount } from "../postbacks";
import { createStartFacts } from "../lifecycle/startFacts";
import { createStartSteps } from "../lifecycle/startSteps";
import { createContinuationPlans } from "../lifecycle/continuationPlans";
import { intentOutcomeOf } from "../lifecycle/outcome";
import { createPaneRunState } from "../lifecycle/paneRunState";
import { createLifecycleDoors } from "./doors";
import { createRecovery } from "./recovery";
import { createRunViewStore } from "./view";
import { createStartupSilenceWatch } from "./startupSilence";
import type { AgentOrchestrator, AgentOrchestratorDeps, StagedSkillsAsk } from ".";
import { errorMessage } from "@keepdeck/plugin-api";
import { intentOutcomeText } from "../../presentation/lifecycleWords";

/** How one attempt to bring a pane up ended. */
type Attempt =
  | { kind: "woken" }
  /** The pane's directory is gone; it needs relocating, not retrying. */
  | { kind: "blocked"; dir: string }
  /** The probe or the resume plan refused; `why` is shown on the card. */
  | { kind: "failed"; why: string };

export function createAgentOrchestratorRuntime(deps: AgentOrchestratorDeps): AgentOrchestrator {
  const { deck, spawnContext, agents, launchPolicy, sessions, plugins, probe, machine, mcpAccess, armCwd, firstSize } = deps;
  const actions: DeckActions = createDeckActions(deck);
  const runView = createRunViewStore(deck);
  const publish = runView.publish;
  const startupSilence = createStartupSilenceWatch({
    sessions,
    view: runView,
    publish: () => publish(),
    now: () => Date.now(),
    startTicker: (tick, everyMs) => {
      const handle = setInterval(tick, everyMs);
      return () => clearInterval(handle);
    },
  });
  const startOwed = new Set<string>();
  /** Restarts the machine took on, waiting for their pane's next process:
   * true for one that resumes its recorded session. */
  const restarting = new Map<string, boolean>();
  /** Attempts in flight — a wake or a lease — that a notification while one
   * is pending must not run twice. */
  const inFlight = new Set<string>();
  /** Panes whose lease was refused, by the snapshot generation that refused
   * it: asked again only once the machine's state has moved. */
  const leaseRefused = new Map<string, number>();
  /** Panes whose first size was not yet known — or not given — by the
   * generation of the facts it waits on when it was asked: asked again only
   * once one of them has moved. */
  const sizeWaits = new Map<string, number>();
  /** Panes whose failed wake the machine is asked to put back down, until
   * its marker lands: the suspension it writes is the old one restored. */
  const puttingBack = new Set<string>();
  /** Panes whose put-back the machine refused: left as they are, with their
   * card, and never woken again by themselves. */
  const putBackRefused = new Set<string>();
  /** Held by the funnel: no second attempt goes out for a pane being put
   * back, or whose put-back was refused, while it still reads as rising. A
   * new ask releases it. */
  const held = (paneId: string) => puttingBack.has(paneId) || putBackRefused.has(paneId);
  const release = (paneId: string) => {
    puttingBack.delete(paneId);
    putBackRefused.delete(paneId);
  };
  let generation = 0;
  /** Counts each move of a fact a first size waits on. */
  let factsGeneration = 0;
  let booted = false;
  /** Told once the agents' catalog is read. */
  const bootListeners = new Set<() => void>();
  let scheduled = false;
  // Skills are resolved at plan mint: the staged view is frozen into the
  // hook's output for that spawn, so a later gate flip affects only the next
  // plan.
  const skillsAsk: StagedSkillsAsk = (workspace) => () => deps.skills.skillsFor(workspace);

  /** Coalesce to one pass per turn: the funnel dispatches deck transitions
   * of its own, and each would otherwise re-enter this synchronously. */
  function schedule(): void {
    if (scheduled) return;
    scheduled = true;
    queueMicrotask(() => {
      scheduled = false;
      reconcile();
    });
  }

  /** The machine's phase of a pane, or null before it names it. */
  function phaseOf(paneId: string): PanePhase | null {
    return machine.snapshot()?.panes[paneId] ?? null;
  }

  /** WHO is asking for this pane right now, or null when it is no longer
   * rising at all — read from the LIVE deck, never from the snapshot an
   * attempt started with: a boot restore can become a resume the user asked
   * for by name, and a suspend can cancel the wake outright, while a probe or
   * a plan build is out. */
  function askedBy(wsId: string, paneId: string): ResumeOrigin | null {
    const pane = findPane(deck.getSnapshot().workspaces, wsId, paneId);
    return pane ? paneWakeOrigin(pane) : null;
  }

  /** Drop notes about panes that are gone: ids are never reused, so the maps
   * would only ever grow. */
  function reap(): boolean {
    const live = new Set(deck.getSnapshot().workspaces.flatMap((w) => w.panes.map((p) => p.id)));
    for (const paneId of [...startOwed]) if (!live.has(paneId)) startOwed.delete(paneId);
    for (const paneId of [...restarting.keys()]) if (!live.has(paneId)) restarting.delete(paneId);
    for (const paneId of [...leaseRefused.keys()]) if (!live.has(paneId)) leaseRefused.delete(paneId);
    for (const paneId of [...sizeWaits.keys()]) if (!live.has(paneId)) sizeWaits.delete(paneId);
    for (const paneId of [...puttingBack, ...putBackRefused]) if (!live.has(paneId)) release(paneId);
    return runView.forgetGone(live);
  }

  /**
   * The ONE place an attempt's outcome is turned into state. Every exit of
   * the wake routes through here, because the rule that matters — a resume
   * the USER asked for must never come up as a different conversation — has
   * to hold for all of them. A boot restore takes the documented degradation
   * on failure: nobody is watching, and an empty pane beats a pane that never
   * comes back. A manual wake goes back down where it came from and says why
   * on its card.
   */
  function settle(wsId: string, pane: Pane, attempt: Attempt): void {
    // A restart that took the pane over while this attempt was out owns the
    // pane now: the attempt's failure is not the pane's, and the start the
    // restart owes stays owed. Woken still lands — it is what lets the pane
    // rise into the restart.
    if (attempt.kind !== "woken" && restarting.has(pane.id)) {
      log.info("web:orchestrator", `${pane.id}: wake outcome dropped — a restart took the pane over`);
      return;
    }
    if (attempt.kind !== "woken") startOwed.delete(pane.id);
    const origin = askedBy(wsId, pane.id);
    if (!origin) {
      log.info("web:orchestrator", `${pane.id}: wake outcome dropped — the pane is no longer rising`);
      startOwed.delete(pane.id);
      return;
    }
    if (attempt.kind === "woken") {
      actions.clearPaneIdle(wsId, pane.id);
      return;
    }
    if (attempt.kind === "blocked") {
      log.warn("web:orchestrator", `${pane.id}: directory gone ${attempt.dir} → blocked tile`);
      runView.markBlocked(pane.id, attempt.dir);
      publish();
    } else {
      log.warn("web:orchestrator", `${pane.id}: ${origin} wake failed — ${attempt.why}`);
    }
    if (origin !== "manual") {
      if (attempt.kind === "failed") {
        // Fresh means fresh: a build that THREW also left the pane marked
        // plan-failed, and waking it with that flag still set lands it on the
        // plan-error tile instead of a terminal.
        dropPaneSpawnSpec(pane.id);
        actions.clearPaneIdle(wsId, pane.id);
      }
      return;
    }
    if (attempt.kind === "failed") {
      runView.markWakeFailed(pane.id, attempt.why);
      publish();
    }
    dropPaneSpawnSpec(pane.id);
    // Back down where it rose from. A suspension is the machine's flag —
    // cleared by the resume this wake served — so the machine is asked to
    // suspend the pane again, and its command writes the marker. What the
    // pane rose from otherwise is the page's own to put back.
    const live = findPane(deck.getSnapshot().workspaces, wsId, pane.id);
    if (live?.idle?.reason === "waking" && live.idle.from?.reason === "suspended") putBack(wsId, pane.id);
    else actions.failPaneWake(wsId, pane.id);
  }

  /** Ask the machine to suspend a pane again whose wake from a suspension
   * failed. Straight to the machine, not through the page's suspend door —
   * which refuses a pane whose folder is gone, the very case here. A pane on
   * its way out owes nothing; any other refusal leaves it as it is, with its
   * card: the page never writes the marker itself. */
  function putBack(wsId: string, paneId: string): void {
    puttingBack.add(paneId);
    const refused = (why: string | null) => {
      if (!puttingBack.delete(paneId)) return;
      putBackRefused.add(paneId);
      if (why !== null) log.warn("web:orchestrator", `${paneId}: not put back down — ${why}`);
    };
    void machine.send({ kind: "suspend", workspace: wsId, pane: paneId }).then(
      (reply) => {
        const outcome = intentOutcomeOf(reply);
        // A pane on its way out is refused with nothing to say.
        if (outcome.kind !== "accepted") refused(intentOutcomeText(outcome));
      },
      (e: unknown) => refused(errorMessage(e)),
    );
  }

  /** Whether the pane's agent would read something sent to it now: its run
   * decision met with its process — null for a pane the deck does not hold. */
  function reachOf(paneId: string): AgentReach | null {
    const state = deck.getSnapshot();
    for (const ws of state.workspaces) {
      const pane = ws.panes.find((candidate) => candidate.id === paneId);
      if (!pane) continue;
      return agentReach(intentOf(ws, pane, state.activeId, agents.commands()), sessions.state(paneId).kind, runView.get().planFailed.has(paneId));
    }
    return null;
  }

  /** What a team act reads beyond the deck: the funnel's folder verdict, the
   * live agent catalog, whether the machine is suspending a pane, where each
   * agent stands, and what the machine says the team's own actions would
   * meet. */
  const teamFacts: TeamActFacts = {
    blocked: (paneId) => runView.isBlocked(paneId),
    agentAvailable: (agentType) => agents.commands().has(agentType),
    suspending: (paneId) => phaseOf(paneId) === "suspending",
    reach: reachOf,
    gates: (teamId) => machine.snapshot()?.gates[teamId] ?? null,
  };

  function teamActs(wsId: string, teamId: string): TeamActs | null {
    const workspace = findWorkspace(deck.getSnapshot().workspaces, wsId);
    return workspace && findTeam(workspace, teamId) ? teamActsOf(workspace, teamId, teamFacts) : null;
  }

  /**
   * Let go of what the page holds for a pane's process, now that it is over:
   * its session slot, which a next launch of the pane would otherwise find
   * taken. A process replaced in place also re-mounts the pane's terminal for
   * the next one — the re-mount is what tells the pane's restart card that
   * the restart happened. The one tail of every way a process ends for good:
   * the machine's stop, its undo of a fork that did not finish, and a
   * rejected resume's recovery.
   */
  async function letGo({ workspace, pane, replacedInPlace }: { workspace: string; pane: string; replacedInPlace: boolean }): Promise<void> {
    await sessions.close(pane);
    if (replacedInPlace && findPane(deck.getSnapshot().workspaces, workspace, pane)) runView.bumpEpoch(pane);
  }

  const continuations = createContinuationPlans({ plugins, spawnContext, skillsAsk, mcpAccess, armCwd });
  const paneAt = (workspace: string, pane: string) => {
    const ws = findWorkspace(deck.getSnapshot().workspaces, workspace);
    const at = ws?.panes.find((candidate) => candidate.id === pane);
    return ws && at ? { ws, pane: at } : null;
  };
  const startFacts = createStartFacts({
    deck,
    catalogReady: () => booted,
    agents: () => new Set(agents.commands().keys()),
    contextReady: () => spawnContext.get() !== null,
    parkOnLaunch: () => launchPolicy.parkOnLaunch(),
    planInputs: (agent) => deps.planInputs.of(agent),
    sizeKey: (ws, pane) => firstSize.key(ws, pane),
    planOf: (pane) => askedPlanOf(pane)?.command ?? null,
    slot: (pane) => sessions.state(pane),
    opened: (pane) => sessions.opened(pane),
    subscribe(listener) {
      const stops = [
        deck.subscribe(listener),
        agents.subscribe(listener),
        spawnContext.subscribe(listener),
        launchPolicy.subscribe(listener),
        deps.planInputs.subscribe(listener),
        sessions.subscribe(listener),
        subscribeSpawnSpecs(listener),
        firstSize.subscribe(listener),
      ];
      bootListeners.add(listener);
      return () => {
        for (const stop of stops) stop();
        bootListeners.delete(listener);
      };
    },
  });
  const startSteps = createStartSteps({
    facts: startFacts,
    due: (id) => machine.due(id),
    permitOf: (pane) => machine.snapshot()?.starts?.panes[pane]?.permit ?? null,
    probe,
    async build({ workspace, pane, cwd, resume, plan, stands }) {
      const at = paneAt(workspace, pane);
      if (!at) return "superseded";
      const ctx = spawnContext.get();
      if (!ctx) return "failed";
      const resumed = resume && { sessionId: resume.source.session, origin: resume.origin, retry: resume.retry };
      return buildStartPlan(plugins, at.pane.agentType, factsOf(at.ws, at.pane, cwd), ctx, resumed, plan, stands);
    },
    planOf: askedPlanOf,
    claimed: () => firstSize.claimed(),
    measure(workspace, pane) {
      const at = paneAt(workspace, pane);
      return at ? firstSize.ask(at.ws, at.pane) : Promise.reject(new Error("the pane is not on the deck"));
    },
    slotFree: (pane) => sessions.state(pane).kind === "none",
    launch({ workspace, pane, cwd, cols, rows, permit, owner, open, origin }) {
      const at = paneAt(workspace, pane);
      const plan = peekPaneSpawnSpec(pane);
      if (!at || !plan) return null;
      if (origin) markPaneResumeOrigin(pane, origin);
      openSession(at.pane, plan, cwd, { cols, rows }, { permit, owner, open });
      return { postbackMark: plan.postbackMark ?? postbackCount(pane) };
    },
    opened: (pane) => sessions.opened(pane),
    postbacks: postbackCount,
    registry: (source) => askLiveRegistry(plugins, source.agent, source.session),
  });
  /** The ends of processes being decided, in the order they came. */
  let exits: Promise<unknown> = Promise.resolve();
  /** Whether the end of `paneId`'s process was taken care of: by the
   * machine, for a launch it opened — `report`, read as the process ended —
   * or by the page's own recovery, for one it did not. A machine that could
   * not be asked took nothing: the end is the person's to hear of. */
  async function exitTaken(wsId: string, paneId: string, code: number | null, report: ExitReport | null): Promise<boolean> {
    if (!report) return recovery.recoverRejectedResume(wsId, paneId, code);
    let reply: Reply;
    try {
      reply = await machine.exitObserved(report);
    } catch (error) {
      log.warn("web:orchestrator", `${paneId}: the machine could not be told its process ended — ${errorMessage(error)}`);
      return false;
    }
    return reply.kind === "answered" && reply.answer.kind === "exitObserved" && reply.answer.action === "handled";
  }
  const runState = createPaneRunState({
    buildResume: continuations.buildResume,
    buildFork: continuations.buildFork,
    // A pane's plan, and what its process bound, end together: the
    // machine retires both before each stop.
    dropPlan(pane) {
      dropPaneSpawnSpec(pane);
      deps.lifecycle.retire(pane);
    },
    letGo,
    opened: sessions.opened,
    slotFree: (pane) => sessions.state(pane).kind === "none",
    bindings: deps.bindings,
    hookEnded: machine.hookEnded,
    steps: startSteps,
  });

  /** Settles once the machine has opened its barrier — it opens once a
   * launch. */
  const opened = new Promise<void>((resolve) => {
    const unsubscribe = machine.subscribe(() => {
      if (machine.snapshot()?.open !== true) return;
      unsubscribe();
      resolve();
    });
    if (machine.snapshot()?.open === true) {
      unsubscribe();
      resolve();
    }
  });
  const doors = createLifecycleDoors({
    deck,
    actions,
    stage: deps.stage,
    send: machine.send,
    opened: () => opened,
    continuations,
    transcripts: deps.transcripts,
    teamActs,
    facts: teamFacts,
    askedBack(paneIds) {
      if (paneIds.filter((paneId) => runView.clearNotes(paneId)).length > 0) publish();
      for (const paneId of paneIds) {
        startOwed.add(paneId);
        release(paneId);
      }
      schedule();
    },
    restarting(paneId, resume) {
      restarting.set(paneId, resume);
      startOwed.add(paneId);
      if (runView.clearNotes(paneId)) publish();
      schedule();
    },
    startRefused(paneId, outcome) {
      const why = intentOutcomeText(outcome);
      if (why === null) return;
      log.warn("web:orchestrator", `${paneId}: start fresh refused — ${why}`);
      runView.markWakeFailed(paneId, why);
      publish();
    },
  });

  const recovery = createRecovery({
    deck,
    actions,
    letGo,
    plugins,
    spawnContext,
    lifecycle: deps.lifecycle,
    skillsAsk,
    mcpAccess,
    armCwd,
    bumpEpoch: runView.bumpEpoch,
    publish: () => publish(),
    markOccupied: runView.markOccupied,
    clearNotes: runView.clearNotes,
    owe: (paneId) => startOwed.add(paneId),
    schedule,
  });

  /** The facts a plan for `pane` is built from. */
  function factsOf(ws: Workspace, pane: Pane, cwd: string) {
    return paneSpawnFacts(ws, pane, cwd, { stagedSkills: skillsAsk({ id: ws.id, instance: ws.instance }), mcpAccess, armCwd });
  }

  /** Wake one pane onto `sessionId`, or fresh when it is null. */
  async function wake(ws: Workspace, pane: Pane, dir: string, sessionId: string | null): Promise<void> {
    // WHOSE resume this is decides what happens when the CLI rejects the id:
    // a boot restore falls back to a fresh conversation, a resume the user
    // clicked does not.
    let origin = askedBy(ws.id, pane.id);
    if (!origin) return;
    log.info("web:orchestrator", `${pane.id} (${pane.agentType}): ` + (sessionId ? `${origin} resume ${sessionId}` : "fresh"));
    const ctx = spawnContext.get();
    if (sessionId && ctx) {
      let failure: string | null = null;
      try {
        const built = await buildResumeSpec(plugins, pane.agentType, factsOf(ws, pane, dir), ctx, sessionId, origin);
        // The upgrade can land INSIDE the build, and the origin is baked into
        // the cached plan: a plan built as a restore cannot serve a resume the
        // user asked for by name. Re-stamped, not rebuilt.
        const nowAsked = askedBy(ws.id, pane.id);
        if (built && nowAsked === "manual" && origin !== "manual") {
          origin = "manual";
          markPaneResumeOrigin(pane.id, "manual");
        }
        if (!built) failure = "Its resume plan could not be prepared.";
      } catch (e) {
        failure = errorMessage(e);
      }
      if (failure) {
        settle(ws.id, pane, { kind: "failed", why: failure });
        return;
      }
    }
    settle(ws.id, pane, { kind: "woken" });
  }

  /** The plan a pane that should run is launched with: a restart that keeps
   * its conversation resumes it, by the person's ask; anything else gets
   * the plan a live pane runs. */
  function plan(ws: Workspace, pane: Pane, cwd: string, ctx: SpawnPlanContext): void {
    const resumes = restarting.get(pane.id) === true ? paneResumeSessionId(pane) : null;
    const built = resumes
      ? buildResumeSpec(plugins, pane.agentType, factsOf(ws, pane, cwd), ctx, resumes, "manual")
      : buildLivePaneSpec(plugins, ws, pane, ctx, { stagedSkills: skillsAsk({ id: ws.id, instance: ws.instance }), mcpAccess, armCwd });
    void built.then(
      (changed) => {
        if (!changed) return;
        publish();
        schedule();
      },
      (e: unknown) => log.warn("web:orchestrator", `${pane.id}: plan build failed — ${errorMessage(e)}`),
    );
  }

  /** The grid `pane`'s tile in `ws` gives its terminal as the facts stand
   * now — or null: the size is not yet known, the door refused or did not
   * answer, said in the log by its code, and the pane waits until a fact
   * the size waits on moves. An ask that failed is a door that did not
   * answer: asked again at once, it would spin as fast as the failure
   * comes back. */
  async function firstSizeOf(ws: Workspace, pane: Pane): Promise<Grid | null> {
    const asked = factsGeneration;
    let answer: TileAnswer;
    try {
      answer = await firstSize.ask(ws, pane);
    } catch (e) {
      log.warn("web:orchestrator", `${pane.id}: first size ask failed — ${errorMessage(e)}`);
      answer = { kind: "fault", fault: { kind: "unreachable" } };
    }
    let why: string;
    if (answer.kind === "fault") why = answer.fault.kind === "refused" ? answer.fault.why.kind : answer.fault.kind;
    else if (answer.size.kind === "notYet") why = answer.size.missing.kind;
    else return answer.size.grid;
    sizeWaits.set(pane.id, asked);
    log.info("web:orchestrator", `${pane.id}: no first size (${why})`);
    return null;
  }

  /** Start `pane` in its tile's size, with the permit the machine grants.
   * The size is asked before the lease — one not yet known asks for no
   * permit — and again right after it, of the deck as it stands then: not
   * known, the permit goes back. Either way the pane waits until a fact the
   * size waits on moves. */
  function launch(ws: Workspace, pane: Pane, cwd: string): void {
    if (!peekPaneSpawnSpec(pane.id)) return;
    inFlight.add(pane.id);
    void firstSizeOf(ws, pane)
      .then((size) => (size === null ? undefined : leaseAndStart(ws, pane, cwd)))
      .finally(() => {
        inFlight.delete(pane.id);
        schedule();
      });
  }

  /** Lease a launch for `pane` and start it with the permit the machine
   * granted, in its first size asked again. A refusal — or an ask that
   * failed — leaves it down until the machine's state moves; one for a
   * target on its way out says nothing at all. */
  function leaseAndStart(ws: Workspace, pane: Pane, cwd: string): Promise<void> {
    const remote = remoteEndpointOf(pane) !== null;
    const owner: LaunchOwner = remote ? { kind: "remote", pane: pane.id } : { kind: "pane", pane: pane.id };
    const asked = generation;
    return machine
      .lease({ kind: "launch", workspace: ws.id, owner, dir: remote ? null : cwd })
      .then(async (reply) => {
        if (reply.kind !== "answered" || reply.answer.kind !== "leased") {
          leaseRefused.set(pane.id, asked);
          const why = reply.kind !== "answered" ? reply.kind : reply.answer.kind === "refused" ? reply.answer.refusal.kind : reply.answer.kind;
          if (why !== "targetLeaving") log.info("web:orchestrator", `${pane.id}: no launch lease (${why})`);
          return;
        }
        const permit = reply.answer.permit;
        // The size again right after the permit, of the deck as it stands
        // now: what moved while the lease was out is counted.
        const now = deck.getSnapshot().workspaces;
        const nowWs = findWorkspace(now, ws.id);
        const nowPane = findPane(now, ws.id, pane.id);
        const size = nowWs && nowPane ? await firstSizeOf(nowWs, nowPane) : null;
        // Read again after the waits: a plan can be dropped while they were
        // out.
        const current = peekPaneSpawnSpec(pane.id);
        if (size === null || !current || sessions.state(pane.id).kind !== "none") {
          void machine.release(permit).catch(() => {});
          return;
        }
        openSession(pane, current, cwd, size, { permit, owner });
        restarting.delete(pane.id);
        startOwed.delete(pane.id);
      })
      .catch((e: unknown) => {
        // An ask that failed is not asked again at once: like a refusal it
        // waits for the machine's state to move. Asked again straight away,
        // it would spin as fast as the failure comes back.
        leaseRefused.set(pane.id, asked);
        log.warn("web:orchestrator", `${pane.id}: lease failed — ${errorMessage(e)}`);
      });
  }

  /** Open `pane`'s process with `plan`, in `cwd`, at `size`, under `launch`
   * — the agent's own command when the plan names none. */
  function openSession(pane: Pane, plan: SpawnPlan, cwd: string, size: Grid, launch: PaneLaunch): void {
    sessions.acquire(
      pane.id,
      {
        command: plan.command !== undefined ? plan.command : (agents.commands().get(pane.agentType) ?? pane.agentType),
        args: plan.args,
        env: plan.env,
        envDefaults: plan.envDefaults,
        cwd,
        secrets: planSecrets(plan),
        cols: size.cols,
        rows: size.rows,
        // An agent's pane is a terminal in the window's core: it reads the
        // program's bytes, draws the pane's views and takes its input.
        mode: "pane",
      },
      launch,
    );
    // Only a continuation gets the silence watch: a fresh start paints
    // sooner still.
    if (plan.resumeOf !== undefined || plan.forkOf !== undefined) startupSilence.arm(pane.id);
  }

  /** The run decision for one pane — the ONE place its facts are gathered,
   * for the funnel and for `reachOf` alike. A catalog that has not loaded yet
   * is not one that lacks the agent. */
  function intentOf(ws: Workspace, pane: Pane, activeId: string | null, commands: ReadonlyMap<string, string>): PaneRunIntent {
    return paneRunIntent(ws, pane, {
      workspaceArchived: ws.archived !== undefined,
      agentAvailable: !booted || commands.has(pane.agentType),
      missingDir: runView.blockedDir(pane.id),
      workspaceActive: ws.id === activeId,
      parkOnLaunch: launchPolicy.parkOnLaunch(),
      startOwed: startOwed.has(pane.id),
      phase: phaseOf(pane.id),
    });
  }

  function reconcile(): void {
    if (reap()) publish();
    // The barrier: until the machine has reconciled against the deck, the
    // funnel waits — silently, with nothing to say on any card.
    if (machine.snapshot()?.open !== true) return;
    const ctx = spawnContext.get();
    if (!ctx || !booted) return;
    const state = deck.getSnapshot();
    if (!findWorkspace(state.workspaces, state.activeId)) return;
    const commands = agents.commands();

    for (const ws of state.workspaces) {
      for (const pane of ws.panes) {
        if (recovery.owns(pane.id) || inFlight.has(pane.id)) continue;
        // Being put back down by the machine, or refused that: no second
        // attempt while it still reads as rising.
        if (held(pane.id)) {
          if (pane.idle?.reason === "waking") continue;
          release(pane.id);
        }
        const intent = intentOf(ws, pane, state.activeId, commands);
        const process = sessions.state(pane.id).kind;
        if (intent.kind === "run" && !pane.idle) {
          // A slot still taken is never started into: the process is there,
          // or the machine has not let go of the one it stopped. A start is
          // owed no more — unless a restart waits for that letting go.
          if (process !== "none") {
            if (!restarting.has(pane.id)) startOwed.delete(pane.id);
            continue;
          }
          const cwd = paneExecutionCwd(ws, pane);
          if (cwd === null) continue;
          if (leaseRefused.get(pane.id) === generation) continue;
          if (sizeWaits.get(pane.id) === factsGeneration) continue;
          if (!peekPaneSpawnSpec(pane.id)) {
            plan(ws, pane, cwd, ctx);
            continue;
          }
          launch(ws, pane, cwd);
          continue;
        }
        if (!pane.idle) continue;
        if (intent.kind === "hold") {
          // A pane the launch policy holds stops rising: its card says
          // "stopped" and offers Resume instead of promising a start.
          if (intent.reason.kind === "stopped" && intent.reason.by.reason === "parked") actions.parkPane(ws.id, pane.id);
          continue;
        }
        const sessionId = intent.resume?.sessionId ?? null;
        const dir = paneExecutionCwd(ws, pane);
        if (dir === null) continue;
        inFlight.add(pane.id);
        // A remote pane's agent runs against an endpoint — no local folder to
        // probe, no recorded session to resume.
        if (remoteEndpointOf(pane) !== null) {
          void wake(ws, pane, dir, sessionId).finally(() => {
            inFlight.delete(pane.id);
            schedule();
          });
          continue;
        }
        void probe(dir)
          .then((probed) => {
            if (probed.exists) return wake(ws, pane, dir, sessionId);
            settle(ws.id, pane, { kind: "blocked", dir });
          })
          .catch((e) => settle(ws.id, pane, { kind: "failed", why: errorMessage(e) }))
          .finally(() => {
            inFlight.delete(pane.id);
            schedule();
          });
      }
    }
  }

  deck.subscribe(schedule);
  subscribeSpawnSpecs(() => {
    publish();
    schedule();
  });
  // What a team's acts and an agent's reach read beyond the deck — the
  // machine's phases and gates, the processes — moves on its own: whoever
  // renders them is told each time, or a menu would go on refusing for a
  // stop that has long ended. Both, because neither waits for the other: the
  // machine can have said its last before a process is up.
  machine.subscribe(() => {
    generation += 1;
    publish();
    schedule();
  });
  // A pane whose first size was not yet known is asked again once a fact
  // the size waits on moves.
  firstSize.subscribe(() => {
    factsGeneration += 1;
    schedule();
  });
  spawnContext.subscribe(schedule);
  agents.subscribe(schedule);
  launchPolicy.subscribe(schedule);
  sessions.subscribe(() => {
    publish();
    schedule();
  });
  void agents.ready().then(() => {
    booted = true;
    for (const listener of [...bootListeners]) listener();
    schedule();
  });
  schedule();

  return {
    getView: runView.get,
    subscribe: runView.subscribe,
    puttingBack: (paneId) => puttingBack.has(paneId),
    reachOf,
    seated(paneIds) {
      for (const paneId of paneIds) startOwed.add(paneId);
      schedule();
    },
    ...doors,
    recoverRejectedResume: recovery.recoverRejectedResume,
    exitObserved(wsId, paneId, code) {
      // Read as it ends: by the time the ends before it are decided, its
      // slot may hold another launch.
      const report = startSteps.exitReport(paneId, code);
      const taken = exits
        .then(() => exitTaken(wsId, paneId, code, report))
        .catch((error: unknown) => {
          log.warn("web:orchestrator", `${paneId}: deciding its process's end failed — ${errorMessage(error)}`);
          return false;
        });
      exits = taken;
      return taken;
    },
    retryPlanBuild: recovery.retryPlanBuild,
    dismissOccupied: recovery.dismissOccupied,
    teamActs,
    runState,
    startFacts,
  };
}

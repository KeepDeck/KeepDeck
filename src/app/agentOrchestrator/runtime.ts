import { sameCommand } from "../lifecycleSnapshot";
import { seatOf } from "../../domain/mail";
import { matchesPlannedRole } from "../spawnSpecs/role";
import { findTeam, findWorkspace, teamActsOf, type AgentLifecycle, type Pane, type TeamActFacts, type TeamActs, type Workspace } from "../../domain/deck";
import type { ExitReport } from "../../ipc/generated/lifecycle/ExitReport";
import type { Intent } from "../../ipc/generated/lifecycle/Intent";
import type { Reply } from "../../ipc/generated/lifecycle/Reply";
import type { StartView } from "../../ipc/generated/lifecycle/StartView";
import type { Grid } from "../../ipc/generated/terminal/Grid";
import { log } from "../../ipc/log";
import { createDeckActions, type DeckActions } from "../deckActions";
import {
  askedPlanOf,
  buildStartPlan,
  dropPaneSpawnSpec,
  deliverContinuation,
  markPaneResumeOrigin,
  paneSpawnFacts,
  peekPaneSpawnSpec,
  subscribeSpawnSpecs,
  type SpawnPlan,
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
import { createRunViewStore } from "./view";
import { createStartupSilenceWatch } from "./startupSilence";
import type { AgentOrchestrator, AgentOrchestratorDeps, StagedSkillsAsk } from ".";
import { errorMessage } from "@keepdeck/plugin-api";
import { intentOutcomeText } from "../../presentation/lifecycleWords";

/**
 * The page's side of a pane's run. Whether a pane starts, and when, is the
 * lifecycle machine's: it decides on the facts the page hands it and sends
 * each step of a start as a command, which the executors here carry out —
 * a folder probed, a plan built, a size measured, a process opened under
 * the machine's permit. What the page keeps is what only it holds: the plans
 * and their files, the terminals, the notes its cards show, and the doors
 * a person's ask goes through.
 */
export function createAgentOrchestratorRuntime(deps: AgentOrchestratorDeps): AgentOrchestrator {
  const { deck, spawnContext, agents, sessions, plugins, probe, machine, mcpAccess, armCwd, firstSize } = deps;
  const actions: DeckActions = createDeckActions(deck);
  /** The machine's start view of a pane, the newest — none before it names
   * it. */
  const startView = (paneId: string): StartView | null => machine.snapshot()?.starts?.panes[paneId] ?? null;
  const runView = createRunViewStore(deck, () => machine.snapshot()?.starts ?? null);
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
  let booted = false;
  /** Told once the agents' catalog is read. */
  const bootListeners = new Set<() => void>();
  // Skills are resolved at plan mint: the staged view is frozen into the
  // hook's output for that spawn, so a later gate flip affects only the next
  // plan.
  const skillsAsk: StagedSkillsAsk = (workspace) => () => deps.skills.skillsFor(workspace);

  /** Whether the pane's agent would read something sent to it now — the
   * machine's word on it, or null for a pane it does not show. */
  function reachOf(paneId: string): AgentLifecycle | null {
    return startView(paneId)?.status ?? null;
  }

  /** What a team act reads beyond the deck: whether a pane's folder is gone
   * and where each agent stands, as the machine shows them, the live agent
   * catalog, whether the machine is suspending a pane, and what the machine
   * says the team's own actions would meet. */
  const teamFacts: TeamActFacts = {
    blocked: (paneId) => (startView(paneId)?.missingDir ?? null) !== null,
    agentAvailable: (agentType) => agents.commands().has(agentType),
    suspendBlock: (paneId) => {
      const view = startView(paneId);
      return view ? view.actions.suspendBlock : "busy";
    },
    reach: reachOf,
    canWake: (paneId) => startView(paneId)?.actions.canWake ?? false,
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
   * the machine's stop and its release of a launch it replaces.
   */
  async function letGo({ workspace, pane, replacedInPlace }: { workspace: string; pane: string; replacedInPlace: boolean }): Promise<void> {
    await sessions.close(pane);
    if (replacedInPlace && paneAt(workspace, pane)) runView.bumpEpoch(pane);
  }

  const continuations = createContinuationPlans({ plugins, spawnContext, skillsAsk, mcpAccess, armCwd });
  function paneAt(workspace: string, pane: string) {
    const ws = findWorkspace(deck.getSnapshot().workspaces, workspace);
    const at = ws?.panes.find((candidate) => candidate.id === pane);
    return ws && at ? { ws, pane: at } : null;
  }
  /** The workspace that holds `paneId`, as the deck stands. */
  const workspaceOf = (paneId: string) => deck.getSnapshot().workspaces.find((ws) => ws.panes.some((pane) => pane.id === paneId)) ?? null;

  /** The facts a plan for `pane` is built from. */
  function factsOf(ws: Workspace, pane: Pane, cwd: string) {
    return paneSpawnFacts(ws, pane, cwd, { stagedSkills: skillsAsk({ id: ws.id, instance: ws.instance }), mcpAccess, armCwd });
  }

  /** Open `pane`'s process with `plan`, in `cwd`, at `size`, under `launch`
   * — the agent's own command when the plan names none. */
  function openSession(pane: Pane, plan: SpawnPlan, cwd: string, size: Grid, launch: PaneLaunch): void {
    sessions.acquire(
      pane.id,
      {
        command: plan.command !== undefined ? plan.command : (agents.commands().get(pane.agentType) ?? pane.agentType),
        ...(plan.service && { service: plan.service }),
        ...(plan.library && { library: plan.library }),
        args: plan.args,
        env: plan.env,
        envDefaults: plan.envDefaults,
        cwd,
        secret: plan.token,
        cols: size.cols,
        rows: size.rows,
        // An agent's pane is a terminal in the window's core: it reads the
        // program's bytes, draws the pane's views and takes its input.
        mode: "pane",
      },
      launch,
    );
    // A shared launch can spend the whole handshake waiting for its
    // endpoint before the terminal has a chance to paint.
    if (plan.service || plan.resumeOf !== undefined || plan.forkOf !== undefined) {
      startupSilence.arm(pane.id);
    }
  }

  const startFacts = createStartFacts({
    deck,
    catalogReady: () => booted,
    agents: () => new Set(agents.commands().keys()),
    contextReady: () => spawnContext.get() !== null,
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
    permitOf: (pane) => startView(pane)?.permit ?? null,
    probe,
    async build({ workspace, pane, run, cwd, resume, plan, stands }) {
      const at = paneAt(workspace, pane);
      if (!at) return "superseded";
      const ctx = spawnContext.get();
      if (!ctx) return { failed: null };
      const resumed = resume && { sessionId: resume.source.session, origin: resume.origin, retry: resume.retry };
      const built = await buildStartPlan(plugins, at.pane.agentType, factsOf(at.ws, at.pane, cwd), ctx, resumed, plan, stands);
      // What the card of this attempt says, should the machine hold its
      // wake as failed: this build's why — none for one that gave none —
      // and only while its command stands, never over a newer one's.
      if (stands()) runView.notePlanFailure(pane, run, typeof built === "object" ? built.failed : null);
      return built;
    },
    planOf: askedPlanOf,
    deliverContinuation,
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
      if (!matchesPlannedRole(plan.roleId, seatOf(at.pane))) {
        dropPaneSpawnSpec(pane);
        return null;
      }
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
  /** Whether the machine takes up the end of `paneId`'s process — `report`,
   * read as the process ended, for a launch it opened. One it did not open,
   * one its slot no longer holds, or a machine that could not be asked takes
   * nothing: the end is the person's to hear of. */
  async function exitTaken(paneId: string, report: ExitReport | null): Promise<boolean> {
    if (!report) return false;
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
    due: (id) => machine.due(id),
    buildResume: continuations.buildResume,
    buildFork: continuations.buildFork,
    // A pane's plan, and what its process bound, end together: the
    // machine retires both before each stop.
    dropPlan(pane, expectedPlan) {
      if (expectedPlan && !sameCommand(askedPlanOf(pane)?.command ?? null, expectedPlan)) return;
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
    send: machine.send,
    opened: () => opened,
    continuations,
    transcripts: deps.transcripts,
    teamActs,
    facts: teamFacts,
    askedBack(paneIds) {
      if (paneIds.filter((paneId) => runView.clearNotes(paneId)).length > 0) publish();
    },
    startRefused(paneId, outcome) {
      const why = intentOutcomeText(outcome);
      if (why === null) return;
      log.warn("web:orchestrator", `${paneId}: start fresh refused — ${why}`);
      runView.markWakeFailed(paneId, why);
      publish();
    },
  });

  /** Ask the machine, about a pane the deck holds, `intent` — said in the
   * log when it is not taken. What it changes, the machine's snapshot says. */
  function askAbout(paneId: string, intent: (workspace: string) => Intent): void {
    const ws = workspaceOf(paneId);
    if (!ws) return;
    const ask = intent(ws.id);
    void machine.send(ask).then(
      (reply) => {
        const outcome = intentOutcomeOf(reply);
        if (outcome.kind === "accepted") return;
        const why = intentOutcomeText(outcome);
        if (why !== null) log.warn("web:orchestrator", `${paneId}: ${ask.kind} not taken — ${why}`);
      },
      (e: unknown) => log.warn("web:orchestrator", `${paneId}: ${ask.kind} not asked — ${errorMessage(e)}`),
    );
  }

  /** The panes the view was last published for. */
  let shown = new Set<string>();
  /** Drop notes about panes that are gone: ids are never reused, so the maps
   * would only ever grow. A pane that came — the deck loaded after the
   * first publish, an agent added — is published at once: its card offers
   * no wake before the machine says it would take one. */
  function reap(): void {
    const live = new Set(deck.getSnapshot().workspaces.flatMap((w) => w.panes.map((p) => p.id)));
    const came = [...live].some((paneId) => !shown.has(paneId));
    shown = live;
    if (runView.forgetGone(live) || came) publish();
  }

  deck.subscribe(reap);
  subscribeSpawnSpecs(() => publish());
  // What a team's acts and an agent's reach read — the machine's start
  // views, phases and gates, the processes — moves on its own: whoever
  // renders them is told each time, or a menu would go on refusing for a
  // stop that has long ended. Both, because neither waits for the other: the
  // machine can have said its last before a process is up.
  machine.subscribe(() => publish());
  sessions.subscribe(() => publish());
  // The view of the deck as it stands, before anything moves: no wake is
  // offered on a card the machine has not said it would take.
  reap();
  publish();
  void agents.ready().then(() => {
    booted = true;
    for (const listener of [...bootListeners]) listener();
  });

  return {
    getView: runView.get,
    subscribe: runView.subscribe,
    reachOf,
    canSuspend: (paneId) => teamFacts.suspendBlock(paneId) === null,
    ...doors,
    exitObserved(_wsId, paneId, code) {
      // Read as it ends: by the time the ends before it are decided, its
      // slot may hold another launch.
      const report = startSteps.exitReport(paneId, code);
      const taken = exits
        .then(() => exitTaken(paneId, report))
        .catch((error: unknown) => {
          log.warn("web:orchestrator", `${paneId}: deciding its process's end failed — ${errorMessage(error)}`);
          return false;
        });
      exits = taken;
      return taken;
    },
    // Each by the attempt the card showed: a click on a card shown before
    // names no newer one, and the machine refuses it. Its plan made again
    // is the machine's to ask for — nothing of the page's own is undone
    // when the answer comes.
    retryPlanBuild(paneId, failed) {
      askAbout(paneId, (workspace) => ({ kind: "retryPlan", workspace, pane: paneId, run: failed.run, failedBuild: failed.build }));
    },
    dismissOccupied(paneId, run) {
      askAbout(paneId, (workspace) => ({ kind: "dismissOccupied", workspace, pane: paneId, run }));
    },
    teamActs,
    runState,
    startFacts,
  };
}

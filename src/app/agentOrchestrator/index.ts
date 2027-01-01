import type { AgentRestartMode } from "../../domain/agents";
import type { CwdArmAsk, McpAccessAsk, SpawnPlan } from "../spawnSpecs";
import type { WorkspacePatch } from "../../ipc/generated/lifecycle/WorkspacePatch";
import type { Site } from "../../ipc/generated/lifecycle/Site";
import type { AgentLifecycle, Pane, RunningTeams, SpawnConfig, TeamActs, UnheldRemovalRequest, Workspace } from "../../domain/deck";
import type { AgentDraft, Consent, IntentOutcome, MemberAnswer, MemberAsker, ResumeOutcome, SuspendResult } from "../../domain/lifecycle";
import type { SessionHandle } from "../../domain/journal";
import type { WorkspaceRef } from "../../domain/workspaceInstance";
import type { TileAnswer } from "../../ipc/arrangement";
import type { CommandId } from "../../ipc/generated/lifecycle/CommandId";
import type { FolderChangePlan } from "../../ipc/generated/lifecycle/FolderChangePlan";
import type { Intent } from "../../ipc/generated/lifecycle/Intent";
import type { Reply } from "../../ipc/generated/lifecycle/Reply";
import type { PaneActions } from "../../ipc/generated/lifecycle/PaneActions";
import type { PreviousTeamTarget } from "../../ipc/generated/lifecycle/PreviousTeamTarget";
import type { RestartTarget } from "../../ipc/generated/lifecycle/RestartTarget";
import type { RunId } from "../../ipc/generated/lifecycle/RunId";
import type { Snapshot } from "../../ipc/generated/lifecycle/Snapshot";
import type { DeckStore } from "../deckStore";
import type { PaneRunState } from "../lifecycle/paneRunState";
import type { StartFactsOwner } from "../lifecycle/startFacts";
import type { ExitReport } from "../../ipc/generated/lifecycle/ExitReport";
import type { WorkspaceCreationObserver } from "../lifecycleSnapshot";
import type { PaneLaunch, PaneSessionState, PaneSpawnSpec } from "../ptyManager";
import type { SpawnContextSource } from "../spawnContextSource";
import type { SpawnPluginAccess } from "../spawnSpecs";
import type { StagedSkills } from "../worktrees";
import { createAgentOrchestratorRuntime } from "./runtime";

export type { WorkspaceCreationObserver, WorkspaceCreationReceipt } from "../lifecycleSnapshot";

/**
 * The page's side of an agent pane's run. Whether a process should be behind
 * a pane, and when it starts, is the lifecycle machine's: the page hands it
 * the facts of its panes and carries out each step of a start it commands.
 * Deliberately outside React: the processes it governs outlive any render.
 *
 * Every change to the deck's shape — a workspace, team or agent made or
 * closed, a suspend, a wake, an archive, a restart, a session continued, a
 * member moved — is an intent to the lifecycle machine through these doors,
 * answered by an [`IntentOutcome`]; what the machine then does reaches the
 * deck as its commands.
 */
export interface AgentOrchestrator {
  /** Stable render snapshot for panes that are not running. */
  getView(): AgentRunView;
  /** Told whenever what it answers may have changed: its view, or what its
   * answers read beyond the deck — the machine's snapshot, the processes. */
  subscribe(listener: () => void): () => void;
  /** Whether this pane's agent would read something sent to it now — the
   * machine's start view of it — or null for a pane the machine does not
   * show. */
  reachOf(paneId: string): AgentLifecycle | null;
  canSuspend(paneId: string): boolean;
  /** Seat a new agent on the team it names. */
  createPane(request: CreatePaneRequest): Promise<IntentOutcome>;
  /** Make a team that holds a place — with its first member, or nobody yet
   * for the "+ Team" door. */
  createTeam(request: CreateTeamRequest): Promise<IntentOutcome>;
  /** Send this team's next starts to the checked place, or to a worktree to
   * be made. Existing panes keep theirs. A new worktree needs `previous`,
   * the target shown beside the choice. The answer comes once the deck has
   * saved the change, and the work does not depend on who waits for it. */
  changeTeamTarget(
    workspace: WorkspaceRef, team: string, site: Extract<Site, { kind: "checked" | "new" }>, previous?: PreviousTeamTarget,
  ): Promise<IntentOutcome>;
  /** Make a workspace, born empty. The observer can hear application
   * before the intent's final answer. */
  createWorkspace(
    config: SpawnConfig | { name: string; folders: readonly string[]; worktreeBaseDir?: string | null },
    observer?: WorkspaceCreationObserver,
  ): Promise<IntentOutcome>;
  changeFolder(plan: FolderChangePlan): Promise<IntentOutcome>;
  detachFolder(workspace: WorkspaceRef, folderId: string): Promise<IntentOutcome>;
  addFolder(workspace: WorkspaceRef, path: string): Promise<IntentOutcome>;
  /** Ask again for a team's worktree whose creation failed. */
  retryProvisioning(wsId: string, teamId: string): Promise<IntentOutcome>;
  /** Stop an agent while preserving its resumable pane. */
  stop(workspace: WorkspaceRef, paneId: string): Promise<IntentOutcome>;
  suspend(wsId: string, paneId: string): Promise<SuspendResult>;
  /** Suspend the members of a team its confirm NAMED that the team's Suspend
   * would still take now — never one it did not name — each answered by
   * name. */
  suspendTeam(wsId: string, teamId: string, named: readonly string[]): Promise<MemberAnswer<SuspendResult>[]>;
  /** A confirmed close, with exactly what its dialog was consented to. */
  close(request: CloseRequest): Promise<IntentOutcome>;
  /** Put a workspace away: its agents stopped and kept, its folders kept. */
  archive(workspace: WorkspaceRef): Promise<IntentOutcome>;
  /** Ask for one atomic edit against the settings the person saw. */
  updateWorkspace(workspace: Workspace, patch: WorkspacePatch): Promise<IntentOutcome>;
  /** Bring an archived workspace back; nobody in it is woken. */
  restore(workspace: WorkspaceRef): Promise<IntentOutcome>;
  /** Remove a checkout of the workspace's repository nobody holds — one
   * operation of the machine, which refuses one held by now. */
  removeUnheld(workspace: WorkspaceRef, request: UnheldRemovalRequest): Promise<IntentOutcome>;
  /** Wake an exited agent through the same command as the Start button. */
  start(wsId: string, paneId: string): Promise<IntentOutcome>;
  /** A UI action names the projection it showed. A direct request takes
   * the projection at the instant of the call. */
  restart(wsId: string, paneId: string, mode: AgentRestartMode, target?: RestartTarget | null): Promise<IntentOutcome>;
  /** A pane's process ended with `code`: whether the machine takes its end
   * up — a resume its agent rejected, retried once or offered as a choice —
   * for a launch it opened. Decided in the order the ends came, so whoever
   * speaks of them speaks in that order too. Never rejects: an end that
   * could not be decided is not taken up. */
  exitObserved(wsId: string, paneId: string, code: number | null): Promise<boolean>;
  /** Ask the machine again for the plan whose build failed as the card
   * showed it — its attempt and its build: a click on a card shown before
   * names no newer failure. */
  retryPlanBuild(paneId: string, failed: FailedPlan): void;
  /** Close the offer the pane's card shows for a conversation that may be
   * in use elsewhere, of its attempt `run`: the pane stays down, visible and
   * bound, nothing is erased — the ordinary exit card takes over. */
  dismissOccupied(paneId: string, run: RunId): void;
  /** Continue a journal session in a new pane on the team it names. `role`
   * is the pane's address on that team. */
  resumeSession(wsId: string, record: SessionHandle, opts: ContinueOptions): Promise<IntentOutcome>;
  /** Fork a journal session into a new pane on the team it names, in that
   * team's directory. */
  forkSession(wsId: string, record: SessionHandle, opts: ContinueOptions): Promise<IntentOutcome>;
  /** Start a new conversation in the current folder of the pane's team. */
  startFresh(wsId: string, paneId: string): Promise<IntentOutcome>;
  /** Ask the machine for a stopped pane back: a suspended one resumed, any
   * other marked asked for. Refused up front when the pane cannot rise
   * now. */
  resume(wsId: string, paneId: string): Promise<ResumeOutcome>;
  /** Ask back every member a team's Resume would take now, each answered
   * by name. */
  resumeTeam(wsId: string, teamId: string): Promise<MemberAnswer<ResumeOutcome>[]>;
  /** Whom a team's Suspend and Resume would take right now, and why each
   * other member stays — what its menu offers, read from the same facts its
   * doors judge by. Null for a team (or workspace) that is not there. */
  teamActs(wsId: string, teamId: string): TeamActs | null;
  /** The owners of the machine's launch-state and fork-step commands: a
   * pane's plan ended before each stop, a continued session's plan built
   * for the pane the machine minted. */
  runState: PaneRunState;
  /** The page's facts of its panes, as the machine decides their starts on
   * them. */
  startFacts: StartFactsOwner;
}

/** A plan the machine holds as failed: its attempt, and the build that
 * failed — none from a machine that named none. */
export interface FailedPlan {
  run: RunId;
  build: CommandId | null;
  /** The launch hook's reason for this attempt, when available. */
  why?: string;
}

export interface AgentRunView {
  /** Teams with at least one running agent across all workspaces. */
  runningTeams: RunningTeams;
  /** paneId → missing directory. */
  blocked: Record<string, string>;
  /** paneId → why a start the person asked for failed: a wake the machine
   * holds as failed, in its attempt's words, or a start refused. */
  wakeFailed: Record<string, string>;
  /** A missing decision offers no process actions. */
  paneActions: Readonly<Record<string, PaneActions | undefined>>;
  /** paneId → the live-outside note whose choice the pane's card offers. */
  occupied: Record<string, OccupiedNote>;
  /** paneId → the wait a continuation's start is in. */
  startup: Record<string, StartupNote>;
  /** Current cached spawn plans. */
  specs: Record<string, SpawnPlan>;
  /** paneId → the plan the machine holds as failed before a process
   * started: what the card's Try again names. */
  planFailed: Record<string, FailedPlan>;
  /** paneId → terminal mount generation. */
  epochs: Record<string, number>;
}

/**
 * A continuation that has been asked to start and has not painted yet.
 *
 * The MOMENT the wait began is published, never the elapsed time: the view
 * counts the seconds off it, so the application publishes twice per wait —
 * once when the wait starts, once when it outlasts a healthy one — instead of
 * once a second.
 */
export interface StartupNote {
  /** When this pane was asked to continue its session. */
  since: number;
  /** The wait has already gone on longer than a healthy start takes, so the
   * pane says so and offers a way out. */
  slow: boolean;
}

/** A refused boot resume that turned out to be a live outside session —
 * the note the pane's card explains itself with. */
export interface OccupiedNote {
  /** Whether the registry PROVED the session live, or merely failed to
   * answer (the card words the difference — a person must know what is
   * known and what is not). */
  registry: "live" | "unknown";
  /** The conversation's own name, when the registry knew one. */
  name: string | null;
  /** The machine's attempt whose offer this is: the one a dismissal names,
   * so a click on a card shown before cannot close a newer offer. */
  run: RunId;
}

/** A new agent for a team that stands: it runs where its team runs. A team
 * with its first agent is `CreateTeamRequest`'s, the one way to make one. */
export interface CreatePaneRequest {
  /** Exact workspace lifetime: a request that outlived it reaches nothing. */
  workspace: WorkspaceRef;
  pane: AgentDraft;
  /** Its role on the team — honoured or refused, never replaced. */
  role: string;
  /** The team it joins, by id. */
  team: string;
  /** Who asked for it: what the person sees of it once seated is theirs. */
  asker: MemberAsker;
}

/** A team born with its place: with its first member — the team lands with
 * it seated or not at all — or, from the person's "+ Team" door, nobody on
 * it yet. */
export interface CreateTeamRequest {
  workspace: WorkspaceRef;
  /** What the team is called; blank takes the deck's auto name. */
  name: string;
  site: Site;
  /** The first member, under the role it asks for, and who asked for it. */
  member?: { pane: AgentDraft; role: string; asker: MemberAsker };
}

/** How a continued session lands: its name, mode and role in the new pane,
 * and the team it joins by id. */
export interface ContinueOptions {
  name?: string;
  yolo?: boolean;
  role: string;
  /** The team it lands on, by id — the team whose directory the record was
   * made in, or the one it is forked into. */
  team: string;
  /** Who asked for it: what the person sees of it once seated is theirs. */
  asker: MemberAsker;
}

/**
 * A confirmed close, addressed by `WorkspaceRef` — a confirmation that
 * outlived its workspace reaches nothing — and carrying exactly what its
 * dialog was consented to.
 *
 * Three verbs, because they end three different things:
 * - `agent` ends ONE agent: its process, its session, its place on its team.
 * - `team` disbands: every member, the team, and the folders consented to.
 * - `workspace` disbands every team, then the workspace.
 */
export type CloseRequest =
  | { kind: "agent"; workspace: WorkspaceRef; paneId: string; consent: Consent }
  | { kind: "team"; workspace: WorkspaceRef; teamId: string; consent: Consent }
  | { kind: "workspace"; workspace: WorkspaceRef; consent: Consent };

/** Delay the MCP lookup until a spawn plan is actually built — and ask per
 * build, never once: the transport can go up or down between two spawns.
 * Owned by the MCP feature, and passed straight through to the spawn plan;
 * re-exported so the orchestrator's own deps read in one place. */
export type { CwdArmAsk, McpAccessAsk };

/** Delay staged-skill lookup until a spawn plan is actually built. */
export type StagedSkillsAsk = (workspace: WorkspaceRef) => () => ReturnType<StagedSkills["skillsFor"]>;

export interface AgentCatalogPort {
  /** Fallback executable and implemented launch hooks from the same contribution. */
  entries(): ReadonlyMap<string, { command: string; supportsResume: boolean }>;
  /** Resolves once plugin discovery and activation have settled. */
  ready(): Promise<void>;
  subscribe(listener: () => void): () => void;
}

export type WorktreeProbePort = (dir: string) => Promise<{ exists: boolean }>;

export interface SessionRegistryPort {
  subscribe(listener: (pane: string) => void): () => void;
  state(paneId: string): PaneSessionState;
  /** Whether this pane's process has produced any output yet — the CLI has
   * painted. Separate from [`state`] because the first byte and the spawn
   * promise are independent notifications with no guaranteed order. */
  isLaunched(paneId: string): boolean;
  acquire(paneId: string, spec: PaneSpawnSpec, launch: PaneLaunch): void;
  /** The machine's command that opened the pane's process, while the page
   * holds it. */
  opened(paneId: string): CommandId | null;
  /** Let go of what the page holds for a pane whose process is over. */
  close(paneId: string): Promise<void>;
}

/** Retire a pane's per-process state (usage, activity, and which session it
 * has bound) when its process retires. */
export interface PaneLifecyclePort {
  retire(paneId: string): void;
}

/** The lifecycle machine, as the orchestrator reaches it: its intents, the
 * snapshot it publishes, the commands it still asks for, and the ends of
 * the processes it opened. */
export interface LifecycleMachinePort {
  published(): Promise<number | null>;
  send(intent: Intent): Promise<Reply>;
  watchWorkspaceCreation(workspace: string, observer: WorkspaceCreationObserver): () => void;
  /** The newest snapshot, or null before the first. */
  snapshot(): Snapshot | null;
  subscribe(listener: () => void): () => void;
  /** The fork step's hook call has ended — its outcome or not. */
  hookEnded(op: number): void;
  /** The machine still asks for `id`. */
  due(id: CommandId): boolean;
  /** A process of a launch the machine opened ended: whether the machine
   * takes its end up. */
  exitObserved(report: ExitReport): Promise<Reply>;
}

/** What of an agent's plugin its panes' plans are built from besides the
 * deck — its contribution, its settings, the transport its MCP servers ride
 * — read as it stands. What a build asks for on its own — the staged skills,
 * the person's own servers — it reads when it is built, and keeps as it was
 * for that plan. */
export interface PlanInputsPort {
  /** What a plan for `agent` is built from beyond the deck and its pane,
   * as a value that moves when it does. */
  of(agent: string): unknown;
  /** Be told each time it may have moved. */
  subscribe(listener: () => void): () => void;
}

/** The size a pane's terminal starts in — its tile's, as the arrangement
 * counts it — and the facts it waits on. */
export interface FirstSizePort {
  /** The first size of `pane`'s tile in `ws` as the facts stand now: its
   * grid, the fact it is not yet known without, or why none came. */
  ask(ws: Workspace, pane: Pane): Promise<TileAnswer>;
  /** What `pane`'s first size is measured from now: a key that moves when
   * it does. */
  key(ws: Workspace, pane: Pane): string;
  /** Settles once this page life's terminals are claimed: a process opened
   * before would have no screen for good. */
  claimed(): Promise<void>;
  /** Be told each time a fact a first size waits on may have moved. */
  subscribe(listener: () => void): () => void;
}

/** Where a recorded session's transcript file is, when the journal never
 * learned it — the session index's answer. */
export interface TranscriptLocatorPort {
  storeId?(agent: string): string;
  locateTranscript(agent: string, sessionId: string): Promise<string | null>;
}

/** The bindings the binding lane accepted — a continued pane's session
 * reported by its own process. */
export interface BindingsPort {
  subscribe(listener: (bound: { paneId: string }) => void): () => void;
}

export interface AgentOrchestratorDeps {
  releaseTerminal(paneId: string, through: number): void;
  seatOf: import("../lifecycle/reassign").AssignmentPort["observe"];
  deck: DeckStore;
  spawnContext: SpawnContextSource;
  agents: AgentCatalogPort;
  sessions: SessionRegistryPort;
  plugins: SpawnPluginAccess;
  probe: WorktreeProbePort;
  /** The staged skills a spawn plan is handed. */
  skills: StagedSkills;
  /** A spawning pane's MCP access — servers for its argv, and the on-disk
   * delivery for a CLI that takes none. Empty while the transport is down. */
  mcpAccess: McpAccessAsk;
  /** Planting what an agent's plugin declares in a spawning pane's cwd. */
  armCwd: CwdArmAsk;
  planInputs: PlanInputsPort;
  lifecycle: PaneLifecyclePort;
  machine: LifecycleMachinePort;
  /** The size a launch starts its pane's terminal in, measured for the
   * machine before its permit and again right after it. */
  firstSize: FirstSizePort;
  transcripts: TranscriptLocatorPort;
  bindings: BindingsPort;
}

export function createAgentOrchestrator(deps: AgentOrchestratorDeps): AgentOrchestrator {
  return createAgentOrchestratorRuntime(deps);
}

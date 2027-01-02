import { teamPreview } from "../../testing/teamPreview";
import { createCommandRegistry } from "../commands/registry";
/**
 * The host the core commands are registered against: the mocked IPC they
 * reach, a deck stub that records what they did, and a fresh registry.
 *
 * Every suite must import THIS module before anything else that reaches the
 * mocked IPC. The doubles below register when this module evaluates, and
 * `../coreCommands` — which every suite also wants — pulls the real
 * `ipc/lifecycle` in if it is imported first.
 */
import { vi } from "vitest";
import type { AgentInfo } from "../../domain/agents";
import { type CommandSource } from "../../domain/commands";
import {
  nextAutoTeamName,
  normalizePath,
  sameDirectory,
  teamFull,
  teamIdsOf,
  teamNameTaken,
  type AgentLifecycle,
  type Project,
} from "../../domain/deck";
import { seatOnRoot, testTeamId, type SeatedPane } from "../../domain/deck/teams/testSupport";
import { memberDraft, roleRefused, type AgentDraft, type IntentOutcome, type MemberAsker, type Minted, type OwnerRefusal, type ResumeOutcome, type SuspendResult } from "../../domain/lifecycle";
import { seatsOnTeam, type TeamSeat } from "../../domain/mail";
import type { PaneActivity } from "../../domain/status";
import { shipped } from "../../ipc/generated/roles/catalogExamples";
import type { CommandAsked } from "../../ipc/generated/roles/CommandAsked";
import type { CommandForm } from "../../ipc/generated/roles/CommandForm";
import type { RoleCatalog } from "../../ipc/generated/roles/RoleCatalog";
import type { ControlRefusal } from "../../ipc/generated/roles/ControlRefusal";
import type { Seating } from "../../ipc/generated/roles/Seating";
import type { SpawnRefusal } from "../../ipc/generated/roles/SpawnRefusal";
import type { Asker } from "../../ipc/generated/shell/Asker";
import { createProjectInstance } from "../../domain/projectInstance";
import type { CreatePaneRequest, CreateTeamRequest } from "../agentOrchestrator";
import { fakeMcpLibrary } from "../mcpLibrary.fake";
import { fakeSkillsLibrary } from "../skillsLibrary.fake";
import { createPaneModels } from "../paneModels";
import { registerCoreCommands, type CommandDeck, type CoreCommandDeps } from ".";

const GONE: IntentOutcome = { kind: "refused", refusal: { kind: "notFound" } };
const rejected = (why: OwnerRefusal): IntentOutcome => ({ kind: "refused", refusal: { kind: "rejected", why } });

/** The person's call, as it reaches a command: through a plugin it drives
 * — voice — which acts on the person's gesture. */
export const PERSON: CommandSource = { kind: "plugin", pluginId: "keepdeck.voice" };

vi.mock("../../ipc/lifecycle", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../../ipc/lifecycle")>();
  const checkTeamShare: typeof actual.checkTeamShare = async (site, shared, confirmation) => {
    if (site.kind !== "checked") return { kind: "allowed", site };
    if (site.users.length && (!shared || confirmation !== "test-share")) {
      return { kind: "required", checked: site.checked, users: site.users, confirmation: "test-share" };
    }
    return { kind: "allowed", site: { ...site, share: shared } };
  };
  return { ...actual, checkTeamShare };
});

const hoistedSettingsState = vi.hoisted(() => ({
  current: null as { defaultYolo?: boolean } | null,
}));
export const settingsState = hoistedSettingsState;
vi.mock("../settingsManager", () => ({
  getSettings: () => hoistedSettingsState.current,
}));

/** The panes' sessions as the registry knows them, and what was sent to
 * their terminals: what a command that writes into a pane reads and where it
 * writes. A pane with no session here has none live. */
const hoistedPaneTerminals = vi.hoisted(() => ({
  sessions: new Map<string, number>(),
  sent: [] as { session: number; input: import("../../ipc/generated/terminal/Input").Input }[],
  took: "taken" as import("../../ipc/generated/terminal/Took").Took,
}));
export const paneTerminals = hoistedPaneTerminals;
vi.mock("../ptyManager", () => ({
  livePaneSession: (paneId: string) => hoistedPaneTerminals.sessions.get(paneId) ?? null,
}));
vi.mock("../../ipc/terminal", () => ({
  inputTerminal: (session: number, input: import("../../ipc/generated/terminal/Input").Input) => {
    hoistedPaneTerminals.sent.push({ session, input });
    return Promise.resolve(hoistedPaneTerminals.took);
  },
}));

export const AGENTS: AgentInfo[] = [
  {
    id: "claude",
    label: "Claude",
    command: "claude",
    features: [
      { id: "session.new", label: "New sessions" },
      { id: "execution.yolo", label: "YOLO mode" },
    ],
    installed: true,
    path: "/c",
  },
  {
    id: "codex",
    label: "Codex",
    command: "codex",
    features: [{ id: "session.new", label: "New sessions" }],
    installed: true,
    path: "/x",
  },
];

/** A project as a case writes it — a pane that names no seat on its root
 * team (`seatOnRoot`). */
export const project = ({ panes = [], ...over }: Partial<Omit<Project, "panes">> & { panes?: SeatedPane[] }): Project =>
  seatOnRoot({ id: "ws-1", instance: createProjectInstance(), name: "web", folders: [{ id: "root", path: "/repo" }], worktreeBaseDir: null, ...over, panes });

/** Two projects, ws-1 active and ws-2 not — what every case about addressing
 * one project rather than another needs. Beside `project` because three
 * suites had each arranged it inline. */
export const twoProjects = (): Project[] => [
  project({}),
  project({ id: "ws-2", name: "site" }),
];

/** A deck stub: the live projects array + recording actions. An edit goes
 * through the domain's own transition, as the real action does. */
function fakeDeck(projects: Project[]) {
  const deck = {
    projects,
    activeId: projects[0]?.id ?? "",
    viewOf: vi.fn<CommandDeck["viewOf"]>(() => ({})),
    selectProject: vi.fn<CommandDeck["selectProject"]>(),
    renameTeam: vi.fn<CommandDeck["renameTeam"]>(),
  } satisfies CommandDeck;
  return deck;
}

export function setup(projects: Project[]) {
  const registry = createCommandRegistry();
  const deck = fakeDeck(projects);
  const updateProject = vi.fn<CoreCommandDeps["updateProject"]>();
  const requestCloseAgent = vi.fn();
  const close = vi.fn<CoreCommandDeps["close"]>(async () => accepted({}));
  const previewClose = vi.fn<CoreCommandDeps["previewClose"]>(async () => ({ refusal: null, stops: [], folders: [], creations: [], lastOf: null }));
  const teamActs = vi.fn<CoreCommandDeps["teamActs"]>(() => null);
  const suspendTeam = vi.fn<CoreCommandDeps["suspendTeam"]>(async () => []);
  const showPane = vi.fn<CoreCommandDeps["showPane"]>();
  const revealPane = vi.fn<CoreCommandDeps["revealPane"]>();
  const activateTeam = vi.fn();
  const requestDisbandTeam = vi.fn();
  const requestSuspendTeam = vi.fn<CoreCommandDeps["requestSuspendTeam"]>(() => true);
  const resumeTeam = vi.fn<CoreCommandDeps["resumeTeam"]>(async () => []);
  const retryProvisioning = vi.fn(
    async (_projectId: string, _teamId: string): Promise<IntentOutcome> => ({ kind: "accepted", op: 0, minted: { project: null, team: null, panes: [] } }),
  );
  const stopAgent = vi.fn(async (_project: Pick<Project, "id" | "instance">, _paneId: string): Promise<IntentOutcome> => accepted({}));
  const restartAgent = vi.fn<CoreCommandDeps["restartAgent"]>(async () => accepted({}));
  const suspendAgent = vi.fn(async (_projectId: string, _paneId: string): Promise<SuspendResult> => ({ kind: "suspending" }));
  const resumeAgent = vi.fn(async (_projectId: string, _paneId: string): Promise<ResumeOutcome> => ({ kind: "resuming" }));
  const lifetime = (ref: CreatePaneRequest["project"]) =>
    projects.find((candidate) => candidate.id === ref.id && candidate.instance === ref.instance);
  let ops = 0;
  /** What the machine answers for what it made: the next op, and its ids. */
  const accepted = (minted: Partial<Minted>): IntentOutcome => {
    ops += 1;
    return { kind: "accepted", op: ops, minted: { project: null, team: null, panes: [], ...minted } };
  };
  /** A new pane's id: twelve digits, as the host draws them, and like those
   * it follows from no pane there is. */
  let drawn = 0;
  const nextPaneId = () => `pane-${100_000_000_000 + ++drawn}`;
  /**
   * The role catalog's seating, as the landing asks it of Rust: by default
   * every member under the role as asked, trimmed. Who may stand on a team
   * is the catalog's, tested in `keepdeck-roles` — no copy of it lives
   * here; a test that needs a refusal says which one the catalog gives.
   */
  const roster = {
    admit: vi.fn((_held: readonly TeamSeat[], asks: readonly string[]): Seating => ({ kind: "seated", seats: asks.map((asked) => ({ address: asked.trim(), roleId: null })) })),
  };
  // The landing, as a double of the machine and the deck owner together: a
  // pane joins the team it names (a team not here refuses), or the team
  // `createTeam` makes, under the role the catalog seats it with — refused
  // by the deck's own cap and the catalog, before anything is written. The
  // ids are the test's predictable ones where production's are the
  // machine's.
  /** `pane` seated under `role` on team `teamId` of `landing` — the team
   * a new one when `fresh` — as the deck's cap and the catalog allow,
   * written into `project`; or the refusal, with nothing written. */
  const seat = (project: Project, landing: Project, teamId: string, fresh: string | null, pane: AgentDraft, role: string, asker: MemberAsker): IntentOutcome => {
    if (teamFull(landing, teamId)) return rejected({ kind: "teamFull" });
    const seated = roster.admit(seatsOnTeam(landing, teamId), [role]);
    if (seated.kind === "refused") {
      const { why, address, open } = seated.refusal;
      return rejected(roleRefused(why.kind, address, open.map((offered) => offered.address)));
    }
    const address = seated.seats[0].address;
    const id = nextPaneId();
    project.teams = landing.teams;
    // The member as the real door writes it — trimmed and sparse — under
    // the address the catalog seated it with; its landing is the view's,
    // never the pane's row.
    const { role: _asked, session: _none, landing: _view, ...kept } = memberDraft(pane, address, asker);
    project.panes.push({ id, ...kept, team: { teamId, role: address, roleId: seated.seats[0].roleId } });
    return accepted({ team: fresh, panes: [id] });
  };
  const createPane = vi.fn(async ({ project: ref, pane, team, role, asker }: CreatePaneRequest): Promise<IntentOutcome> => {
    const project = lifetime(ref);
    if (!project) return GONE;
    if (!project.teams?.some((candidate) => candidate.id === team)) return rejected({ kind: "gone", what: "team" });
    return seat(project, project, team, null, pane, role, asker);
  });
  /**
   * The team door, as a double: a team made at the site it asked for,
   * under the name it gave ("Team N" for none), with its first member
   * seated as `createPane` seats one — or EMPTY, from the person's door —
   * refused, as the deck refuses it, under a name a team here holds.
   */
  const createTeam = vi.fn(async ({ project: ref, name, site, member }: CreateTeamRequest): Promise<IntentOutcome> => {
    const project = lifetime(ref);
    if (!project) return GONE;
    const teamName = name.trim() || nextAutoTeamName(project);
    if (teamNameTaken(project, teamName)) return rejected({ kind: "notTaken", what: "team" });
    const id = testTeamId(teamIdsOf(projects));
    if (site.kind !== "checked") throw new Error("team.create needs a checked directory");
    const landing: Project = {
      ...project, teams: [...(project.teams ?? []), { id, name: teamName, location: { kind: "attached", cwd: site.checked.cwd } }],
    };
    if (member) return seat(project, landing, id, id, member.pane, member.role, member.asker);
    project.teams = landing.teams;
    return accepted({ team: id });
  });
  /** The spawn judge, as the catalog would answer: by default nothing in
   * the way. Who may start what is the catalog's, tested in
   * `keepdeck-roles`; a test that needs a refusal says which one it gives. */
  const judgeSpawn = vi.fn(async (_asker: Asker, _onto: string | null, _held: readonly TeamSeat[], _role: string): Promise<SpawnRefusal | null> => null);
  /** The control judge, as the catalog would answer: nothing in the way. */
  const judgeControl = vi.fn(async (_asker: Asker, _team: string): Promise<ControlRefusal | null> => null);
  /** The lists of models, as the machine that keeps them answers: by default
   * one that has whatever it is asked for. Whether a list has a choice is
   * tested in `keepdeck-model-catalog`; a test says what it lacks. */
  const models = {
    ask: vi.fn<CoreCommandDeps["models"]["ask"]>(async () => ({ kind: "ready", catalog: { models: [] }, age: "fresh", gap: null })),
  };
  /** The machine's word on who works in a folder: here, the teams the deck
   * draws attached there. */
  const previewMcpTeam = vi.fn<CoreCommandDeps["previewMcpTeam"]>(async (project, directory) => {
    const path = normalizePath(directory);
    if (!path || path === "root") return { kind: "refused", refusal: { kind: "directoryRequired" } };
    const folder = project.folders.find((row) => sameDirectory(row.path, path));
    if (!folder || directory.trim() !== directory) return { kind: "refused", refusal: { kind: "folderUnavailable", path } };
    const target = { kind: "projectPath" as const, path };
    const preview = teamPreview(project, folder.id, target, projects.flatMap((row) =>
      (row.teams ?? []).filter((team) => team.location.kind === "attached" && sameDirectory(team.location.cwd, path))
        .map(({ id }) => ({ project: row.id, team: id, user: { kind: "team" as const, team: id, path } })),
    ));
    return preview.kind === "ready"
      ? { kind: "ready", cwd: preview.checked.cwd, site: { kind: "checked", checked: preview.checked, users: preview.users, share: false } }
      : preview;
  });
  const mcpWorktrees = vi.fn<CoreCommandDeps["mcpWorktrees"]>(async () => []);
  const openSettings = vi.fn(() => true);
  const openUsage = vi.fn(() => true);
  // A fake library, not the real one over a mocked IPC: the library's own rules
  // (validation, preconditions, composing a SKILL.md, invalidating the staged
  // views) are pinned in its suite, and what the commands owe is the calls they
  // make.
  const skills = fakeSkillsLibrary();
  const mcpLibrary = fakeMcpLibrary();
  const activityOf = vi.fn<(paneId: string) => PaneActivity | undefined>(
    () => undefined,
  );
  /** Every agent running unless a test says otherwise. */
  const reachOf = vi.fn<(paneId: string) => AgentLifecycle | null>(() => ({ kind: "running" }));
  /** The role catalog as the page holds it — the shipped one — and a create
   * as Rust answers it. What a create comes to is the catalog's, tested in
   * `keepdeck-roles`, so no answer is made up here: by default none is
   * sent, and a test says the one the catalog gives. */
  const roles = {
    catalog: vi.fn<() => RoleCatalog | null>(() => shipped),
    create: vi.fn(async (_asker: Asker, _held: readonly TeamSeat[], _form: CommandForm): Promise<CommandAsked> => ({ kind: "asked", asked: { kind: "notSent" } })),
  };
  /** The real store of what agents say they run on; a pane's process is
   * terminal 1. */
  const paneModels = createPaneModels(() => {});
  const dispose = registerCoreCommands(registry, {
    deck: () => deck,
    agents: () => AGENTS,
    activityOf,
    reachOf,
    reportedModelOf: (paneId, sessionId) => paneModels.last(paneId, 1, sessionId),
    showPane,
    revealPane,
    requestCloseAgent,
    close,
    previewClose,
    teamActs,
    suspendTeam,
    stopAgent,
    restartAgent,
    suspendAgent,
    resumeAgent,
    updateProject,
    createPane,
    createTeam,
    judgeSpawn,
    judgeControl,
    models,
    mcpWorktrees,
    previewMcpTeam,
    activateTeam,
    requestDisbandTeam,
    requestSuspendTeam,
    resumeTeam,
    retryProvisioning,
    openSettings,
    openUsage,
    skills,
    mcpLibrary,
    roles,
  });
  return {
    registry,
    deck,
    paneModels,
    skills,
    mcpLibrary,
    roles,
    activityOf,
    reachOf,
    showPane,
    revealPane,
    requestCloseAgent,
    close,
    previewClose,
    teamActs,
    suspendTeam,
    stopAgent,
    restartAgent,
    suspendAgent,
    resumeAgent,
    updateProject,
    roster,
    createPane,
    createTeam,
    judgeSpawn,
    judgeControl,
    models,
    mcpWorktrees,
    previewMcpTeam,
    activateTeam,
    requestDisbandTeam,
    requestSuspendTeam,
    resumeTeam,
    retryProvisioning,
    openSettings,
    openUsage,
    dispose,
  };
}

export function resetCoreCommandTestState() {
  settingsState.current = null;
  paneTerminals.sessions.clear();
  paneTerminals.sent.splice(0);
  paneTerminals.took = "taken";
}

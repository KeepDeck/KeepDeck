import { teamPreview } from "../../testing/teamPreview";
import { createCommandRegistry } from "../commands/registry";
/**
 * The host the core commands are registered against: the mocked IPC they
 * reach, a deck stub that records what they did, and a fresh registry.
 *
 * Every suite must import THIS module before anything else that reaches the
 * mocked IPC. The doubles below register when this module evaluates, and
 * `../coreCommands` — which every suite also wants — pulls the real
 * `ipc/worktree` in if it is imported first.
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
  type TeamLocation,
  type Workspace,
} from "../../domain/deck";
import { seatOnRoot, testTeamId, type SeatedPane } from "../../domain/deck/teams/testSupport";
import { memberDraft, roleRefused, type AgentDraft, type IntentOutcome, type MemberAsker, type Minted, type OwnerRefusal, type ResumeOutcome, type SuspendResult, type TreeSource } from "../../domain/lifecycle";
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
import { createWorkspaceInstance } from "../../domain/workspaceInstance";
import type { CreatePaneRequest, CreateTeamRequest } from "../agentOrchestrator";
import { fakeMcpLibrary } from "../mcpLibrary.fake";
import { fakeSkillsLibrary } from "../skillsLibrary.fake";
import { createPaneModels } from "../paneModels";
import { registerCoreCommands, type CommandDeck, type CoreCommandDeps } from ".";

const GONE: IntentOutcome = { kind: "refused", refusal: { kind: "notFound" } };
const rejected = (why: OwnerRefusal): IntentOutcome => ({ kind: "refused", refusal: { kind: "rejected", why } });

/** The workspace's folder as the place hint names it for a new worktree. */
export function treeSource(ws: Workspace): TreeSource {
  return { instance: ws.instance, folderId: ws.folders[0].id, checkout: "shown" };
}

/** Where the deck draws a team the machine made at `site`: attached to the
 * folder that exists, or a worktree card heading for its place —
 * the one typed, else the workspace's first. */
function locationAt(ws: Workspace, site: CreateTeamRequest["site"]): TeamLocation {
  switch (site.kind) {
    case "checked":
      return { kind: "attached", cwd: site.checked.cwd };
    case "existing":
      return { kind: "attached", cwd: site.cwd };
    case "new":
      return {
        kind: "provisioning",
        intent: {
          repo: ws.folders[0].path,
          path: site.place?.path ?? `${ws.worktreeBaseDir ?? "/wt"}/kd-${ws.name}-1`,
          branch: site.place?.branch ?? `kd/${ws.name}/1`,
          index: 0,
        },
      };
  }
}

/** The person's call, as it reaches a command: through a plugin it drives
 * — voice — which acts on the person's gesture. */
export const PERSON: CommandSource = { kind: "plugin", pluginId: "keepdeck.voice" };

// Let a command's preview wait here while a test changes the live deck.
export const repoMode = {
  isRepo: false,
  inspect: null as null | (() => Promise<{
    isRepo: boolean;
    head: string;
    branch: string;
  }>),
};
vi.mock("../../ipc/worktree", () => ({
  probeWorktree: async () => ({
    exists: false,
    isWorktree: false,
    empty: false,
    branch: null,
  }),
}));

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

/** A workspace as a case writes it — a pane that names no seat on its root
 * team (`seatOnRoot`). */
export const workspace = ({ panes = [], ...over }: Partial<Omit<Workspace, "panes">> & { panes?: SeatedPane[] }): Workspace =>
  seatOnRoot({ id: "ws-1", instance: createWorkspaceInstance(), name: "web", folders: [{ id: "root", path: "/repo" }], worktreeBaseDir: null, ...over, panes });

/** Two workspaces, ws-1 active and ws-2 not — what every case about addressing
 * one workspace rather than another needs. Beside `workspace` because three
 * suites had each arranged it inline. */
export const twoWorkspaces = (): Workspace[] => [
  workspace({}),
  workspace({ id: "ws-2", name: "site" }),
];

/** A deck stub: the live workspaces array + recording actions. An edit goes
 * through the domain's own transition, as the real action does. */
function fakeDeck(workspaces: Workspace[]) {
  const deck = {
    workspaces,
    activeId: workspaces[0]?.id ?? "",
    viewOf: vi.fn<CommandDeck["viewOf"]>(() => ({})),
    selectWorkspace: vi.fn<CommandDeck["selectWorkspace"]>(),
    renameTeam: vi.fn<CommandDeck["renameTeam"]>(),
  } satisfies CommandDeck;
  return deck;
}

export function setup(workspaces: Workspace[]) {
  const registry = createCommandRegistry();
  const deck = fakeDeck(workspaces);
  const updateWorkspace = vi.fn<CoreCommandDeps["updateWorkspace"]>();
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
    async (_wsId: string, _teamId: string): Promise<IntentOutcome> => ({ kind: "accepted", op: 0, minted: { workspace: null, team: null, panes: [] } }),
  );
  const stopAgent = vi.fn(async (_ws: Pick<Workspace, "id" | "instance">, _paneId: string): Promise<IntentOutcome> => accepted({}));
  const restartAgent = vi.fn<CoreCommandDeps["restartAgent"]>(async () => accepted({}));
  const suspendAgent = vi.fn(async (_wsId: string, _paneId: string): Promise<SuspendResult> => ({ kind: "suspending" }));
  const resumeAgent = vi.fn(async (_wsId: string, _paneId: string): Promise<ResumeOutcome> => ({ kind: "resuming" }));
  const lifetime = (ref: CreatePaneRequest["workspace"]) =>
    workspaces.find((candidate) => candidate.id === ref.id && candidate.instance === ref.instance);
  let ops = 0;
  /** What the machine answers for what it made: the next op, and its ids. */
  const accepted = (minted: Partial<Minted>): IntentOutcome => {
    ops += 1;
    return { kind: "accepted", op: ops, minted: { workspace: null, team: null, panes: [], ...minted } };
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
   * written into `ws`; or the refusal, with nothing written. */
  const seat = (ws: Workspace, landing: Workspace, teamId: string, fresh: string | null, pane: AgentDraft, role: string, asker: MemberAsker): IntentOutcome => {
    if (teamFull(landing, teamId)) return rejected({ kind: "teamFull" });
    const seated = roster.admit(seatsOnTeam(landing, teamId), [role]);
    if (seated.kind === "refused") {
      const { why, address, open } = seated.refusal;
      return rejected(roleRefused(why.kind, address, open.map((offered) => offered.address)));
    }
    const address = seated.seats[0].address;
    const id = nextPaneId();
    ws.teams = landing.teams;
    // The member as the real door writes it — trimmed and sparse — under
    // the address the catalog seated it with; its landing is the view's,
    // never the pane's row.
    const { role: _asked, session: _none, landing: _view, ...kept } = memberDraft(pane, address, asker);
    ws.panes.push({ id, ...kept, team: { teamId, role: address, roleId: seated.seats[0].roleId } });
    return accepted({ team: fresh, panes: [id] });
  };
  const createPane = vi.fn(async ({ workspace: ref, pane, team, role, asker }: CreatePaneRequest): Promise<IntentOutcome> => {
    const ws = lifetime(ref);
    if (!ws) return GONE;
    if (!ws.teams?.some((candidate) => candidate.id === team)) return rejected({ kind: "gone", what: "team" });
    return seat(ws, ws, team, null, pane, role, asker);
  });
  /**
   * The team door, as a double: a team made at the site it asked for,
   * under the name it gave ("Team N" for none), with its first member
   * seated as `createPane` seats one — or EMPTY, from the person's door —
   * refused, as the deck refuses it, under a name a team here holds.
   */
  const createTeam = vi.fn(async ({ workspace: ref, name, site, member }: CreateTeamRequest): Promise<IntentOutcome> => {
    const ws = lifetime(ref);
    if (!ws) return GONE;
    const teamName = name.trim() || nextAutoTeamName(ws);
    if (teamNameTaken(ws, teamName)) return rejected({ kind: "notTaken", what: "team" });
    const id = testTeamId(teamIdsOf(workspaces));
    const landing: Workspace = { ...ws, teams: [...(ws.teams ?? []), { id, name: teamName, location: locationAt(ws, site) }] };
    if (member) return seat(ws, landing, id, id, member.pane, member.role, member.asker);
    ws.teams = landing.teams;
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
  const previewMcpTeam = vi.fn<CoreCommandDeps["previewMcpTeam"]>(async (ws, directory) => {
    if (directory === undefined && ws.worktreeBaseDir && (await repoMode.inspect?.() ?? repoMode).isRepo) {
      return { kind: "ready", cwd: ws.folders[0].path, site: { kind: "new", place: null, base: null, source: treeSource(ws) } };
    }
    const [folder] = ws.folders;
    const target = directory === undefined || directory === "root"
      ? { kind: "main" as const }
      : { kind: "projectPath" as const, path: normalizePath(directory) };
    const path = target.kind === "main" ? folder.path : target.path;
    const preview = teamPreview(ws, folder.id, target, workspaces.flatMap((row) =>
      (row.teams ?? []).filter((team) => team.location.kind === "attached" && sameDirectory(team.location.cwd, path))
        .map(({ id }) => ({ workspace: row.id, team: id, user: { kind: "team" as const, team: id, path } })),
    ));
    return preview.kind === "ready"
      ? { kind: "ready", cwd: preview.checked.cwd, site: { kind: "checked", checked: preview.checked, users: preview.users, share: false } }
      : preview;
  });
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
    updateWorkspace,
    createPane,
    createTeam,
    judgeSpawn,
    judgeControl,
    models,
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
    updateWorkspace,
    roster,
    createPane,
    createTeam,
    judgeSpawn,
    judgeControl,
    models,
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
  repoMode.isRepo = false;
  repoMode.inspect = null;
  settingsState.current = null;
  paneTerminals.sessions.clear();
  paneTerminals.sent.splice(0);
  paneTerminals.took = "taken";
}

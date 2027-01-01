import type { ModelChoice } from "@keepdeck/plugin-api";
import { modelChoiceOf } from "../agents";
import { emptyJournal } from "../journal";
import type { DeckState, WorkspaceView } from "./reducer";
import { ALL_TEAMS } from "./workspaceView";
import type { Pane, WorktreeIntent } from "./panes";
import { sameDirectory } from "./teams/claims";
import { paneProvisioning, startFromTeam } from "./roots";
import { liveSpotlights } from "./spotlights";
import {
  parseWorkspaceMark,
  resolveActiveId,
  workspaceIdsAreUnique,
  type ArchiveWarnings,
  type ProjectFolder,
  type Workspace,
  type WorkspaceArchived,
} from "./workspaces";
import {
  placementFromFields,
  placementToFields,
  teamIdsAreUnique,
  teamIdsOf,
  teamsOf,
  type PlacementFields,
  type Team,
} from "./teams";
import { collectExtras } from "../json";
import { createWorkspaceInstance } from "../workspaceInstance";
import { MAX_PANES } from "./layout";

/**
 * Deck persistence — schema, serialization and hydration ([F7]).
 *
 * The Rust side stores the JSON as an OPAQUE string (`deck_state_load`/
 * `deck_state_save` in src-tauri/src/state.rs): every bit of schema knowledge —
 * validation, versioning, future migrations — lives here, next to the model it
 * mirrors, where it's pure and unit-testable. There is deliberately no Rust DTO
 * to keep in sync.
 *
 * Hydration parks every pane and keeps its conversation binding. A pause
 * lasts for the current session. When a worktree creation or fork was in
 * flight, the lifecycle machine recovers it from its journal at boot.
 */

import { DECK_MIN_READER, DECK_STATE_VERSION, floorOf, migrateDeck } from "../migrations";
import { isJsonRecord, parseInstant } from "@keepdeck/plugin-api";

export { DECK_STATE_VERSION } from "../migrations";

/** What hydration yields: the restored state, and what rides beside it. Ids
 * are minted by the lifecycle machine, from the deck it is handed at boot,
 * so hydration seeds no mint. */
export interface HydratedDeck {
  /** Revision before climbing the ladder. */
  version: number;
  state: DeckState;
  /** Unknown top-level keys of the stored document (a newer revision's
   * fields) — handed back to `serializeDeck` so saves never strip them. */
  docExtras: Record<string, unknown>;
  /** The revision and floor a NEWER revision wrote the stored document at,
   * one this build may read — read off the document itself, or off the
   * `newer` key a save of this build kept them under — and handed back to
   * `serializeDeck`, so the floor that revision set outlives every save and
   * launch while the file says the shape this build wrote: its own
   * revision, as every build stamps, so the newer build's ladder still
   * repairs it. None for a document of this revision or older, or one whose
   * kept revision is not above this build's — a build that knows that
   * revision's rules sets its floor itself. */
  newer: { version: number; floor: number } | null;
}

/** What the person is told about how the stored deck was read — a code,
 * worded in presentation: a file older than this build reads was set
 * aside, and why. */
export type DeckNotice = { kind: "tooOld"; version: number };

/** How reading the stored deck ended. `corrupt` quarantines (evidence kept,
 * fresh start); `tooOld` quarantines the same way, and the person is told
 * the file was older than this build reads; `incompatible` PARKS the
 * session — the file needs a newer reader and must stay untouched, so
 * saving is disabled entirely. */
export type HydrateDeckResult =
  | { kind: "ok"; deck: HydratedDeck }
  | { kind: "corrupt"; preserve?: boolean }
  | DeckNotice
  | { kind: "incompatible"; version: number; minVersion: number };

/** Serialize the deck for storage. A pane keeps its session binding so
 * an explicit start can resume it. A workspace's view is written inside it
 * (`view`, since v12). The selected tool survives a restart. The dock
 * itself starts closed, with no detached window or hidden placements. */
export function serializeDeck(
  state: DeckState,
  docExtras: Record<string, unknown> = {},
  /** The revision and floor a newer revision wrote the document at — see
   * [`HydratedDeck.newer`]. */
  newer: { version: number; floor: number } | null = null,
): string {
  // Extras spread FIRST at every level, so the keys this build owns always
  // win — a newer revision's fields ride along, never override.
  const persisted: Record<string, unknown> = {
    ...docExtras,
    version: DECK_STATE_VERSION,
    minVersion: Math.max(DECK_MIN_READER, newer?.floor ?? DECK_MIN_READER),
    ...(newer !== null && { newer: { version: newer.version, minVersion: newer.floor } }),
    activeId: state.activeId,
    // Sparse: before any team was on screen there is no list.
    ...(state.recentTeams.length > 0 && { recentTeams: state.recentTeams }),
    workspaces: state.workspaces.map((ws) => {
      const view = storedView(state.viewByWs[ws.id]);
      return {
      ...ws.extras,
      id: ws.id,
      name: ws.name,
      // Sparse: only letters the person chose.
      ...(ws.mark !== undefined && { mark: ws.mark }),
      cwd: ws.folders?.[0]?.path ?? ws.cwd,
      folders: ws.folders ?? [{ id: "root", path: ws.cwd }],
      worktreeBaseDir: ws.worktreeBaseDir,
      ...(ws.lastModels !== undefined && { lastModels: ws.lastModels }),
      // Sparse: only a workspace put away carries the marker, written whole.
      ...(ws.archived !== undefined && { archived: ws.archived }),
      // Sparse: a workspace the person left at its defaults writes no view.
      ...(view !== undefined && { view }),
      // Sparse: an empty bag (the last slot just got deleted) never hits disk.
      ...(ws.plugins !== undefined &&
        Object.keys(ws.plugins).length > 0 && { plugins: ws.plugins }),
      // The team objects, sparse like the field: a workspace with none writes
      // no key. A team's placement goes to disk as the two fields a pane's
      // did — the directory and branch, or the create's intent alone (its
      // status is this run's; hydration stamps its own).
      ...(ws.teams !== undefined &&
        ws.teams.length > 0 && {
          teams: ws.teams.map((team) => {
            const placement = placementToFields(team.location);
            return {
              ...team.extras,
              id: team.id,
              name: team.name,
              target: teamTarget(ws, team),
              ...(placement.cwd !== undefined && { cwd: placement.cwd }),
              ...(placement.branch !== undefined && { branch: placement.branch }),
              ...(placement.provisioning !== undefined && {
                provisioning: placement.provisioning,
              }),
            };
          }),
        }),
      panes: ws.panes.map((p) => ({
          ...p.extras,
          id: p.id,
          agentType: p.agentType,
          // Sparse: only the armed mode hits disk.
          ...(p.yolo === true && { yolo: true }),
          ...(p.modelChoice !== undefined && { modelChoice: p.modelChoice }),
          // A remote endpoint is independent of the local start directory.
          ...(p.location !== undefined && { remoteEndpoint: p.location.endpoint }),
          ...(p.name !== undefined && { name: p.name }),
          ...(p.autoTitle !== undefined && { autoTitle: p.autoTitle }),
          // Membership goes to disk by ID, always: every agent is on a team,
          // and the reader takes a pane without one as damage. A team
          // describes a piece of work in progress, so it outlives a restart.
          // The role beside the address is sparse: only a place that names
          // one writes it.
          team: {
            teamId: p.team.teamId,
            role: p.team.role,
            ...(p.team.roleId !== null && { roleId: p.team.roleId }),
            ...(p.team.assignmentUuid !== undefined && { assignmentUuid: p.team.assignmentUuid }),
          },
          start: p.start ?? startFromTeam(ws, p),
          ...(p.session !== undefined && { session: p.session }),
        })),
      };
    }),
  };
  return JSON.stringify(persisted);
}

/** A workspace's view as it goes to disk: its durable fields over the ones
 * a newer revision wrote, or nothing when none is left. */
function storedView(view: WorkspaceView | undefined): Record<string, unknown> | undefined {
  if (view === undefined) return undefined;
  const stored: Record<string, unknown> = {
    ...view.extras,
    ...(view.focus !== undefined && { focus: view.focus }),
    ...(view.select !== undefined && { select: view.select }),
    ...(view.teamOpen !== undefined && { teamOpen: view.teamOpen }),
    ...(view.dockTab !== undefined && { dockTab: view.dockTab }),
    ...(view.foldedEpics !== undefined && { foldedEpics: view.foldedEpics }),
    ...(view.foldedGroups !== undefined && { foldedGroups: view.foldedGroups }),
    ...(view.tasksBy !== undefined && { tasksBy: view.tasksBy }),
    ...(view.recentTasks !== undefined && { recentTasks: view.recentTasks }),
  };
  return Object.keys(stored).length > 0 ? stored : undefined;
}

/** A workspace's stored view, read against what the workspace holds: the
 * selection must name one of its panes, each team's spotlight (maximize)
 * must also still RESOLVE — a solo team is never maximized, and a stale key
 * would otherwise maximize the wrong pane as soon as a second pane joins — and
 * the open team must be one of its teams; anything else is dropped, and the
 * stage shows its defaults. The folded epics are kept as written — the
 * board they name is not read yet; the list asks it — and so are the tasks
 * opened last and, while the workspace has the team, a team's folded groups. Undefined when
 * nothing of it stands. */
function readView(value: unknown, ws: Workspace): WorkspaceView | undefined {
  if (!isJsonRecord(value)) return undefined;
  const paneIds = new Set(ws.panes.map((pane) => pane.id));
  const view: WorkspaceView = {};
  if (typeof value.select === "string" && paneIds.has(value.select)) view.select = value.select;
  // Registrations can arrive after hydration. The dock resolves this key
  // against the available views each time it presents the workspace.
  if (typeof value.dockTab === "string" && value.dockTab.trim()) view.dockTab = value.dockTab;
  const focus = Array.isArray(value.focus)
    ? liveSpotlights(ws, value.focus.filter((id): id is string => typeof id === "string"))
    : undefined;
  if (focus !== undefined) view.focus = focus;
  if (typeof value.teamOpen === "string" && teamsOf(ws).some((team) => team.id === value.teamOpen)) {
    view.teamOpen = value.teamOpen;
  }
  const foldedEpics = readNames(value.foldedEpics);
  if (foldedEpics.length > 0) view.foldedEpics = foldedEpics;
  const foldedGroups = readFoldedGroups(value.foldedGroups, ws);
  if (foldedGroups !== undefined) view.foldedGroups = foldedGroups;
  // By status is no word, and so is one this build does not know.
  if (value.tasksBy === "parent") view.tasksBy = value.tasksBy;
  const recentTasks = readNames(value.recentTasks);
  if (recentTasks.length > 0) view.recentTasks = recentTasks;
  const extras = collectExtras(value, VIEW_KNOWN_KEYS);
  if (Object.keys(extras).length > 0) view.extras = extras;
  return Object.keys(view).length > 0 ? view : undefined;
}

/**
 * What must reach disk at once rather than with the debounced save — as one
 * comparable key. The deck changes many times a second while agents work,
 * and almost all of it can wait; these facts cannot, because losing them to
 * a quit costs a decision or a conversation: which session each pane is
 * bound to (the resume key), its assignment, worktree creation in flight,
 * and which workspaces are archived, including their phase and any owed
 * cleanup. The persistence layer flushes whenever this key changes.
 */
export function deckImmediateKey(state: Pick<DeckState, "workspaces">): string {
  return state.workspaces
    .map(
      (workspace) =>
        `${workspace.id}${archiveKey(workspace.archived)}:${workspace.panes
          .map((pane) => `${pane.id}@${pane.team.assignmentUuid ?? ""}=${pane.session?.id ?? ""}${paneProvisioning(workspace, pane) ? "+wip" : ""}`)
          .join(",")}`,
    )
    .join(";");
}

function archiveKey(archived: WorkspaceArchived | undefined): string {
  if (!archived) return "";
  const owed = archived.warnings;
  return `@${archived.phase}${owed ? `!${owed.reaps.join("|")}${owed.disarm ? "+disarm" : ""}` : ""}`;
}

/**
 * Restore a deck from stored JSON. Returns `null` for anything unusable —
 * unparsable JSON, an unknown version, a malformed shape — so the caller can
 * quarantine the file and start empty instead of crashing on state.
 *
 * Panes come back parked. Restore a visible workspace and drop focus
 * and selection entries pointing at unknown ids.
 */
export function hydrateDeck(json: string): HydrateDeckResult {
  let corrupt: HydrateDeckResult = { kind: "corrupt" };
  let parsed: unknown;
  try {
    parsed = JSON.parse(json);
  } catch {
    return corrupt;
  }
  if (!isJsonRecord(parsed)) return corrupt;
  const outcome = migrateDeck(parsed);
  if (outcome.kind === "incompatible" || outcome.kind === "tooOld") return outcome;
  if (outcome.kind === "unusable") return corrupt;
  const raw = outcome.doc;
  const version = Number(parsed.version);
  const bound = version >= 19;
  // A damaged reference is not permission to discard a project and
  // reconcile its stores against a new, empty deck.
  if (bound) corrupt = { kind: "corrupt", preserve: true };
  if (!Array.isArray(raw.workspaces)) return corrupt;

  const workspaces: Workspace[] = [];
  for (const w of raw.workspaces) {
    const ws = readWorkspace(w, bound);
    if (!ws) return corrupt;
    workspaces.push(ws);
  }
  // Duplicate ids make every by-id selector ambiguous and one close removes
  // several rows. Old buggy builds could persist them, so quarantine rather
  // than restoring a deck that violates the state owner's core invariant.
  if (!workspaceIdsAreUnique(workspaces)) return corrupt;
  // The same for teams, deck-wide: a team id is a mail address across
  // workspaces, and a repeated one would deliver to whichever came first.
  // Every mint — the random one, and v10→v11's single deck-wide counter —
  // keeps them unique, so only a damaged or hand-edited file trips this.
  if (!teamIdsAreUnique(workspaces)) return corrupt;

  const activeId = resolveActiveId(
    workspaces,
    typeof raw.activeId === "string" ? raw.activeId : "",
  );

  // Each workspace's view, from inside it (v12); the reader above already
  // turned away any document whose workspaces it could not read, so the
  // two lists stand index for index.
  const viewByWs: Record<string, WorkspaceView> = {};
  raw.workspaces.forEach((value, at) => {
    const view = readView(isJsonRecord(value) ? value.view : undefined, workspaces[at]);
    if (view !== undefined) viewByWs[workspaces[at].id] = view;
  });

  const teams = teamIdsOf(workspaces);
  return {
    kind: "ok",
    deck: {
      version,
      state: {
        workspaces,
        activeId,
        viewByWs,
        // Those the deck still has; a file from before the list has none.
        recentTeams: readNames(raw.recentTeams).filter((id) => teams.has(id)),
        // deck.json carries no journal — the reducer's `hydrate` keeps the
        // live slice, and journal.jsonl hydrates separately after.
        journal: emptyJournal,
      },
      docExtras: collectExtras(raw, DOC_KNOWN_KEYS),
      newer: newerOf(raw),
    },
  };
}

/** The revision and floor a NEWER revision wrote the document at — the
 * highest revision it has been under, so a floor set further up the line
 * survives the builds between, under the document's one floor, which holds
 * the kept one too: for a document a newer revision wrote, the larger of
 * its revision and the one it kept; else the pair a save kept, while the
 * revision it names is above this build's; else none. */
function newerOf(raw: Record<string, unknown>): { version: number; floor: number } | null {
  const kept = isJsonRecord(raw.newer) && typeof raw.newer.version === "number" && typeof raw.newer.minVersion === "number"
    ? { version: raw.newer.version, floor: raw.newer.minVersion }
    : null;
  if (typeof raw.version === "number" && raw.version > DECK_STATE_VERSION) {
    return { version: Math.max(raw.version, kept?.version ?? raw.version), floor: floorOf(raw, raw.version) };
  }
  return kept !== null && kept.version > DECK_STATE_VERSION ? kept : null;
}

/** The top-level keys this build owns; everything else is a doc extra. */
const DOC_KNOWN_KEYS: ReadonlySet<string> = new Set([
  "version",
  "minVersion",
  "activeId",
  "recentTeams",
  // Retired at v12, when a workspace's view moved inside it: known so a
  // stray copy beside a v12 document is dropped, not carried.
  "focusByWs",
  "selectByWs",
  "teamOpenByWs",
  // Retired: which workspaces the old rail listed teams under. Known so an
  // older file's map is dropped on read rather than carried as an extra.
  "railExpandedByWs",
  "workspaces",
  // The revision and floor a newer revision wrote the document at (v16):
  // owned, so a revision this build knows the rules of drops it.
  "newer",
]);

const WS_KNOWN_KEYS: ReadonlySet<string> = new Set([
  "id",
  // Runtime-owned: ignore a hand-written/stale persisted value instead of
  // preserving it as a forward-compatible extra.
  "instance",
  "name",
  "mark",
  "cwd",
  "folders",
  "worktreeBaseDir",
  "lastModels",
  // NOT listed: "setup" — deck v5's one-time worktree command, retired with
  // the create-time agent batch that was its only runner. Leaving it unknown
  // routes an older document's value into `extras`, so it survives every save
  // round-trip verbatim instead of being dropped from the user's file.
  "plugins",
  "teams",
  "panes",
  "view",
  "archived",
]);

/** The remembered models, each entry on its own: one that names no choice is
 * dropped, and that agent opens on its CLI's own settings. */
function readLastModels(value: unknown): Record<string, ModelChoice> | undefined {
  if (!isJsonRecord(value)) return undefined;
  const kept = Object.entries(value).flatMap(([agent, stored]) => {
    const choice = modelChoiceOf(stored);
    return choice ? [[agent, choice] as const] : [];
  });
  return kept.length > 0 ? Object.fromEntries(kept) : undefined;
}

/** The groups folded on each team's board: a list for each team the
 * workspace has, and nothing where one was never written — folding nothing
 * is the person's choice, and stands as written. */
function readFoldedGroups(value: unknown, ws: Workspace): Record<string, readonly string[]> | undefined {
  if (!isJsonRecord(value)) return undefined;
  const lists = [...teamsOf(ws).map((team) => team.id), ALL_TEAMS];
  const byTeam = lists.flatMap((id) => (Array.isArray(value[id]) ? [[id, readNames(value[id])] as const] : []));
  return byTeam.length > 0 ? Object.fromEntries(byTeam) : undefined;
}

/** Names — folded epics or groups, tasks opened last — as a hand edit may have left them: the non-empty
 * strings, each once (its latest place). Whether one names an epic, a task
 * or a status is the board's: the dialog asks only what it shows, and
 * writes only that. */
function readNames(value: unknown): string[] {
  if (!Array.isArray(value)) return [];
  const names = value.filter((name): name is string => typeof name === "string" && name !== "");
  return names.filter((name, at) => names.indexOf(name, at + 1) < 0);
}

/** A stored view's keys this build owns: the durable ones, and the
 * session-only ones a hand edit might write — dropped, never carried. */
const VIEW_KNOWN_KEYS: ReadonlySet<string> = new Set([
  "focus",
  "select",
  "teamOpen",
  "foldedEpics",
  "foldedGroups",
  "tasksBy",
  "recentTasks",
  "dock",
  "dockTab",
  "minimized",
  "suspendedTray",
]);

const TEAM_KNOWN_KEYS: ReadonlySet<string> = new Set([
  "id",
  "name",
  "cwd",
  "branch",
  "target",
  "provisioning",
]);

const PANE_KNOWN_KEYS: ReadonlySet<string> = new Set([
  "id",
  "start",
  "agentType",
  "yolo",
  "modelChoice",
  "remoteEndpoint",
  "name",
  "autoTitle",
  "team",
  "session",
  "idle", // Consume old pause markers so they never ride along in extras.
]);

export function teamTarget(ws: Workspace, team: Team): NonNullable<Team["target"]> {
  if (team.location.kind === "provisioning") return team.target?.kind === "pending" ? team.target : { kind: "pending" };
  if (team.target && team.target.kind !== "pending") return team.target;
  return sameDirectory(team.location.cwd, ws.folders?.[0]?.path ?? ws.cwd) ? { kind: "main", folderId: ws.folders?.[0].id ?? "root" } : { kind: "legacy" };
}

function readFolders(value: unknown, cwd: string): ProjectFolder[] | null {
  if (!Array.isArray(value)) return null;
  const folders: ProjectFolder[] = [];
  for (const folder of value) {
    if (!isJsonRecord(folder)) return null;
    const { id, path, identity, gitIdentity, sessionOrigins } = folder;
    if (sessionOrigins !== undefined && (!Array.isArray(sessionOrigins) ||
      sessionOrigins.some((row: unknown) => !isJsonRecord(row) ||
        (row.otherFolderIds !== undefined && (!Array.isArray(row.otherFolderIds) ||
          row.otherFolderIds.some((id: unknown) => typeof id !== "string" || !id.trim()))) ||
        typeof row.cwd !== "string" || !row.cwd.startsWith("/") || !isJsonRecord(row.conversation) ||
        typeof row.conversation.agent !== "string" || !row.conversation.agent.trim() ||
        typeof row.conversation.session !== "string" || !row.conversation.session.trim()))) return null;
    if (identity !== undefined && typeof identity !== "string") return null;
    if (gitIdentity !== undefined && (!isJsonRecord(gitIdentity) ||
      typeof gitIdentity.root !== "string" || typeof gitIdentity.common !== "string" ||
      (gitIdentity.identity !== undefined && typeof gitIdentity.identity !== "string"))) return null;
    if (typeof id !== "string" || !id.trim() ||
      typeof path !== "string" || !path.trim() ||
      folders.some((prior) => prior.id === id || sameDirectory(prior.path, path))) return null;
    folders.push({ ...folder, id, path });
  }
  return folders[0]?.path === cwd ? folders : null;
}

function readTarget(value: unknown, team: Team, folders: ProjectFolder[]): Team["target"] {
  if (!isJsonRecord(value)) return;
  const at = team.location;
  if (at.kind === "provisioning") return value.kind === "pending" ? { ...value, kind: "pending" } : undefined;
  if (value.kind === "legacy" && at.cwd.trim()) return { ...value, kind: "legacy" };
  if (value.kind === "linked" && typeof value.folderId === "string" && folders.some((folder) => folder.id === value.folderId)
    && typeof value.path === "string" && value.path.startsWith("/") && sameDirectory(value.path, at.cwd)
    && isJsonRecord(value.registration)) {
    const { checkout, admin } = value.registration;
    if (typeof checkout === "string" && checkout.trim() && typeof admin === "string" && admin.trim()) {
      return { ...value, kind: "linked", folderId: value.folderId, path: value.path, registration: { ...value.registration, checkout, admin } };
    }
  }
  if (value.kind === "main" && typeof value.folderId === "string" &&
    folders.some((folder) => folder.id === value.folderId && sameDirectory(folder.path, at.cwd))) {
    return { ...value, kind: "main", folderId: value.folderId };
  }
}

function readStart(value: unknown, team: Team, pane: Pane): Pane["start"] {
  if (!isJsonRecord(value)) return;
  if (value.kind === "unresolved") {
    const row = value.original;
    if (!isJsonRecord(row) || !pane.session?.id || row.sessionId !== pane.session.id || row.agent !== pane.agentType ||
      typeof row.cwd !== "string" || !row.cwd.trim() || (row.branch !== undefined && typeof row.branch !== "string")) return;
    return { ...value, kind: "unresolved", original: { ...row, agent: row.agent, sessionId: row.sessionId, cwd: row.cwd } };
  }
  if (value.kind === "pending" && team.location.kind === "provisioning") return { ...value, kind: "pending" };
  if (value.kind !== "fixed" || typeof value.cwd !== "string" || !value.cwd.trim()) return;
  if (value.branch !== undefined && typeof value.branch !== "string") return;
  return { ...value, kind: "fixed", cwd: value.cwd };
}

function readWorkspace(value: unknown, bound: boolean): Workspace | null {
  if (!isJsonRecord(value)) return null;
  const { id, name, cwd, worktreeBaseDir } = value;
  if (typeof id !== "string" || typeof name !== "string" || typeof cwd !== "string")
    return null;
  if (worktreeBaseDir !== null && typeof worktreeBaseDir !== "string") return null;
  if (!Array.isArray(value.panes)) return null;
  if (value.teams !== undefined && !Array.isArray(value.teams)) return null;

  const folders = bound ? readFolders(value.folders, cwd) : undefined;
  if (folders === null) return null;
  // Teams first: a pane's membership names one by id, and an id that names
  // no team here is damage.
  const teams: Team[] = [];
  const teamIds = new Set<string>();
  for (const t of value.teams ?? []) {
    const team = readTeam(t);
    if (!team || teamIds.has(team.id)) return null;
    if (folders) {
      if (!isJsonRecord(t)) return null;
      const target = readTarget(t.target, team, folders);
      if (!target) return null;
      team.target = target;
    }
    teamIds.add(team.id);
    teams.push(team);
  }

  const panes: Pane[] = [];
  for (const p of value.panes) {
    const pane = readPane(p, teamIds);
    if (!pane) return null;
    if (folders) {
      const team = teams.find((row) => row.id === pane.team.teamId);
      if (!team || !isJsonRecord(p)) return null;
      const start = readStart(p.start, team, pane);
      if (!start) return null;
      pane.start = start;
    }
    panes.push(pane);
  }
  // Every creation path clamps a TEAM to MAX_PANES, so an oversized
  // (hand-edited) roster is a document no build wrote: it quarantines like
  // any other malformed shape.
  const rosterSizes = new Map<string, number>();
  for (const pane of panes) {
    rosterSizes.set(pane.team.teamId, (rosterSizes.get(pane.team.teamId) ?? 0) + 1);
  }
  for (const size of rosterSizes.values()) {
    if (size > MAX_PANES) return null;
  }
  const ws: Workspace = {
    id,
    instance: createWorkspaceInstance(),
    ...(folders && { folders }),
    name,
    cwd,
    worktreeBaseDir,
    panes,
    ...(teams.length > 0 && { teams }),
  };
  // Parsed unconditionally, like `run` — a plugin's slot must survive a
  // load-and-save even while the plugin system experiment is off.
  const plugins = readWorkspacePlugins(value.plugins);
  if (plugins) ws.plugins = plugins;
  const archived = readArchived(value.archived);
  if (archived) ws.archived = archived;
  // Letters this build cannot take (too long, not text) are no letters: the
  // mark goes back to the name's — nothing about them is worth a quarantine.
  if (typeof value.mark === "string") {
    const parsed = parseWorkspaceMark(value.mark);
    if ("mark" in parsed && parsed.mark !== undefined) ws.mark = parsed.mark;
  }
  const lastModels = readLastModels(value.lastModels);
  if (lastModels) ws.lastModels = lastModels;
  const extras = collectExtras(value, WS_KNOWN_KEYS);
  if (Object.keys(extras).length > 0) ws.extras = extras;
  return ws;
}

/** The instant a marker reads when the document's own cannot be read. */
const ARCHIVED_AT_UNKNOWN = new Date(0).toISOString();

/**
 * A workspace's archive marker as the document spells it; absent, none.
 *
 * A marker this build cannot read — a phase it does not know, an instant
 * that is not one, a damaged warnings list — fails CLOSED: the workspace
 * stays put away and reads `"archiving"`, so boot repair stops whatever
 * could run there and settles the archive. Reading it as absent would bring
 * an archived workspace back unasked and start its agents.
 */
function readArchived(value: unknown): WorkspaceArchived | undefined {
  if (value === undefined) return undefined;
  if (!isJsonRecord(value)) return { at: ARCHIVED_AT_UNKNOWN, phase: "archiving" };
  const at = typeof value.at === "string" && parseInstant(value.at) !== null ? value.at : null;
  const warnings = value.warnings === undefined ? undefined : readArchiveWarnings(value.warnings);
  const phase = value.phase === "archiving" || value.phase === "archived" ? value.phase : null;
  if (at === null || phase === null || warnings === null) {
    return { at: at ?? ARCHIVED_AT_UNKNOWN, phase: "archiving" };
  }
  return { at, phase, ...(warnings !== undefined && { warnings }) };
}

function readArchiveWarnings(value: unknown): ArchiveWarnings | null {
  if (!isJsonRecord(value)) return null;
  const { reaps, disarm } = value;
  if (!Array.isArray(reaps) || !reaps.every((id) => typeof id === "string")) return null;
  if (typeof disarm !== "boolean") return null;
  return { reaps: [...reaps], disarm };
}

/** One team as the document spells it. `id`, a non-blank `name` and a
 * placement are required: the placement is read from the directory and
 * branch fields, or the create in flight, and folded by the placement rule,
 * of which only a directory or a create is a team's. Every team is born
 * with one, so a team without — a branch alone, nothing at all — is not one
 * this deck wrote, and the document is damaged. A create in flight comes
 * back as it was; the lifecycle machine settles it at boot. */
function readTeam(value: unknown): Team | null {
  if (!isJsonRecord(value)) return null;
  if (typeof value.id !== "string" || !value.id) return null;
  if (typeof value.name !== "string") return null;
  const name = value.name.trim();
  if (!name) return null;
  const placement: PlacementFields = {};
  if (typeof value.cwd === "string") placement.cwd = value.cwd;
  if (typeof value.branch === "string") placement.branch = value.branch;
  const provisioning = readProvisioning(value.provisioning);
  if (provisioning) placement.provisioning = provisioning;
  const location = placementFromFields(placement);
  if (location?.kind !== "attached" && location?.kind !== "provisioning") return null;
  const team: Team = { id: value.id, name, location };
  const extras = collectExtras(value, TEAM_KNOWN_KEYS);
  if (Object.keys(extras).length > 0) team.extras = extras;
  return team;
}

function readPane(
  value: unknown,
  /** The ids of the workspace's teams: a membership naming any other id is
   * damage. */
  teamIds: ReadonlySet<string>,
): Pane | null {
  if (!isJsonRecord(value)) return null;
  if (typeof value.id !== "string") return null;
  // Any non-empty string id is kept verbatim: the id set is OPEN (agents
  // come from plugins) and hydration runs BEFORE plugin bootstrap, so a
  // catalog check here would misfire on every boot. A pane whose plugin is
  // absent surfaces "agent unavailable" at render time — silently degrading
  // it to a default agent would resume the wrong CLI in its directory. A
  // pane that names no agent at all is not one this reader can run: the
  // ladder gave every stored pane its agent (v14), so it was written so.
  if (typeof value.agentType !== "string" || !value.agentType) return null;
  // Every agent is on a team (v11 seated every stored pane on one, and no
  // path since writes one off it), so a membership is required, and it is
  // whole: an id this workspace holds and a role that is not blank. A pane
  // with no team, one whose team is not here, or one with no role is not one
  // this deck could have written — the document is damaged. The role is
  // trimmed on the way in, as the role catalog writes it on the way out.
  const team = value.team;
  if (!isJsonRecord(team) || typeof team.teamId !== "string" || typeof team.role !== "string") return null;
  const role = team.role.trim();
  if (!teamIds.has(team.teamId) || !role) return null;
  // The role on the place, when the deck named one beside its address —
  // read as written, whatever it names: whether the place can hold it is
  // the role catalog's. Absent or null is none, which is all either can
  // mean. Anything else but a role's id is damage: nobody can say what it
  // named, and read as none the place would sit as the built-in its
  // address spells.
  const roleId =
    team.roleId === undefined || team.roleId === null ? null : typeof team.roleId === "string" && team.roleId.trim() ? team.roleId.trim() : undefined;
  if (roleId === undefined) return null;
  // Only an absent key is a legacy assignment. Keep malformed values invalid.
  const assignment = team.assignmentUuid === undefined ? {} : { assignmentUuid: typeof team.assignmentUuid === "string" ? team.assignmentUuid : "" };
  const pane: Pane = { id: value.id, agentType: value.agentType, team: { teamId: team.teamId, role, roleId, ...assignment }, idle: { reason: "parked" } };
  // Strictly `true` — any other value degrades to the safe default (off),
  // matching the sparse write above.
  if (value.yolo === true) pane.yolo = true;
  // The pane's own placement: a truthy endpoint makes it remote, whatever
  // else the document says. Truthy rather than present, matching the
  // predicate this replaced: an empty endpoint is the non-remote degenerate
  // case. The pane's directory is its team's.
  if (typeof value.remoteEndpoint === "string" && value.remoteEndpoint) {
    pane.location = { kind: "remote", endpoint: value.remoteEndpoint };
  }
  // One this build cannot read is none: the pane starts with its agent's
  // own model.
  const choice = modelChoiceOf(value.modelChoice);
  if (choice && !pane.location) pane.modelChoice = choice;
  if (typeof value.name === "string") pane.name = value.name;
  if (typeof value.autoTitle === "string") pane.autoTitle = value.autoTitle;
  const session = value.session;
  if (
    isJsonRecord(session) &&
    typeof session.id === "string" &&
    typeof session.boundAt === "string"
  ) {
    pane.session = { id: session.id, boundAt: session.boundAt };
  }
  const extras = collectExtras(value, PANE_KNOWN_KEYS);
  if (Object.keys(extras).length > 0) pane.extras = extras;
  return pane;
}

/** Tolerant read of a persisted plugin-slot bag: `null` for anything that
 * isn't a plain object (the workspace simply has no plugin state, degrading
 * like a bad `run` config rather than rejecting the deck). A valid bag's
 * entries are kept VERBATIM — a slot's content is the owning plugin's
 * business, never validated below the persistence boundary (mirrors the
 * unknown-agentType degradation above, one level up: only the bag shape is
 * ours). */
function readWorkspacePlugins(value: unknown): Record<string, unknown> | null {
  if (!isJsonRecord(value)) return null;
  return { ...value };
}

/** The persisted worktree-create intent, or `null` when absent/malformed —
 * a bad intent degrades the pane to a plain idle one instead of rejecting
 * the deck (mirrors the agentType degradation above).
 *
 * A `workspace` key — the name an older build wrote into every intent — is
 * ignored: the branch name is built from the workspace's live name when the
 * create is issued, so nothing on disk is a source for it. The key leaves the
 * file on the next save; it is not kept as an extra, since extras are
 * collected at the pane's top level and never inside a slot. */
function readProvisioning(value: unknown): WorktreeIntent | null {
  if (!isJsonRecord(value)) return null;
  if (
    typeof value.repo !== "string" ||
    typeof value.index !== "number" ||
    // A document written before agents arrived one at a time may hold a card
    // whose directory was the backend's to assign (`baseDir`, no `path`).
    // Nothing can place that any more, so it degrades like any other malformed
    // intent rather than restoring as a card whose Retry cannot work.
    typeof value.path !== "string"
  )
    return null;
  // Built in the order the factory writes the fields, so a card that
  // round-trips through a restart serializes byte for byte as it was saved.
  // Reading them in another order was harmless JSON and a different file.
  const intent: WorktreeIntent = {
    repo: value.repo,
    path: value.path,
    ...(typeof value.branch === "string" && { branch: value.branch }),
    ...(typeof value.base === "string" && { base: value.base }),
    index: value.index,
  };
  return intent;
}

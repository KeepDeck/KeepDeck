/**
 * Where a team starts its sessions, as its form shows it: a project folder,
 * one of that repository's worktrees, or a new worktree made from it. The
 * form is a new team's, or a standing team's that changes its place.
 *
 * The draft holds only what the person chose or typed; null means untouched,
 * and the field shows the suggestion. Every answer is tagged with the
 * selection it was asked for. One of an earlier selection is never shown or
 * sent, even when the person is back on the same folder.
 */
import { isKnownBaseBranch, type AgentLocation } from "../domain/agents";
import {
  baseName,
  findTeamInDeck,
  membersOf,
  normalizePath,
  paneExecutionCwd,
  remoteEndpointOf,
  sameDirectory,
  type GitPosition,
  type ProjectFolder,
  type RepoCheckout,
  type Team,
  type Workspace,
} from "../domain/deck";
import { claimingTeams, type Claim, type LinkedKey, type PreviousTeamTarget, type TreeSource } from "../domain/lifecycle";
import type { Location } from "../ipc/generated/lifecycle/Location";
import type { PlaceHeld } from "../ipc/generated/lifecycle/PlaceHeld";
import { counted } from "./countWords";
import { teamBranchOf, teamHead } from "./teamCardView";

export type PlaceKind = "main" | "existing" | "new";

export const PLACE_WORDS = {
  title: (project?: string) => (project ? `New team in “${project}”` : "New team"),
  changeTitle: (team: string) => `Change working directory · ${team}`,
  current: "Current",
  folder: "Project folder",
  selectFolder: "Select a folder…",
  startIn: "Start in",
  kinds: { main: "Main folder", existing: "Existing worktree", new: "New worktree" } satisfies Record<PlaceKind, string>,
  branch: "New branch",
  base: "Base branch",
  path: "Worktree path",
  choose: "Choose…",
  chooseTitle: "Choose the worktree folder",
  resetPath: "Reset to the suggested path",
  resetBranch: "Reset to the suggested branch",
  reading: "Reading the folder…",
  unreadable: "Could not read this folder. Check that it is available and try again.",
  readingTrees: "Reading worktrees…",
  treesUnavailable: "Could not list the worktrees of this repository.",
  treeGone: "The selected worktree is no longer in this repository. Choose another place.",
  treeUnknown: "Could not verify this worktree",
  noTrees: (folder: string) => `No other worktrees found for ${folder}. Choose New worktree to create one.`,
  detached: (head: string | null) => `detached${head ? ` · ${head.slice(0, 7)}` : ""}`,
  branchRequired: "Branch is required",
  baseUnknown: "No such local branch",
  create: "Create team",
  createTree: "Create worktree & team",
  checking: "Checking…",
  save: "Save",
  saveTree: "Create worktree & save",
  saving: "Saving…",
  newSessionsOnly: "Applies to new sessions only.",
  startsKept: "Existing sessions keep their start folders.",
  filesStay: "Files stay in place.",
} as const;

const HELD_WORDS: Record<PlaceHeld, string> = {
  usageUnknown: "KeepDeck could not verify who uses this folder. Choose another one.",
  team: "A team already uses this folder or branch. Choose another one.",
  creation: "A worktree is being created with this folder or branch. Choose another one.",
  cleanup: "A worktree is being removed from this folder. Choose another one.",
  disk: "Choose a new or empty folder outside other checkouts, and a branch that does not exist yet.",
};

/** Who is in a folder before anything is asked. Sessions saved there are
 * named by the question on sharing, which reads them in full. */
export interface FolderHolders {
  words: string | null;
  /** False while a worktree is made or removed there. */
  available: boolean;
}

/** `asking`: the team that chooses a place. It is no reason to warn itself. */
export function folderHolders(claims: readonly Claim[], workspace: string, workspaces: readonly Workspace[], asking?: string): FolderHolders {
  if (claims.some((claim) => claim.kind === "creation")) return { words: "Being created", available: false };
  if (claims.some((claim) => claim.kind === "removal")) return { words: "Being removed", available: false };
  const claiming = claimingTeams(claims);
  const teams = claiming.flatMap((id) => {
    if (id === asking) return [];
    const found = findTeamInDeck(workspaces, id);
    if (!found) return [];
    return [found.workspace.id === workspace ? found.team.name : `${found.team.name} · ${found.workspace.name}`];
  });
  if (teams.length) return { words: `In use by ${teams.join(", ")}`, available: true };
  // Its sessions there have no team's name on them: most likely its own.
  const own = asking !== undefined && claiming.includes(asking);
  return { words: claims.length && !own ? "In use" : null, available: true };
}

/** A worktree as it was listed. Another one made at its path is not it. */
export interface PickedTree {
  path: string;
  registration: LinkedKey;
}

/** Null for a worktree no team can be started in: its folder is gone, or its
 * registration could not be proved. */
export function pickable({ path, registration, prunable }: RepoCheckout): PickedTree | null {
  return registration && !prunable ? { path, registration } : null;
}

const sameTree = (a: PickedTree | null, b: PickedTree | null) =>
  a !== null && b !== null && a.path === b.path
  && a.registration.checkout === b.registration.checkout && a.registration.admin === b.registration.admin;

/** The place a form opens on: a project folder, or a worktree listed from it. */
export interface PlaceStart {
  folderId: string;
  /** Null for the folder itself. */
  tree: PickedTree | null;
}

/** Where a standing team's new sessions start now, over the form that changes
 * it. */
export interface TeamPlace {
  path: string;
  branch: string | null;
  /** What a change does to the sessions there are. */
  effect: string;
  /** The folders its agents started in, with how many did. */
  starts: readonly string[];
}

/** Null while the team's directory is not there. */
export function teamPlace(ws: Workspace, team: Team, heads: ReadonlyMap<string, GitPosition>): TeamPlace | null {
  if (team.location.kind !== "attached") return null;
  const starts = new Map<string, number>();
  for (const pane of membersOf(ws, team.id)) {
    // A remote agent's folder is not on this disk.
    const cwd = remoteEndpointOf(pane) === null ? paneExecutionCwd(ws, pane) : null;
    if (cwd !== null) starts.set(cwd, (starts.get(cwd) ?? 0) + 1);
  }
  return {
    path: team.location.cwd,
    branch: teamBranchOf(team, teamHead(team, heads)),
    effect: `${PLACE_WORDS.newSessionsOnly} ${starts.size ? PLACE_WORDS.startsKept : PLACE_WORDS.filesStay}`,
    starts: [...starts].map(([path, n]) => `${counted(n, "session")} · ${path}`),
  };
}

/** A team's place as its form opens on it. A directory that belongs to no
 * folder of the project is left for the person to replace. */
export function startOfTeam(team: Pick<Team, "target">, folders: readonly ProjectFolder[]): PlaceStart | undefined {
  const { target } = team;
  if (target?.kind !== "main" && target?.kind !== "linked") return undefined;
  if (!folders.some(({ id }) => id === target.folderId)) return undefined;
  return { folderId: target.folderId, tree: target.kind === "linked" ? { path: target.path, registration: target.registration } : null };
}

/** The form of a new team, or of a standing team's next place, while it
 * stands: what it picks from, and how its request is going. */
export interface NewTeamAsk {
  folders: readonly ProjectFolder[];
  /** Where it opened from, when the person picked that before it. */
  start?: PlaceStart;
  /** Its project by name, when that may not be the one on screen. */
  project?: string;
  /** What it asks was sent and is not answered yet. */
  sending: boolean;
  /** Why the last one was refused, in words. */
  refusal: string | null;
  /** How many were refused. */
  revision: number;
}

export interface PlaceDraft {
  /** Grows with each choice of a folder. */
  selection: number;
  folderId: string | null;
  kind: PlaceKind;
  tree: PickedTree | null;
  path: string | null;
  branch: string | null;
  base: string | null;
}

/** A sole folder is chosen already. Of several the person picks one, here or
 * before the form opened. */
export function openPlace(folders: readonly ProjectFolder[], start?: PlaceStart): PlaceDraft {
  const folderId = start?.folderId ?? (folders.length === 1 ? folders[0].id : null);
  const tree = start?.tree ?? null;
  return { selection: 0, folderId, kind: tree === null ? "main" : "existing", tree, path: null, branch: null, base: null };
}

/** A branch, a base and a path belong to the folder they were entered for. */
export function selectFolder(draft: PlaceDraft, folderId: string): PlaceDraft {
  if (folderId === draft.folderId) return draft;
  return { selection: draft.selection + 1, folderId, kind: "main", tree: null, path: null, branch: null, base: null };
}

export interface FolderTree {
  checkout: RepoCheckout;
  holders: FolderHolders;
}

export interface FolderFacts {
  selection: number;
  /** Undefined while it is read, null when it could not be. */
  repo?: { isRepo: boolean; branch: string | null } | null;
  holders?: FolderHolders;
  trees?: readonly FolderTree[] | null;
  branches?: readonly string[] | null;
  /** The lifecycle's free place and what to create it from. */
  offer?: Location | null;
}

/** The lifecycle's word on a place typed by hand. */
export interface PlaceCheck {
  selection: number;
  path: string;
  branch: string;
  answer: Location | null;
}

interface Typed {
  path: string;
  branch: string;
}

const placeOf = ({ path, branch }: Typed): Typed => ({ path: path.trim() && normalizePath(path.trim()), branch: branch.trim() });
const samePlace = (a: Typed, b: Typed) => a.path === b.path && a.branch === b.branch;

export interface NewTreeView {
  path: string;
  suggestedPath: string;
  branch: string;
  suggestedBranch: string;
  base: string;
  branches: readonly string[];
  /** Waiting for a suggestion or a verdict. */
  checking: boolean;
  branchError: string | null;
  baseError: string | null;
  placeError: string | null;
  /** The place to ask the lifecycle about, when it has not said yet. */
  ask: Typed | null;
  source: TreeSource | null;
  /** What a standing team leaves, as of that source. */
  previous?: PreviousTeamTarget;
}

function newTreeView(draft: PlaceDraft, facts: FolderFacts, check: PlaceCheck | null): NewTreeView {
  const offer = facts.offer?.place && facts.offer.source ? { ...facts.offer.place, source: facts.offer.source } : null;
  const path = draft.path ?? offer?.path ?? "";
  const at = placeOf({ path, branch: "" }).path;
  // A branch follows the folder's name until the person names one.
  const suggestedBranch = offer && at === offer.path ? offer.branch : baseName(at);
  const branch = draft.branch ?? suggestedBranch;
  const base = draft.base ?? facts.repo?.branch ?? "";
  const place = placeOf({ path, branch });
  const offered = offer !== null && samePlace(place, offer);
  const verdict = check && check.selection === draft.selection && samePlace(check, place) ? check : null;
  const waiting = facts.offer === undefined && draft.path === null;
  const absolute = place.path.startsWith("/");
  const typed = absolute && place.branch !== "";
  let placeError: string | null = null;
  if (!waiting && !place.path) placeError = "Enter a folder for the new worktree.";
  else if (place.path && !absolute) placeError = "Enter a full path to a new folder.";
  else if (verdict && !offered) {
    if (!verdict.answer) placeError = "Could not check this folder. Try again.";
    else if (verdict.answer.held) placeError = HELD_WORDS[verdict.answer.held];
    else if (!verdict.answer.source) placeError = "The project folder changed. Close this form and try again.";
  }
  const from = offered ? facts.offer : typed ? verdict?.answer : null;
  return {
    path,
    suggestedPath: offer?.path ?? "",
    branch,
    suggestedBranch,
    base,
    branches: facts.branches ?? [],
    checking: waiting || (typed && !offered && !verdict),
    branchError: place.path && !place.branch ? PLACE_WORDS.branchRequired : null,
    baseError: isKnownBaseBranch(base, facts.branches ? [...facts.branches] : null) ? null : PLACE_WORDS.baseUnknown,
    placeError,
    ask: typed && !offered && !waiting && !verdict ? place : null,
    source: from?.source ?? null,
    previous: from?.previous,
  };
}

export interface PlaceRow {
  path: string;
  branch: string | null;
  holders: string | null;
  available: boolean;
}

export interface PlaceView {
  /** Shown only when there is a choice. */
  folders: { id: string; name: string; path: string }[] | null;
  folderId: string | null;
  /** Said in place of the choices. */
  status: { text: string; alert: boolean } | null;
  /** The git choices. None for an ordinary folder. */
  kinds: boolean;
  kind: PlaceKind;
  main: PlaceRow | null;
  trees: { rows: (PlaceRow & { tree: PickedTree | null; picked: boolean })[]; note: string | null } | null;
  tree: NewTreeView | null;
  submit: string;
  /** What to send. Null while there is nothing to create from. */
  location: AgentLocation | null;
}

export function placeView(
  folders: readonly ProjectFolder[],
  draft: PlaceDraft,
  read: FolderFacts | null,
  check: PlaceCheck | null,
  /** For a standing team: the directory it has now, if it has one. */
  moving: { from: string | null } | null = null,
): PlaceView {
  // The place a team already has is no change to save.
  const stays = (path: string) => moving !== null && moving.from !== null && sameDirectory(path, moving.from);
  const base = {
    folders: folders.length > 1 ? folders.map(({ id, path }) => ({ id, name: baseName(path) || path, path })) : null,
    folderId: draft.folderId,
    status: null,
    kinds: false,
    kind: draft.kind,
    main: null,
    trees: null,
    tree: null,
    submit: moving ? PLACE_WORDS.save : PLACE_WORDS.create,
    location: null,
  } satisfies PlaceView;
  const folder = folders.find(({ id }) => id === draft.folderId);
  if (!folder) return base;
  const facts = read?.selection === draft.selection ? read : null;
  if (!facts || facts.repo === undefined) return { ...base, status: { text: PLACE_WORDS.reading, alert: false } };
  if (facts.repo === null) return { ...base, status: { text: PLACE_WORDS.unreadable, alert: true } };
  const { repo } = facts;
  // A worktree was asked for: the folder itself never takes its place.
  if (!repo.isRepo && draft.kind === "existing") return { ...base, status: { text: PLACE_WORDS.treeGone, alert: true } };
  const kind = repo.isRepo ? draft.kind : "main";
  const shown = { ...base, kinds: repo.isRepo, kind };
  switch (kind) {
    case "main": {
      const available = facts.holders?.available ?? true;
      return {
        ...shown,
        main: { path: folder.path, branch: repo.branch, holders: facts.holders?.words ?? null, available },
        location: available && !stays(folder.path) ? { kind: "main", folderId: folder.id } : null,
      };
    }
    case "existing": {
      // A record whose folder is gone is nothing to start in.
      const rows = facts.trees?.filter(({ checkout }) => !checkout.prunable).map(({ checkout, holders }) => {
        const tree = pickable(checkout);
        return {
          tree,
          path: checkout.path,
          branch: checkout.branch ?? PLACE_WORDS.detached(checkout.head),
          holders: tree ? holders.words : PLACE_WORDS.treeUnknown,
          available: tree !== null && holders.available,
          picked: holders.available && sameTree(tree, draft.tree),
        };
      }) ?? [];
      const picked = rows.find((row) => row.picked)?.tree;
      // One that could not be verified says so on its own row.
      const gone = draft.tree !== null && !rows.some(({ tree, path }) => tree ? sameTree(tree, draft.tree) : path === draft.tree?.path);
      const note = facts.trees === undefined
        ? PLACE_WORDS.readingTrees
        : facts.trees === null
          ? PLACE_WORDS.treesUnavailable
          : gone
            ? PLACE_WORDS.treeGone
            : rows.length ? null : PLACE_WORDS.noTrees(baseName(folder.path) || folder.path);
      return {
        ...shown,
        trees: { note, rows },
        location: picked && !stays(picked.path) ? { kind: "existing", folderId: folder.id, ...picked } : null,
      };
    }
    case "new": {
      const tree = newTreeView(draft, facts, check);
      const ready = tree.source && !tree.placeError && !tree.branchError && !tree.baseError;
      return {
        ...shown,
        tree,
        submit: moving ? PLACE_WORDS.saveTree : PLACE_WORDS.createTree,
        location: ready && tree.source
          ? { kind: "new", ...placeOf(tree), baseBranch: tree.base.trim() || undefined, source: tree.source, previous: tree.previous }
          : null,
      };
    }
  }
}

/**
 * Where a team starts its sessions, as its form shows it: one list of the
 * project's folders and the worktrees of their repositories, a folder chosen
 * with the system's dialog, or a new worktree. The form is a new team's, or a
 * standing team's that changes its place.
 *
 * The draft holds only what the person chose or typed; null means untouched,
 * and the field shows the suggestion. An answer names what it was asked about,
 * and one about something else is never shown or sent.
 */
import { isKnownBaseBranch } from "../domain/agents";
import type { AgentLocation } from "./agentDialog";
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
import { claimingTeams, type Claim, type IntentOutcome, type LinkedKey, type PreviousTeamTarget, type TreeSource } from "../domain/lifecycle";
import type { Location } from "../ipc/generated/lifecycle/Location";
import type { PlaceHeld } from "../ipc/generated/lifecycle/PlaceHeld";
import type { TeamTargetPreview } from "../ipc/generated/lifecycle/TeamTargetPreview";
import { counted } from "./countWords";
import { intentOutcomeText } from "./lifecycleWords";
import { unavailableTarget } from "./sharedDirectoryMessage";
import { teamBranchOf, teamHead } from "./teamCardView";

export const PLACE_WORDS = {
  title: (project?: string) => (project ? `New team in “${project}”` : "New team"),
  changeTitle: (team: string) => `Change working directory · ${team}`,
  current: "Current",
  directory: "Working directory",
  unpicked: "Select a working directory.",
  noFolders: "This project has no folders yet. Choose the folder this team will work in.",
  noFoldersToMove: "This project has no folders. Add one in Projects, then choose it here.",
  chooseFolder: "Choose folder…",
  chooseFolderTitle: "Choose the working directory",
  createWorktree: "Create worktree…",
  attaches: "This folder is not in the project yet. KeepDeck will add it when the team is created.",
  folderGone: "The selected folder is no longer in this project. Choose another directory.",
  // Said on the row of the chosen folder, which shows its path.
  ready: "Ready.",
  stays: "The team already works in this directory.",
  unverified: "KeepDeck could not verify this folder. Check it and try again.",
  linkedWorktree: "This is a linked worktree. Choose a folder in the main checkout.",
  severalSources: "This folder belongs to more than one project folder. Select its row in the list.",
  outsideProject:
    "KeepDeck could not verify this folder in this project. If its folder is not added yet, add it in Projects, then choose it here.",
  brief: {
    unverified: "Not verified",
    linkedWorktree: "Linked worktree",
    severalSources: "Several folders",
    held: "Taken",
    busy: "Busy",
    changed: "Project changed",
    other: "Can't be used",
  },
  treeOf: (folder: string) => `worktree of ${folder}`,
  repository: "Repository",
  selectRepository: "Select a repository…",
  unpickedRepository: "Select the repository to make the worktree from.",
  readingRepository: (folder: string) => `Reading ${folder}…`,
  notRepository: (folder: string) => `KeepDeck could not find a Git repository in ${folder}. Select another repository.`,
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
  unconfirmed:
    "KeepDeck has not confirmed which project folder this directory belongs to, so the team may not be able to take branches or change worktrees. To confirm it, select this directory below and save. The team does not have to move.",
} as const;

const HELD_WORDS: Record<PlaceHeld, string> = {
  usageUnknown: "KeepDeck could not verify who uses this folder. Choose another one.",
  team: "A team already uses this folder or branch. Choose another one.",
  creation: "A worktree is being created with this folder or branch. Choose another one.",
  cleanup: "A worktree is being removed from this folder. Choose another one.",
  disk: "Choose a new or empty folder outside other checkouts, and a branch that does not exist yet.",
};

/** Why a standing team did not get the directory picked for it. */
export function teamPlaceOutcomeText(outcome: IntentOutcome): string | null {
  if (outcome.kind === "refused" && outcome.refusal.kind === "changed") {
    return "The team already has this directory, or the worktree there is not the one it was given. The team stays as it was.";
  }
  return intentOutcomeText(outcome);
}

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

const sameRegistration = (a: LinkedKey, b: LinkedKey | undefined) => b !== undefined && a.checkout === b.checkout && a.admin === b.admin;

const sameTree = (a: PickedTree | null, b: PickedTree | null) =>
  a !== null && b !== null && a.path === b.path && sameRegistration(a.registration, b.registration);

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
  /** Why to choose the same directory again. Null once it is tied to a folder
   * of the project: choosing it then changes nothing. */
  unconfirmed: string | null;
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
    unconfirmed: team.source ? null : PLACE_WORDS.unconfirmed,
  };
}

/** A team's place as its form opens on it. A directory that belongs to no
 * folder of the project is left for the person to replace. */
export function startOfTeam({ source, location }: Pick<Team, "source" | "location">, folders: readonly ProjectFolder[]): PlaceStart | undefined {
  if (!source || location.kind !== "attached" || !folders.some(({ id }) => id === source.folderId)) return undefined;
  const { folderId, registration } = source;
  return { folderId, tree: registration ? { path: location.cwd, registration } : null };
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
  /** The last one may still have made its worktree: it is not asked again. */
  unsure?: boolean;
}

/** What the form holds as the team's directory. */
export type Picked =
  | { kind: "folder"; folderId: string }
  /** With the folder whose row it was picked from: two folders of one
   * repository list the same worktree. */
  | { kind: "tree"; folderId: string; tree: PickedTree }
  /** From the system's dialog. `ask` tells it from an earlier choice. */
  | { kind: "chosen"; path: string; ask: number }
  /** The worktree described by [`TreeDraft`]. */
  | { kind: "new" };

/** A new worktree as it is filled in. It is kept while another directory is
 * picked. */
export interface TreeDraft {
  /** Grows with each choice of a repository. */
  selection: number;
  folderId: string | null;
  path: string | null;
  branch: string | null;
  base: string | null;
}

export interface PlaceDraft {
  picked: Picked | null;
  making: TreeDraft;
}

const freshTree = (selection: number, folderId: string | null): TreeDraft =>
  ({ selection, folderId, path: null, branch: null, base: null });

/** A new team opens on a sole folder. Of several the person picks one, here or
 * before the form opened, and a standing team is given nothing it did not
 * have. */
export function openPlace(folders: readonly ProjectFolder[], start: PlaceStart | undefined, moving: boolean): PlaceDraft {
  const folderId = start?.folderId ?? (folders.length === 1 && !moving ? folders[0].id : null);
  const picked: Picked | null = folderId === null
    ? null
    : start?.tree ? { kind: "tree", folderId, tree: start.tree } : { kind: "folder", folderId };
  return { picked, making: freshTree(0, null) };
}

/** A branch, a base and a path belong to the repository they were entered
 * for. */
export function selectRepository(draft: PlaceDraft, folderId: string | null): PlaceDraft {
  if (folderId === draft.making.folderId) return draft;
  return { ...draft, making: freshTree(draft.making.selection + 1, folderId) };
}

/** "Create worktree…": from the folder of the directory picked before it
 * (`pickedIn`), or from a sole folder. Of several the person picks. Which of
 * them were read by now decides nothing: the first to answer is not a choice. */
export function startTree(draft: PlaceDraft, pickedIn: string | null, folders: readonly ProjectFolder[]): PlaceDraft {
  const from = draft.picked === null || draft.picked.kind === "new" ? draft.making.folderId : pickedIn;
  return selectRepository({ ...draft, picked: { kind: "new" } }, folders.length === 1 ? folders[0].id : from);
}

/** A folder removed from the project takes with it what was chosen in it
 * (`pickedIn`), and a worktree being filled in from it. A folder from the
 * system's dialog that is not proved yet belongs to it by its path: `listed`
 * are the directories it had rows for. */
export function forgetFolder(
  draft: PlaceDraft,
  folderId: string,
  pickedIn: string | null,
  listed: readonly string[] = [],
): PlaceDraft {
  const source = draft.making.folderId === folderId;
  const { picked } = draft;
  const chosen = pickedIn === folderId || (source && picked?.kind === "new")
    || (picked?.kind === "chosen" && listed.some((path) => sameDirectory(path, picked.path)));
  if (!chosen && !source) return draft;
  return {
    picked: chosen ? null : draft.picked,
    making: source ? freshTree(draft.making.selection + 1, null) : draft.making,
  };
}

/** A worktree that may have been made is not asked for again. */
export function dropTree(draft: PlaceDraft): PlaceDraft {
  return draft.picked?.kind === "new" ? { picked: null, making: freshTree(draft.making.selection + 1, null) } : draft;
}

export interface FolderTree {
  checkout: RepoCheckout;
  holders: FolderHolders;
}

/** What was read of one project folder. */
export interface FolderFacts {
  /** The path it was read at: a folder can be replaced under its id. */
  path: string;
  /** Undefined while it is read, null when it could not be. */
  repo?: { isRepo: boolean; branch: string | null } | null;
  holders?: FolderHolders;
  trees?: readonly FolderTree[] | null;
}

/** What was read for a new worktree of one repository. */
export interface SourceFacts {
  selection: number;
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

/** The lifecycle's word on a folder from the system's dialog. */
export interface ChosenCheck {
  ask: number;
  /** The folder that was asked about. */
  path: string;
  answer: TeamTargetPreview;
}

export interface PlaceFacts {
  folders: ReadonlyMap<string, FolderFacts>;
  source: SourceFacts | null;
  check: PlaceCheck | null;
  chosen: ChosenCheck | null;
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

function newTreeView(draft: TreeDraft, head: string | null, facts: SourceFacts, check: PlaceCheck | null): NewTreeView {
  const offer = facts.offer?.place && facts.offer.source ? { ...facts.offer.place, source: facts.offer.source } : null;
  const path = draft.path ?? offer?.path ?? "";
  const at = placeOf({ path, branch: "" }).path;
  // A branch follows the folder's name until the person names one.
  const suggestedBranch = offer && at === offer.path ? offer.branch : baseName(at);
  const branch = draft.branch ?? suggestedBranch;
  const base = draft.base ?? head ?? "";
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
    else if (!verdict.answer.source) placeError = "The project folder changed. Choose another directory, or close this form and try again.";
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

/** How the check of a folder from the system's dialog stands, on its row. */
export interface PlaceVerdict {
  kind: "checking" | "ready" | "refused";
  /** Empty while the create is out and there is nothing to say. */
  text: string;
  /** The row was made for the chooser: it holds room for whatever it may come
   * to say. A row listed before keeps its own shape. */
  card: boolean;
  /** A listed row's refusal in the words its name's line has room for; the
   * whole of it is `text`. */
  brief?: string;
}

/** One directory in the list. */
export interface PlaceRow {
  key: string;
  name: string;
  path: string;
  /** The folder a worktree is listed from. */
  of: string | null;
  branch: string | null;
  holders: string | null;
  available: boolean;
  picked: boolean;
  /** What a press picks. */
  pick: Picked | null;
  /** What is said while the row's folder or its worktrees are read. */
  reading: string | null;
  /** Set on the row of the folder from the system's dialog. */
  verdict: PlaceVerdict | null;
  /** The project folder the row stands for, which its cross removes. Null on a
   * worktree's row and on a directory that is not in the project yet. */
  removes: ProjectFolder | null;
}

export interface PlaceNote {
  text: string;
  alert: boolean;
}

export interface PlaceGroup {
  folder: PlaceRow;
  trees: PlaceRow[];
  note: PlaceNote | null;
}

export interface PlaceView {
  groups: PlaceGroup[];
  /** About the choice as a whole. */
  note: PlaceNote | null;
  /** What a chosen folder's row may come to say. It, and the place held for it
   * while there is no row, are as tall as the tallest of these. */
  verdictSizes: readonly string[];
  /** The project folder the picked directory belongs to. */
  pickedIn: string | null;
  /** The folders a worktree can be made from. `current` names one by itself,
   * with no path beside it. */
  repositories: { id: string; name: string; path: string; current: string }[];
  making: boolean;
  repositoryId: string | null;
  tree: NewTreeView | null;
  submit: string;
  /** Every label the action can read in this form, to size it. */
  submits: readonly string[];
  /** What to send. Null while there is nothing to send. */
  location: AgentLocation | null;
}

const said = (text: string, alert = false): PlaceNote => ({ text, alert });
const nameOf = (path: string) => baseName(path) || path;
const folderRowKey = ({ id, path }: ProjectFolder) => JSON.stringify([id, normalizePath(path)]);

/** A standing team's directory, for the form that changes it. */
export interface MovingFrom {
  from: string | null;
  /** It is tied to a folder of the project already. */
  confirmed: boolean;
}

type Refused = Exclude<TeamTargetPreview, { kind: "ready" }>;

/** Why a chosen folder was not taken, without its path: its row shows that. */
function chosenRefusal(answer: Refused, moving: boolean): string {
  if (answer.kind === "refused") {
    if (answer.refusal.kind === "ambiguousDirectory") return PLACE_WORDS.severalSources;
    if (answer.refusal.kind === "linkedFolder") return PLACE_WORDS.linkedWorktree;
    if (answer.refusal.kind === "folderUnavailable") return moving ? PLACE_WORDS.outsideProject : PLACE_WORDS.unverified;
  }
  return unavailableTarget(answer);
}

/** The same on a listed row, whose name's line is all the room there is. */
function briefRefusal(answer: Refused): string {
  if (answer.kind !== "refused") return PLACE_WORDS.brief.unverified;
  switch (answer.refusal.kind) {
    case "folderUnavailable":
      return PLACE_WORDS.brief.unverified;
    case "linkedFolder":
      return PLACE_WORDS.brief.linkedWorktree;
    case "ambiguousDirectory":
      return PLACE_WORDS.brief.severalSources;
    case "locationHeld":
      return PLACE_WORDS.brief.held;
    case "busy":
      return PLACE_WORDS.brief.busy;
    case "workspaceChanged":
      return PLACE_WORDS.brief.changed;
    default:
      return PLACE_WORDS.brief.other;
  }
}

/** The refusals a chosen folder can get, to make room for their words. */
const CHOSEN_REFUSALS: readonly Refused[] = [
  { kind: "usageUnknown", users: [] },
  { kind: "refused", refusal: { kind: "locationHeld" } },
  { kind: "refused", refusal: { kind: "busy" } },
  { kind: "refused", refusal: { kind: "workspaceChanged" } },
  { kind: "refused", refusal: { kind: "ambiguousDirectory", path: "" } },
  { kind: "refused", refusal: { kind: "linkedFolder", path: "" } },
  { kind: "refused", refusal: { kind: "folderUnavailable", path: "" } },
];

export function placeView(
  folders: readonly ProjectFolder[],
  { picked, making }: PlaceDraft,
  read: PlaceFacts,
  moving: MovingFrom | null = null,
  sending = false,
): PlaceView {
  // A directory the team is tied to already is no change to save. One that was
  // never confirmed is: the lifecycle then says whether it can be.
  const stays = (path: string) => moving !== null && moving.confirmed && moving.from !== null && sameDirectory(path, moving.from);
  // While the same folder is checked again its last answer is still shown, so
  // nothing moves. It is never sent.
  const again = picked?.kind === "chosen" && read.chosen !== null && read.chosen.ask !== picked.ask
    && sameDirectory(read.chosen.path, picked.path);
  const answer = picked?.kind === "chosen" && (again || read.chosen?.ask === picked.ask) ? read.chosen?.answer ?? null : null;
  const ready = answer?.kind === "ready" ? answer : null;
  // The attach preview gives the folder the id it will have in the project.
  const attach = ready?.checked.attach;
  const addedFolder = attach && folders.find(({ id, path }) => id === attach.id && sameDirectory(path, attach.path));
  const found = ready && (!attach || addedFolder) ? ready.checked.source : null;
  const head = ready?.checked.git?.head;
  const chosenBranch = head ? (head.kind === "branch" ? head.name : PLACE_WORDS.detached(head.commit)) : null;
  const factsOf = (folder: ProjectFolder) => {
    const facts = read.folders.get(folder.id);
    return facts?.path === folder.path ? facts : undefined;
  };
  const names = new Map<string, number>();
  const paths = new Set<string>();
  for (const { path } of folders) {
    const name = nameOf(path);
    names.set(name, (names.get(name) ?? 0) + 1);
    paths.add(normalizePath(path));
  }
  /** A folder named by itself: by its path when another has its name. */
  const alone = ({ path }: ProjectFolder) => {
    const name = nameOf(path);
    return (names.get(name) ?? 0) > 1 ? path : name;
  };

  const groups: PlaceGroup[] = [];
  let pendingGroup: PlaceGroup | undefined;
  for (const folder of folders) {
    const facts = factsOf(folder);
    const repo = facts?.repo;
    const isAdded = folder === addedFolder;
    const row: PlaceRow = {
      key: folderRowKey(folder),
      name: nameOf(folder.path),
      path: folder.path,
      of: null,
      branch: repo?.branch ?? (isAdded && (sending || repo === undefined) ? chosenBranch : null),
      holders: facts?.holders?.words ?? (isAdded && sending ? PLACE_WORDS.checking : null),
      available: repo !== null && (facts?.holders?.available ?? true),
      picked: picked?.kind === "folder" ? picked.folderId === folder.id : found?.folderId === folder.id && !found.registration,
      pick: { kind: "folder", folderId: folder.id },
      reading: repo === undefined ? PLACE_WORDS.reading
        : repo?.isRepo && facts?.trees === undefined ? PLACE_WORDS.readingTrees : null,
      verdict: null,
      removes: folder,
    };
    const wanted = picked?.kind === "tree" && picked.folderId === folder.id ? picked.tree : null;
    // A record whose folder is gone is nothing to start in, and a worktree
    // that is a project folder too has that folder's row.
    const listed = (repo?.isRepo && facts?.trees) || [];
    const trees = listed
      .filter(({ checkout }) => !checkout.prunable
        && (sameTree(pickable(checkout), wanted) || !paths.has(normalizePath(checkout.path))))
      .map(({ checkout, holders }): PlaceRow => {
        const tree = pickable(checkout);
        return {
          key: `${folder.id} ${checkout.path}`,
          name: nameOf(checkout.path),
          path: checkout.path,
          of: PLACE_WORDS.treeOf(alone(folder)),
          branch: checkout.branch ?? PLACE_WORDS.detached(checkout.head),
          holders: tree ? holders.words : PLACE_WORDS.treeUnknown,
          available: tree !== null && holders.available,
          picked: sameTree(tree, wanted)
            || (tree !== null && found?.folderId === folder.id && sameRegistration(tree.registration, found.registration)),
          pick: tree && { kind: "tree", folderId: folder.id, tree },
          reading: null,
          verdict: null,
          removes: null,
        };
      });
    // One that could not be verified says so on its own row.
    const gone = wanted !== null && !trees.some((row) => row.picked || (row.pick === null && row.path === wanted.path));
    let note: PlaceNote | null = null;
    if (repo === null) note = said(PLACE_WORDS.unreadable, true);
    else if (repo?.isRepo && facts?.trees === null) note = said(PLACE_WORDS.treesUnavailable, true);
    // A worktree not listed yet is not gone.
    else if (gone && !row.reading) note = said(PLACE_WORDS.treeGone, true);
    const group = { folder: row, trees, note };
    if (isAdded && sending) pendingGroup = group;
    else groups.push(group);
  }
  // Keep the new folder in the slot where Choose folder put it as the project arrives.
  if (pendingGroup) groups.push(pendingGroup);

  const repositories = folders.filter((folder) => factsOf(folder)?.repo?.isRepo)
    .map((folder) => ({ id: folder.id, name: nameOf(folder.path), path: folder.path, current: alone(folder) }));
  const words = moving
    ? { picked: PLACE_WORDS.save, tree: PLACE_WORDS.saveTree, out: PLACE_WORDS.saving }
    : { picked: PLACE_WORDS.create, tree: PLACE_WORDS.createTree, out: PLACE_WORDS.checking };
  const view: PlaceView = {
    groups,
    note: null,
    verdictSizes: [
      PLACE_WORDS.checking,
      moving ? PLACE_WORDS.stays : PLACE_WORDS.attaches,
      ...CHOSEN_REFUSALS.map((refused) => chosenRefusal(refused, moving !== null)),
    ],
    pickedIn: picked && "folderId" in picked ? picked.folderId : found?.folderId ?? null,
    repositories,
    making: picked?.kind === "new",
    repositoryId: null,
    tree: null,
    submit: sending ? words.out : picked?.kind === "new" ? words.tree : words.picked,
    submits: [words.picked, words.tree, words.out],
    location: null,
  };
  if (picked === null) {
    const empty = moving ? PLACE_WORDS.noFoldersToMove : PLACE_WORDS.noFolders;
    return { ...view, note: said(folders.length ? PLACE_WORDS.unpicked : empty) };
  }
  switch (picked.kind) {
    case "folder": {
      const folder = folders.find(({ id }) => id === picked.folderId);
      if (!folder) return { ...view, note: said(PLACE_WORDS.folderGone, true) };
      const row = groups.find((group) => group.folder.picked)?.folder;
      const sendable = factsOf(folder)?.repo && row?.available && !stays(folder.path);
      return { ...view, location: sendable ? { kind: "main", folderId: folder.id } : null };
    }
    case "tree": {
      if (!folders.some(({ id }) => id === picked.folderId)) return { ...view, note: said(PLACE_WORDS.folderGone, true) };
      const row = groups.flatMap(({ trees }) => trees).find((tree) => tree.picked);
      const sendable = row?.available && !stays(picked.tree.path);
      return { ...view, location: sendable ? { kind: "existing", folderId: picked.folderId, ...picked.tree } : null };
    }
    case "chosen": {
      // The row the proof points at. Without a proof, the one listed at the
      // path. A folder not listed gets its row at once.
      const rows = groups.flatMap(({ folder, trees }) => [folder, ...trees]);
      let row = rows.find((row) => row.picked)
        ?? (ready ? undefined : rows.find((row) => sameDirectory(row.path, picked.path)));
      if (!row) {
        const path = ready?.checked.cwd ?? picked.path;
        row = {
          key: "chosen",
          name: nameOf(path),
          path,
          of: null,
          branch: chosenBranch,
          holders: sending && attach ? PLACE_WORDS.checking : ready?.users.length ? "In use" : null,
          available: true,
          picked: true,
          pick: picked,
          reading: null,
          verdict: null,
          removes: null,
        };
        groups.push({ folder: row, trees: [], note: null });
      }
      // One key before and after the project takes the folder in.
      if (attach) row.key = "chosen";
      row.picked = true;
      // It says why it cannot be taken, so it is not dimmed as well.
      row.available = true;
      const card = row.key === "chosen";
      const verdict = (): Omit<PlaceVerdict, "card"> => {
        if (!answer || again) return { kind: "checking", text: PLACE_WORDS.checking };
        if (answer.kind !== "ready") {
          return { kind: "refused", text: chosenRefusal(answer, moving !== null), ...(!card && { brief: briefRefusal(answer) }) };
        }
        if (stays(answer.checked.cwd)) return { kind: "ready", text: PLACE_WORDS.stays };
        if (attach && sending) return { kind: "ready", text: "" };
        return { kind: "ready", text: attach && !addedFolder ? PLACE_WORDS.attaches : PLACE_WORDS.ready };
      };
      row.verdict = { ...verdict(), card };
      return {
        ...view,
        location: ready && !again && !stays(ready.checked.cwd) ? { kind: "checked", checked: ready.checked, users: ready.users } : null,
      };
    }
    case "new": {
      if (making.folderId === null) return { ...view, note: said(PLACE_WORDS.unpickedRepository) };
      const source = folders.find(({ id }) => id === making.folderId);
      if (!source) return { ...view, note: said(PLACE_WORDS.folderGone, true) };
      const repo = factsOf(source)?.repo;
      // No other repository takes its place.
      if (repo === undefined) return { ...view, note: said(PLACE_WORDS.readingRepository(alone(source))) };
      if (!repo?.isRepo) return { ...view, note: said(PLACE_WORDS.notRepository(alone(source)), true) };
      const facts = read.source?.selection === making.selection ? read.source : { selection: making.selection };
      const tree = newTreeView(making, repo.branch, facts, read.check);
      const sendable = tree.source && !tree.placeError && !tree.branchError && !tree.baseError;
      return {
        ...view,
        repositoryId: source.id,
        tree,
        location: sendable && tree.source
          ? { kind: "new", ...placeOf(tree), baseBranch: tree.base.trim() || undefined, source: tree.source, previous: tree.previous }
          : null,
      };
    }
  }
}

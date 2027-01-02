/**
 * What Projects shows — every project in one place, decided
 * apart from the markup: the list (the ones in the strip, then the archived
 * ones, newest first, narrowed by a search over name and folder) and the
 * page of the one picked.
 *
 * The page says what is true of an archive and nothing more: its agents are
 * suspended, everything else is kept, and Restore brings it back into the
 * strip with every agent as it is — nobody is woken.
 */
import {
  baseName,
  findTeam,
  membersOf,
  sameDirectory,
  teamHeldPath,
  teamsOf,
  type ProjectFolder,
  type Team,
  type Project,
  type ProjectArchived,
} from "../domain/deck";
import type { IntentOutcome } from "../domain/lifecycle";
import type { FolderUsage } from "../ipc/generated/lifecycle/FolderUsage";
import type { FolderUser } from "../ipc/generated/lifecycle/FolderUser";
import { formatAge } from "./format";
import { counted } from "./countWords";
import { intentOutcomeText } from "./lifecycleWords";
import { TEAM_CARD_WORDS, teamBranchOf } from "./teamCardView";
import { TEAM_MENU_WORDS } from "./teamMenuView";
import { projectMarks } from "./projectMark";
import type { ListedWorktree } from "./worktreeTableView";

export const PROJECTS_WORDS = {
  title: "Projects",
  close: "Close Projects window",
  search: "Search projects",
  inStrip: "Active",
  archived: "Archived",
  noMatch: "No project matches.",
  newProject: "+ New project…",
  restore: "Restore project",
  restoreRefusedTitle: "Couldn't restore the project",
  archive: "Archive project",
  closeProject: "Close project…",
  archivedBanner: (when: string) =>
    `Archived ${when}. Its agents are suspended; teams, worktrees, board and artifacts are kept.`,
  archivingBanner: "Being archived — its agents are stopping.",
  restoreNote: "Restore brings it back into the strip with every agent as it is — nobody is woken.",
  closeWhileArchiving: "It can be closed once the archive has stopped its agents.",
  identity: "Identity",
  name: "Name",
  mark: "Mark letters",
  markHint: "One or two characters for its mark in the strip. Leave it blank for letters from the name.",
  folders: "Folders",
  emptyFolders: "Add a folder to work with project files.",
  addFolder: "Add folder…",
  changeFolder: "Change folder…",
  changeFolderLabel: (path: string) => `Change folder… (${path})`,
  removeFolder: "Remove folder…",
  removeFolderLabel: (path: string) => `Remove folder… (${path})`,
  savedSessions: "Saved sessions",
  savedSessionsLabel: (path: string) => `Saved sessions (${path})`,
  folderRemoved: (path: string) => `${path} was removed from the project. Its files remain on disk.`,
  chooseFolder: "Choose a project folder",
  addingBrief: "Adding…",
  /** An addition refused, in the words a listed folder's path line has room for. */
  addRefusedBrief: {
    duplicate: "Already added",
    unverified: "Not verified",
    linkedWorktree: "Linked worktree",
    busy: "Busy",
    changed: "Project changed",
    unconfirmed: "Not confirmed",
    other: "Not added",
  },
  noTeams: "No teams assigned",
  otherTeams: "Other team directories",
  openTeam: (name: string) => `Open team ${name}`,
  changeTeamDirectory: TEAM_MENU_WORDS.label["change-directory"],
  changeTeamDirectoryLabel: TEAM_CARD_WORDS.changeDirectory,
  teamDirectoryChanged: (name: string, path: string) => `${name} · New sessions start in ${path}`,
  worktreeFolder: "Worktree directory",
  choose: "Choose…",
  clear: "Clear",
  chooseWorktreeFolder: "Choose where new teams' worktrees go",
  noWorktreeFolder: "Next to the repo (suggested per team)",
  worktreeFolderHint: "Where new teams' worktrees go. Existing worktrees stay where they are.",
  readOnly: "An archived project is kept as it was — restore it to change it.",
  done: "Done",
} as const;

export const FOLDER_REMOVAL_WORDS = {
  cancel: "Cancel",
  back: "Back to folders",
  retry: "Check again",
  remove: "Remove folder",
  removing: "Removing…",
  checking: "Checking…",
  keptWorktrees: "Worktrees kept on disk",
} as const;

export function offersFolderRemoval(project: Project): boolean {
  return !project.archived && project.folders.length > 0;
}

export function folderUsageRows(project: Project, users: readonly FolderUser[], markPrevious: boolean) {
  return users.map((user) => folderUsageRow(project, user, markPrevious));
}

export function folderUsageRow(project: Project, user: FolderUser, markPrevious: boolean) {
  const owner = user.kind === "session" ? undefined : findTeam(project, user.team);
  const team = owner?.name ?? null;
  const path = user.path;
  switch (user.kind) {
    case "team":
      return { key: JSON.stringify(["team", user.team]), team, teamLink: null, label: "Working directory", path, previous: false };
    case "pane": {
      const previous = !owner || !sameDirectory(teamHeldPath(owner), path);
      return {
        key: JSON.stringify(["pane", user.pane]),
        team,
        teamLink: owner?.id ?? null,
        label: markPrevious && previous ? "Previous session start" : "Session start",
        path,
        previous,
      };
    }
    case "session":
      return {
        key: JSON.stringify(["session", user.conversation.agent, user.conversation.session]),
        team,
        teamLink: null,
        label: "Saved session",
        path,
        previous: true,
      };
  }
}

/** What a check or a removal came to. */
type FolderAnswer =
  | { kind: "checkFailed" | "removeFailed" }
  | { kind: "checked"; usage: FolderUsage }
  | { kind: "refused"; outcome: Exclude<IntentOutcome, { kind: "accepted" }> };

export type FolderCheckState =
  /** `previous` is the answer being checked again. */
  | { kind: "checking"; previous?: FolderAnswer }
  | { kind: "checkFailed" }
  | { kind: "checked"; usage: FolderUsage };

type FolderRemovalState =
  | FolderCheckState
  | FolderAnswer
  /** `folders` is how many the project had when the removal was asked for:
   * the page can drop the folder before the save is answered. */
  | { kind: "removing"; folders: number };

export type FolderDialogState =
  | { kind: "saved"; state: FolderCheckState }
  | { kind: "remove"; state: FolderRemovalState };

const LOOKING = "Looking for teams and saved sessions that use this folder…";

export function folderDialogView(project: Project, folder: ProjectFolder, { kind, state }: FolderDialogState) {
  const saved = kind === "saved";
  const base = {
    title: saved ? PROJECTS_WORDS.savedSessions : "Remove folder from project?",
    message: "",
    busy: false,
    confirm: false,
    retry: false,
    refusal: false,
    users: [] as ReturnType<typeof folderUsageRows>,
    /** A removal or a second check is under way: what was shown stays, and
     * this is said with it. */
    progress: null as string | null,
    removing: false,
    checkingAgain: false,
  };
  const empty = "No previous session starts found.";
  /** What removing the folder does, asked of a project of `folders`. */
  const question = (folders: number) => {
    const scope = folders === 1
      ? `${project.name} will have 0 folders. Add a folder to work with project files again.`
      : `This removes the folder only from ${project.name}.`;
    return {
      ...base,
      message: `${scope} All files and worktrees stay on disk. Tasks and history stay in the project.`,
      confirm: true,
    };
  };
  if (state.kind === "removing") {
    return { ...question(state.folders), busy: true, removing: true, progress: "Waiting for the project to be saved…" };
  }
  const current = project.folders.some(({ id, path }) => id === folder.id && path === folder.path);
  if (!current || (!saved && !offersFolderRemoval(project))) {
    return { ...base, message: "The project’s folders changed. Return to the list and check the folder again.", refusal: true };
  }
  const answered = (answer: FolderAnswer): typeof base => {
    switch (answer.kind) {
      case "checkFailed":
        return { ...base, message: "Could not check which teams or sessions use this folder.", retry: true, refusal: true };
      case "removeFailed":
        return { ...base, message: "Could not confirm the folder was removed. Check the folder list.", refusal: true };
      case "refused":
        return {
          ...base,
          title: answer.outcome.kind === "refused" && answer.outcome.refusal.kind === "locationHeld" ? "Folder in use" : base.title,
          message: intentOutcomeText(answer.outcome) ?? "",
          retry: answer.outcome.kind === "refused",
          refusal: true,
        };
      case "checked":
        switch (answer.usage.kind) {
          case "free":
            return saved ? { ...base, message: empty } : question(project.folders.length);
          case "inUse": {
            const users = folderUsageRows(project, answer.usage.users, saved);
            if (saved) return { ...base, message: users.some((user) => user.previous) ? "" : empty, users };
            return {
              ...base,
              title: "Folder in use",
              message: "You can remove this folder once no team or saved session uses it.",
              users,
            };
          }
          case "unknown":
            return {
              ...base,
              title: saved ? base.title : "Folder use could not be verified",
              message: "KeepDeck could not verify all working directories and saved session paths for this folder.",
              retry: true,
              refusal: true,
              users: folderUsageRows(project, answer.usage.users, saved),
            };
          case "missing":
            return { ...base, message: "KeepDeck could not find this folder in the project.", retry: true, refusal: true };
        }
    }
  };
  if (state.kind !== "checking") return answered(state);
  if (state.previous) return { ...answered(state.previous), checkingAgain: true, progress: LOOKING };
  return { ...base, title: saved ? base.title : "Checking folder use", message: LOOKING };
}

export type FolderAddState =
  | { kind: "idle" | "picking" | "pickerFailed" }
  | { kind: "adding"; path: string }
  /** `listed`: the project had a row for `path` when the answer came. */
  | { kind: "addFailed"; path: string; listed: boolean }
  | { kind: "answered"; path: string; listed: boolean; outcome: IntentOutcome };

/** The chosen folder while it is added, or once it was refused. */
export interface ChosenFolderView {
  /** The project's row for this very path, which then says it. Without one
   * the chosen folder gets a row of its own. */
  folderId: string | null;
  name: string;
  path: string;
  status: string | null;
  refusal: string | null;
  /** `status` or `refusal` in the words a listed row's path line has room for;
   * the row's height does not change for them. */
  brief: string;
}

function briefAddRefusal(outcome: IntentOutcome): string {
  const words = PROJECTS_WORDS.addRefusedBrief;
  if (outcome.kind !== "refused") return words.unconfirmed;
  switch (outcome.refusal.kind) {
    case "duplicateFolder":
      return words.duplicate;
    case "folderUnavailable":
      return words.unverified;
    case "linkedFolder":
      return words.linkedWorktree;
    case "busy":
      return words.busy;
    case "projectChanged":
      return words.changed;
    default:
      return words.other;
  }
}

export function folderAddView(state: FolderAddState, folders: readonly ProjectFolder[]) {
  const view = {
    pending: state.kind === "picking" || state.kind === "adding",
    chosen: null as ChosenFolderView | null,
    /** Said beside the button, where there is no folder to say it on. */
    refusal: null as string | null,
  };
  if (state.kind === "pickerFailed") return { ...view, refusal: "Could not open the folder picker. Try again." };
  if (!("path" in state)) return view;
  const status = state.kind === "adding" ? "Adding folder…" : null;
  const refusal = state.kind === "addFailed"
    ? "Could not confirm the folder was added. Check the list and try again."
    : state.kind === "answered" ? intentOutcomeText(state.outcome) : null;
  if (status === null && refusal === null) return view;
  const { path } = state;
  const row = folders.find((folder) => sameDirectory(folder.path, path));
  // What was said on a folder's row goes with the folder.
  if (!row && state.kind !== "adding" && state.listed) return view;
  const brief = state.kind === "adding"
    ? PROJECTS_WORDS.addingBrief
    : state.kind === "addFailed" ? PROJECTS_WORDS.addRefusedBrief.unconfirmed : briefAddRefusal(state.outcome);
  return { ...view, chosen: { folderId: row?.id ?? null, name: baseName(path) || path, path, status, refusal, brief } };
}

export interface FolderTeamView {
  id: string;
  name: string;
  path: string;
  branch: string | null;
  agents: string;
}

function gitLocation(branch: string | null, head: string | null): string | null {
  return branch ?? head?.slice(0, 7) ?? null;
}

export interface FolderGitInfo {
  isRepo: boolean;
  branch: string | null;
  head: string | null;
}

export function folderGitLocation(repo: FolderGitInfo | null): string | null {
  return repo?.isRepo ? gitLocation(repo.branch, repo.head) : null;
}

/** The project folder a team's place is recorded under, its own or a
 * worktree's. Null for a directory outside them and for one still being
 * made. */
export function recordedFolder({ source }: Pick<Team, "source">): string | null {
  return source?.folderId ?? null;
}

/** What Projects says once a team's next sessions were sent elsewhere. */
export function teamDirectoryNotice(project: Project, teamId: string): string | null {
  const team = findTeam(project, teamId);
  return team ? PROJECTS_WORDS.teamDirectoryChanged(team.name, teamHeldPath(team)) : null;
}

/** Group by the recorded folder, the explicit source of a pending worktree,
 * or the attached path and its listed Git registration. */
export function projectFolderGroups(project: Project, linked: readonly ListedWorktree[]) {
  const folders = project.folders.map(({ id, path }) => ({
    id,
    path,
    name: baseName(path) || path,
    worktrees: [...new Set(linked.filter((row) => row.source.id === id).map((row) => row.checkout.path))],
    teams: [] as FolderTeamView[],
  }));
  const other: FolderTeamView[] = [];

  for (const team of teamsOf(project)) {
    const path = teamHeldPath(team);
    const checkouts = team.location.kind === "attached"
      ? linked.filter((row) => sameDirectory(row.checkout.path, path))
      : [];
    const checkout = checkouts[0]?.checkout;
    const sourceIds = new Set(checkouts.map(({ source }) => source.id));
    const recorded = recordedFolder(team);
    const folder = folders.find((candidate) => {
      if (recorded !== null) return candidate.id === recorded;
      const source = team.location.kind === "provisioning" ? team.location.intent.repo : path;
      return sameDirectory(candidate.path, source);
    }) ?? (recorded === null && sourceIds.size === 1
      ? folders.find((candidate) => sourceIds.has(candidate.id))
      : undefined);
    const row = {
      id: team.id,
      name: team.name,
      path,
      branch: checkout ? gitLocation(checkout.branch, checkout.head) : teamBranchOf(team),
      agents: counted(membersOf(project, team.id).length, "agent"),
    };
    (folder?.teams ?? other).push(row);
  }

  return {
    folders: folders.map((folder) => ({
      ...folder,
      count: folder.teams.length ? counted(folder.teams.length, "team") : PROJECTS_WORDS.noTeams,
    })),
    other,
  };
}

export interface ProjectListRow {
  id: string;
  name: string;
  initials: string;
  /** Team count while in use, or when it was archived. */
  meta: string;
  selected: boolean;
}

export interface ProjectListGroup {
  label: string;
  /** How many rows it holds — drawn beside the label, apart from it. */
  count: number;
  rows: ProjectListRow[];
}

export interface ProjectPageView {
  project: Project;
  id: string;
  name: string;
  initials: string;
  folderCount: number;
  emptyFoldersHint: string | null;
  /** "2 folders · 5 teams". */
  facts: string;
  /** In use, still being archived, or archived — with what it still owes. */
  state:
    | { kind: "in-use" }
    | { kind: "archiving"; banner: string }
    | { kind: "archived"; banner: string; owed: string | null };
  acts: {
    restore: boolean;
    archive: boolean;
    close: { disabled: boolean; refusal?: string };
  };
  /** Its own fields — editable while it is in use, shown as they are when
   * it is archived. */
  fields: {
    editable: boolean;
    name: string;
    /** The person's own letters, or "" — then `initials` are the name's. */
    mark: string;
    worktreeBaseDir: string | null;
  };
}

export interface ProjectsWindowView {
  inStrip: ProjectListGroup;
  archived: ProjectListGroup;
  /** The search left no row in either group. */
  noMatch: boolean;
  page: ProjectPageView | null;
}

export interface ProjectsWindowInput {
  projects: readonly Project[];
  activeId: string;
  /** What the search field holds. */
  query: string;
  /** The project the person picked, or a door named. */
  focus: string | null;
  now: number;
}

/** Whether `project` answers the search: its name or its folder holds the words,
 * case aside — what a person calls a project, and where it is. */
function matches(project: Project, query: string): boolean {
  const q = query.trim().toLowerCase();
  return q === "" || project.name.toLowerCase().includes(q) ||
    project.folders.some((folder) => folder.path.toLowerCase().includes(q));
}

/** When it was put away, as a number to sort and age by. */
const archivedAt = (marker: ProjectArchived | undefined) => (marker ? Date.parse(marker.at) || 0 : 0);

/** What an archive could not finish, said once — or nothing when it owes
 * nothing. Its retry is the next launch's. */
function owedLine(marker: ProjectArchived): string | null {
  const owed = marker.warnings;
  if (!owed) return null;
  const parts: string[] = [];
  if (owed.reaps.length > 0) {
    parts.push(`${counted(owed.reaps.length, "agent")} did not stop cleanly`);
  }
  if (owed.disarm) parts.push("KeepDeck's files could not be taken out of its folders");
  return `${parts.join("; ")} — tried again on the next launch.`;
}

function pageOf(project: Project, initials: string, now: number): ProjectPageView {
  const marker = project.archived;
  const teams = teamsOf(project).length;
  const folderCount = project.folders.length;
  const state: ProjectPageView["state"] = !marker
    ? { kind: "in-use" }
    : marker.phase === "archiving"
      ? { kind: "archiving", banner: PROJECTS_WORDS.archivingBanner }
      : {
          kind: "archived",
          banner: PROJECTS_WORDS.archivedBanner(formatAge(archivedAt(marker), now)),
          owed: owedLine(marker),
        };
  return {
    project,
    id: project.id,
    name: project.name,
    initials,
    folderCount,
    emptyFoldersHint: folderCount === 0 && !marker ? PROJECTS_WORDS.emptyFolders : null,
    facts: `${counted(folderCount, "folder")} · ${counted(teams, "team")}`,
    state,
    fields: {
      editable: marker === undefined,
      name: project.name,
      mark: project.mark ?? "",
      worktreeBaseDir: project.worktreeBaseDir,
    },
    acts: {
      restore: marker !== undefined,
      archive: marker === undefined,
      close:
        marker?.phase === "archiving"
          ? { disabled: true, refusal: PROJECTS_WORDS.closeWhileArchiving }
          : { disabled: false },
    },
  };
}

export function projectsWindowView(input: ProjectsWindowInput): ProjectsWindowView {
  const { projects, activeId, query, focus, now } = input;
  // The page: what was picked, else the project on screen, else the first.
  const picked =
    projects.find((project) => project.id === focus) ??
    projects.find((project) => project.id === activeId) ??
    projects[0];
  // The letters the strip shows — one pass, so the window cannot disagree.
  const letters = projectMarks(projects);
  const initialsOf = (project: Project) => letters.get(project.id) ?? "?";
  const row = (project: Project, meta: string): ProjectListRow => ({
    id: project.id,
    name: project.name,
    initials: initialsOf(project),
    meta,
    selected: project === picked,
  });
  const found = projects.filter((project) => matches(project, query));
  const inStrip = found.filter((project) => project.archived === undefined);
  const archived = found
    .filter((project) => project.archived !== undefined)
    .sort((a, b) => archivedAt(b.archived) - archivedAt(a.archived));
  return {
    inStrip: {
      label: PROJECTS_WORDS.inStrip,
      count: inStrip.length,
      rows: inStrip.map((project) => row(project, counted(teamsOf(project).length, "team"))),
    },
    archived: {
      label: PROJECTS_WORDS.archived,
      count: archived.length,
      rows: archived.map((project) =>
        row(project, project.archived?.phase === "archiving" ? "archiving" : formatAge(archivedAt(project.archived), now)),
      ),
    },
    noMatch: found.length === 0 && projects.length > 0,
    page: picked ? pageOf(picked, initialsOf(picked), now) : null,
  };
}

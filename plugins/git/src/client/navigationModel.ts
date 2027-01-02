import type { GitName, GitProjectWorktree, GitProjectWorktrees, GitReference, GitRemote, GitSnapshot, GitWorktree, ProjectPlace, ProjectSnapshot } from "@keepdeck/plugin-api";
import { gitName } from "./names";
import type { CommitTip } from "./commitTips";

export type NavigationItem = GitReference | { remote: GitRemote }
  | { teamId?: string; folder?: ProjectPlace; worktree?: GitWorktree; standalone?: false }
  | { worktree: GitWorktree; standalone: true };

const sections = [
  ["directories", "Working directories"], ["branches", "Local branches"], ["remoteBranches", "Remote branches"],
  ["remotes", "Remotes"], ["tags", "Tags"],
] as const;
export type Group = typeof sections[number][0];
export const groupKeys = sections.map(([group]) => group);

export interface Entry {
  key: string;
  group: Group;
  label: string;
  detail?: string;
  title: string;
  current: boolean;
  item: NavigationItem;
}

export interface Heading {
  key: Group;
  group: Group;
  label: string;
  count: number;
  expanded: boolean;
  offset: number;
  entries: Entry[];
}

export type NavigationRow = Entry | Heading;

export function pageGroup(headings: Heading[], row: NavigationRow, direction: 1 | -1) {
  if ("item" in row) return row.group;
  for (let i = headings.indexOf(row); headings[i]; i += direction) {
    if (headings[i].entries.length) return headings[i].group;
  }
}

type TrackedBranch = { reference: string; oid: string; current: boolean };
export type ReferenceGroups = Record<Exclude<Group, "directories" | "remotes">, Entry[]> & {
  tracking: Map<string, TrackedBranch | null>;
};

function checkedOut(name: GitName, branch: GitName) {
  const prefix = "refs/heads/";
  if (typeof branch === "string") return name === prefix + branch;
  return typeof name !== "string" && name.bytes.length === prefix.length + branch.bytes.length
    && branch.bytes.every((byte, i) => byte === name.bytes[prefix.length + i]);
}

export function referenceKey(name: GitName) {
  return typeof name === "string" ? name : "bytes/" + name.bytes.join(",");
}

// The graph and the sidebar share one pass over the current tips.
export function referenceIndex(snapshot?: GitSnapshot) {
  const groups: ReferenceGroups = { branches: [], remoteBranches: [], tags: [], tracking: new Map() };
  const labels = new Map<string, string[]>();
  const tips = new Map<string, CommitTip[]>();
  const solo = new Map<string, { name: GitName; oid: string; badge: string; tip: CommitTip }>();
  const headOid = snapshot && snapshot.head.kind !== "unborn" ? snapshot.head.oid : undefined;
  if (!snapshot?.repository) return { labels, groups, tips, solo, headOid };
  function addTip(oid: string, badge: string, tip: CommitTip) {
    const names = labels.get(oid);
    if (names) names.push(badge);
    else labels.set(oid, [badge]);
    const at = tips.get(oid);
    if (at) at.push(tip);
    else tips.set(oid, [tip]);
  }
  const { head, repository } = snapshot;
  if (headOid) addTip(headOid, "HEAD", { kind: "head", label: "HEAD" });
  const upstream = repository.upstream && "refs/remotes/" + gitName(repository.upstream);
  for (const ref of repository.refs) {
    const name = ref.name;
    const full = gitName(name);
    const prefix = /^refs\/(heads|remotes|tags)\//.exec(full);
    const label = prefix ? full.slice(prefix[0].length) : full;
    const badge = full === upstream ? "↑ " + label : prefix?.[1] === "tags" ? "tag " + label : label;
    if (!prefix) {
      if (ref.commit) addTip(ref.commit, badge, { kind: "other", label });
      continue;
    }
    const group = prefix[1] === "heads" ? "branches" : prefix[1] === "remotes" ? "remoteBranches" : "tags";
    const current = group === "branches" && head.kind === "branch" && checkedOut(name, head.branch);
    const tip: CommitTip = {
      kind: group === "branches" ? "branch" : group === "tags" ? "tag" : "remote",
      label, current, upstream: full === upstream,
    };
    const key = referenceKey(name);
    if (ref.commit) {
      addTip(ref.commit, badge, tip);
      if (group !== "tags" && !ref.symbolic) solo.set(key, { name, oid: ref.commit, badge, tip });
    }
    if (group === "branches" && typeof ref.upstream === "string") {
      // Multiple local branches can follow the same remote tip. Never pick the first.
      groups.tracking.set(ref.upstream,
        !groups.tracking.has(ref.upstream) && typeof name === "string" && !ref.symbolic && ref.commit
          ? { reference: name, oid: ref.commit, current } : null);
    }
    const detail = !ref.commit ? "No local commit" : ref.symbolic ? "→ " + gitName(ref.symbolic).replace(/^refs\/remotes\//, "") : undefined;
    groups[group].push({
      key,
      group, label, detail, title: full,
      current, item: ref,
    });
  }
  return { labels, groups, tips, solo, headOid };
}

export function freeBranches(snapshot: GitSnapshot, trees: GitWorktree[]) {
  const taken = new Set(trees.map(tree => tree.branch));
  const { head } = snapshot;
  if (head.kind !== "detached" && typeof head.branch === "string") taken.add(head.branch);
  const branches = new Map<string, string>();
  const prefix = "refs/heads/";
  for (const { name, symbolic, commit } of snapshot.repository?.refs ?? []) {
    if (typeof name !== "string" || !name.startsWith(prefix) || symbolic || !commit) continue;
    const branch = name.slice(prefix.length);
    if (!taken.has(branch)) branches.set(branch, commit);
  }
  return branches;
}

export function canOpenWorktree(tree: GitWorktree, cwd?: string) {
  return !tree.bare && !tree.prunable && tree.path !== cwd;
}

function treeBranch(tree: Pick<GitWorktree, "branch" | "head">) {
  return tree.branch ? gitName(tree.branch) : tree.head ? "Detached · " + tree.head.slice(0, 9) : "";
}

export function projectDirectories(project: GitProjectWorktrees | undefined, workspace: ProjectSnapshot, filter: string,
  folders: readonly ProjectPlace[] = []) {
  const query = filter.trim().toLowerCase();
  const visibleTeams = new Set(workspace.teams.filter(team => team.cwd).map(team => team.id));
  // By team, or by the folder's path, which no team's id can be.
  const attached = new Map<string | undefined, { source: string; detail: string }>();
  const repositories = project?.repositories.filter(repository => !repository.current).flatMap(repository => {
    const source = gitName(repository.folderPath);
    const name = source.slice(source.lastIndexOf("/") + 1) || source;
    const worktrees = repository.worktrees.flatMap((tree: GitProjectWorktree) => {
      const state = !tree.available ? "Unavailable" : tree.locked ? "Locked" : tree.main ? "Main" : "Linked";
      const inUse = tree.projectFolder || tree.teams.length > 0;
      const detail = [inUse ? "In use" : "", state, treeBranch(tree)].filter(Boolean).join(" · ");
      const path = gitName(tree.path);
      const primary = tree.projectFolder && !!workspace.cwd;
      const teams = tree.teams.filter(team => visibleTeams.has(team));
      const folder = folders.some(({ cwd }) => cwd === tree.path);
      if (primary || folder || teams.length) {
        const row = { source, detail: [name, "In use", tree.locked ? "Locked" : "", treeBranch(tree)].filter(Boolean).join(" · ") };
        if (primary) attached.set(undefined, row);
        if (folder) attached.set(tree.path, row);
        for (const team of teams) attached.set(team, row);
        return [];
      }
      if (query && ![source, path, detail].some(value => value.toLowerCase().includes(query))) return [];
      return [{ path, detail, openId: tree.openId }];
    });
    return worktrees.length ? [{ source, name, worktrees }] : [];
  }) ?? [];
  return { attached, repositories, unavailable: project?.unavailable.map(gitName) ?? [] };
}

export function directories(workspace: ProjectSnapshot, teamId?: string, trees: GitWorktree[] = [],
  project?: ReturnType<typeof projectDirectories>["attached"], selectedPath?: string, folders: readonly ProjectPlace[] = []) {
  const entries: Entry[] = [];
  const byPath = new Map(trees.map(tree => [tree.path, tree]));
  const assigned = new Set<string>();
  function detail(tree: GitWorktree) {
    const state = tree.bare ? "Bare" : tree.prunable ? "Missing" : tree.main ? "Main" : tree.locked ? "Locked" : "";
    return [state, treeBranch(tree)].filter(Boolean).join(" · ");
  }
  function add(name: string, cwd: string, id?: string, branch?: string) {
    const worktree = byPath.get(cwd);
    const other = project?.get(id);
    assigned.add(cwd);
    entries.push({
      key: id === undefined ? "workspace" : "team/" + id, group: "directories", label: name,
      detail: worktree ? detail(worktree) : other?.detail ?? branch,
      title: other ? `${cwd}\n${other.source}` : cwd, current: selectedPath === undefined ? teamId === id : cwd === selectedPath,
      item: worktree ? { teamId: id, worktree } : { teamId: id },
    });
  }
  if (workspace.cwd) add(workspace.name, workspace.cwd);
  for (const team of workspace.teams) {
    if (team.cwd) add(team.name, team.cwd, team.id, team.branch);
  }
  // The project's folders that neither the project itself nor a team opens.
  for (const folder of folders) {
    const { cwd } = folder;
    if (assigned.has(cwd)) continue;
    assigned.add(cwd);
    const worktree = byPath.get(cwd);
    const other = project?.get(cwd);
    entries.push({
      key: "folder/" + cwd, group: "directories", label: cwd.slice(cwd.lastIndexOf("/") + 1) || cwd,
      detail: worktree ? detail(worktree) : other?.detail, title: cwd, current: cwd === selectedPath,
      item: worktree ? { folder, worktree } : { folder },
    });
  }
  for (const tree of trees) {
    if (assigned.has(tree.path)) continue;
    // The host's action ID changes with HEAD. Keep the visual row by path,
    // with separate keys for any other registrations at the same path.
    const key = byPath.get(tree.path) === tree ? "worktree/" + tree.path : "registration/" + tree.id;
    entries.push({
      key, group: "directories", current: tree.path === selectedPath,
      label: gitName(tree.path.slice(tree.path.lastIndexOf("/") + 1) || tree.path),
      title: gitName(tree.path), detail: detail(tree), item: { standalone: true, worktree: tree },
    });
  }
  return entries;
}

export function occupiedTree(trees: GitWorktree[], owner: string, cwd: string | undefined,
  expected?: { branch: string | null; oid: string | null }) {
  const matches = trees.filter(row => row.id === owner);
  if (matches.length !== 1) return;
  const [tree] = matches;
  if (!canOpenWorktree(tree, cwd) || trees.some(row => row !== tree && row.path === tree.path)) return;
  if (expected && (tree.branch !== expected.branch || tree.head !== expected.oid)) return;
  return tree;
}

export function branchOwner(workspace: ProjectSnapshot, teamId: string | undefined, tree: GitWorktree, selectedPath?: string) {
  const matches = directories(workspace, teamId, [tree], undefined, selectedPath).filter(row =>
    "worktree" in row.item && row.item.worktree === tree);
  if (matches.length !== 1 || matches[0].current) return;
  const { item, label } = matches[0];
  if ("worktree" in item) return { item, label };
}

export function remoteEntry(remote: GitRemote): Entry {
  const { name, url, push } = remote;
  const detail = url === null ? "Settings unavailable" : gitName(url);
  return {
    key: "remote/" + name, group: "remotes", label: gitName(name), detail,
    title: url === null ? detail : "Fetch " + detail + "\nPush " + gitName(push ?? url),
    current: false, item: { remote },
  };
}

export function navigationRows(entries: Record<Group, Entry[]>, filter: string, folded: ReadonlySet<Group>,
  addBranch = false, showRemotes = false, addTag = false, projectCount = 0) {
  const rows: NavigationRow[] = [];
  const headings: Heading[] = [];
  const query = filter.trim().toLowerCase();
  for (const [group, label] of sections) {
    const matches = query ? entries[group].filter(entry =>
      entry.label.toLowerCase().includes(query) || entry.detail?.toLowerCase().includes(query)
      || entry.title.toLowerCase().includes(query)) : entries[group];
    const keep = (group === "branches" && addBranch) || (group === "remotes" && showRemotes) || (group === "tags" && addTag);
    const extra = group === "directories" ? projectCount : 0;
    if (!matches.length && !extra && (query || !keep)) continue;
    const expanded = !folded.has(group);
    const heading = { key: group, group, label, expanded, count: matches.length + extra, offset: rows.length, entries: expanded ? matches : [] };
    headings.push(heading);
    rows.push(heading);
    if (expanded) for (const entry of matches) rows.push(entry);
  }
  return { rows, headings };
}

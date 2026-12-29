import type { GitName, GitReference, GitRemote, GitSnapshot, WorkspaceSnapshot } from "@keepdeck/plugin-api";
import { gitName } from "./names";

export type NavigationItem = GitReference | { teamId?: string } | { remote: GitRemote };

const sections = [
  ["directories", "Working directories"], ["branches", "Branches"], ["remotes", "Remotes"], ["tags", "Tags"],
] as const;
export type Group = typeof sections[number][0];

export interface Entry {
  key: string;
  group: Group;
  label: string;
  detail?: string;
  title: string;
  current: boolean;
  item: NavigationItem;
}

interface Heading {
  key: Group;
  group: Group;
  label: string;
  count: number;
  expanded: boolean;
}

export type NavigationRow = Entry | Heading;
export type ReferenceGroups = Record<Exclude<Group, "directories">, Entry[]>;

function checkedOut(name: GitName, branch: GitName) {
  const prefix = "refs/heads/";
  if (typeof branch === "string") return name === prefix + branch;
  return typeof name !== "string" && name.bytes.length === prefix.length + branch.bytes.length
    && branch.bytes.every((byte, i) => byte === name.bytes[prefix.length + i]);
}

// The graph and the sidebar share one pass over the current tips.
export function referenceIndex(snapshot?: GitSnapshot) {
  const groups: ReferenceGroups = { branches: [], remotes: [], tags: [] };
  const labels = new Map<string, string[]>();
  if (!snapshot?.repository) return { labels, groups };
  const { head, repository } = snapshot;
  if (head.kind !== "unborn") labels.set(head.oid, ["HEAD"]);
  const upstream = repository.upstream && "refs/remotes/" + gitName(repository.upstream);
  for (const ref of repository.refs) {
    const name = ref.name;
    const full = gitName(name);
    const prefix = /^refs\/(heads|remotes|tags)\//.exec(full);
    const label = prefix ? full.slice(prefix[0].length) : full;
    const badge = full === upstream ? "↑ " + label : prefix?.[1] === "tags" ? "tag " + label : label;
    if (ref.commit) {
      const tips = labels.get(ref.commit);
      if (tips) tips.push(badge);
      else labels.set(ref.commit, [badge]);
    }
    if (!prefix) continue;
    const group = prefix[1] === "heads" ? "branches" : prefix[1] === "remotes" ? "remotes" : "tags";
    const detail = !ref.commit ? "No local commit" : ref.symbolic ? "→ " + gitName(ref.symbolic).replace(/^refs\/remotes\//, "") : undefined;
    groups[group].push({
      key: typeof name === "string" ? name : "bytes/" + name.bytes.join(","),
      group, label, detail, title: full,
      current: group === "branches" && head.kind === "branch" && checkedOut(name, head.branch), item: ref,
    });
  }
  return { labels, groups };
}

export function directories(workspace: WorkspaceSnapshot, teamId?: string) {
  const entries: Entry[] = [];
  function add(name: string, cwd: string, id?: string, branch?: string) {
    entries.push({
      key: id === undefined ? "workspace" : "team/" + id, group: "directories", label: name, detail: branch,
      title: cwd, current: teamId === id, item: { teamId: id },
    });
  }
  if (workspace.cwd) add(workspace.name, workspace.cwd);
  for (const team of workspace.teams) {
    if (team.cwd) add(team.name, team.cwd, team.id, team.branch);
  }
  return entries;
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
  addBranch = false, showRemotes = false) {
  const rows: NavigationRow[] = [];
  const query = filter.trim().toLowerCase();
  for (const [group, label] of sections) {
    const matches = query ? entries[group].filter(entry =>
      entry.label.toLowerCase().includes(query) || entry.detail?.toLowerCase().includes(query)
      || entry.title.toLowerCase().includes(query)) : entries[group];
    const keep = (group === "branches" && addBranch) || (group === "remotes" && showRemotes);
    if (!matches.length && (query || !keep)) continue;
    const expanded = !folded.has(group);
    rows.push({ key: group, group, label, expanded, count: matches.length });
    if (expanded) for (const entry of matches) rows.push(entry);
  }
  return rows;
}

import type { GitBranchAction, GitIntegrationKind, GitGraphRow, GitRemote, WorkspaceSnapshot } from "@keepdeck/plugin-api";
import type { MenuAction } from "@keepdeck/ui-kit";
import type { NavigationItem } from "./navigationModel";
import type { GraphModel } from "./graphModel";
import { branchLabels, remoteLabels, remoteRefusals } from "./activity";

export type GitItem = NavigationItem | GitGraphRow;
export type OpenMenu = (point: { x: number; y: number }, item: GitItem) => void;

export type PlanTarget = { kind: GitIntegrationKind; oid: string; reference: string | null };
export type BranchTarget = { kind: GitBranchAction["kind"]; oid: string | null; reference: string | null };
export type RemoteTarget = { kind: "add" } | { kind: "rename" | "remove" | "setUrl"; remote: GitRemote };

export function actionsFor(item: GitItem, workspace: WorkspaceSnapshot, graph: GraphModel,
  activate: (item: NavigationItem) => void, copy: (value: string) => void,
  plan?: (target: PlanTarget) => void,
  branches?: { current: string | null; open(target: BranchTarget): void },
  openRemote?: (target: RemoteTarget) => void): MenuAction[] {
  function branchActions(oid: string, reference: string | null): MenuAction[] {
    if (!branches) return [];
    const active = reference !== null && reference === branches.current;
    const action = (kind: BranchTarget["kind"], disabled = false): MenuAction => ({
      id: kind, label: branchLabels[kind] + "…", disabled,
      refusal: disabled ? "This is the current branch." : undefined,
      onSelect: () => branches.open({ kind, oid, reference }),
    });
    const local = reference?.startsWith("refs/heads/");
    return local
      ? [action("switch", active), action("create"), action("rename"), action("delete", active)]
      : [action("create"), action("detach")];
  }
  const integrate = (oid: string, reference: string | null = null): MenuAction[] => !plan ? [] : [
    { id: "merge", label: "Merge into current branch…", onSelect: () => plan({ kind: "merge", oid, reference }) },
    { id: "rebase", label: "Rebase current branch onto this…", onSelect: () => plan({ kind: "rebase", oid, reference }) },
  ];
  if ("parents" in item) return [
    { id: "inspect", label: "Show commit details", onSelect: () => graph.history.select(item) },
    ...branchActions(item.oid, null),
    ...integrate(item.oid),
    { id: "sha", label: "Copy commit SHA", onSelect: () => copy(item.oid) },
    { id: "subject", label: "Copy commit subject", disabled: !item.subject || item.subjectTruncated,
      onSelect: () => copy(item.subject) },
  ];
  if ("oid" in item) {
    const name = typeof item.name === "string" ? item.name : undefined;
    const tag = name?.startsWith("refs/tags/");
    const actions: MenuAction[] = [
      { id: "open", label: "Show target commit", disabled: !item.commit, onSelect: () => activate(item) },
    ];
    if (name && item.commit && !item.symbolic) {
      actions.push(...branchActions(item.commit, name));
      if (!tag) actions.push(...integrate(item.commit, name));
    }
    // Escaped display names cannot round-trip through the text clipboard.
    if (name) actions.push({
      id: "copy", label: tag ? "Copy tag name" : "Copy branch name",
      onSelect: () => copy(name.replace(/^refs\/(heads|remotes|tags)\//, "")),
    });
    actions.push({ id: "oid", label: "Copy object ID", onSelect: () => copy(item.oid) });
    return actions;
  }
  if ("remote" in item) {
    const { remote } = item;
    const commands: MenuAction[] = openRemote ? (["setUrl", "rename", "remove"] as const).map(kind => ({
      id: kind, label: remoteLabels[kind] + "…", disabled: remote.url === null,
      refusal: remote.url === null ? remoteRefusals.remoteUnsupported : undefined,
      onSelect: () => openRemote({ kind, remote }),
    })) : [];
    commands.push({ id: "copy", label: "Copy remote name", onSelect: () => copy(remote.name) });
    return commands;
  }
  const cwd = item.teamId === undefined ? workspace.cwd : workspace.teams.find(t => t.id === item.teamId)?.cwd;
  if (!cwd) return [];
  return [
    { id: "open", label: "Open working directory", onSelect: () => activate(item) },
    { id: "path", label: "Copy directory path", onSelect: () => copy(cwd) },
  ];
}

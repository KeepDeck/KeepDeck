import type { GitGraphRow, WorkspaceSnapshot } from "@keepdeck/plugin-api";
import type { MenuAction } from "@keepdeck/ui-kit";
import type { NavigationItem } from "./navigationModel";
import type { GraphModel } from "./graphModel";

export type GitItem = NavigationItem | GitGraphRow;
export type OpenMenu = (point: { x: number; y: number }, item: GitItem) => void;

export function actionsFor(item: GitItem, workspace: WorkspaceSnapshot, graph: GraphModel,
  activate: (item: NavigationItem) => void, copy: (value: string) => void): MenuAction[] {
  if ("parents" in item) return [
    { id: "inspect", label: "Show commit details", onSelect: () => graph.history.select(item) },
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
    // Escaped display names cannot round-trip through the text clipboard.
    if (name) actions.push({
      id: "copy", label: tag ? "Copy tag name" : "Copy branch name",
      onSelect: () => copy(name.replace(/^refs\/(heads|remotes|tags)\//, "")),
    });
    actions.push({ id: "oid", label: "Copy object ID", onSelect: () => copy(item.oid) });
    return actions;
  }
  const cwd = item.teamId === undefined ? workspace.cwd : workspace.teams.find(t => t.id === item.teamId)?.cwd;
  if (!cwd) return [];
  return [
    { id: "open", label: "Open working directory", onSelect: () => activate(item) },
    { id: "path", label: "Copy directory path", onSelect: () => copy(cwd) },
  ];
}

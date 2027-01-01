import type { GitBranchAction, GitIntegrationKind, GitRewriteRequest, GitGraphRow, GitRangeChoice, GitRemote, GitWorktree, WorkspaceSnapshot } from "@keepdeck/plugin-api";
import type { MenuAction } from "@keepdeck/ui-kit";
import { canOpenWorktree, type NavigationItem, type ReferenceGroups } from "./navigationModel";
import { gitName } from "./names";
import { prefix } from "./tracking";
import { branchLabels, remoteLabels, remoteRefusals, worktreeLabels, worktreeRefusals } from "./activity";

export type GitItem = NavigationItem | GitGraphRow;
export type OpenMenu = (point: { x: number; y: number }, item: GitItem) => void;

export type PlanTarget = { kind: GitIntegrationKind; oid: string; reference: string | null; ffOnly?: boolean; rewrite?: GitRewriteRequest; parents?: string[]; mainline?: string };
export type BranchTarget = { kind: GitBranchAction["kind"]; oid: string | null; reference: string | null; upstream?: string };

export function remoteBranchSource({ kind, reference }: BranchTarget) {
  return kind === "create" && reference?.startsWith(prefix) ? reference : undefined;
}

export function branchCheckout(item: NavigationItem, tracking: ReferenceGroups["tracking"], current: boolean):
  { target: BranchTarget; active: boolean } | undefined {
  if (!("oid" in item) || typeof item.name !== "string" || !item.commit || item.symbolic) return;
  const { name: reference, commit: oid } = item;
  if (reference.startsWith("refs/heads/")) return { target: { kind: "switch", reference, oid }, active: current };
  if (!reference.startsWith(prefix)) return;
  const local = tracking.get(reference);
  return local
    ? { target: { kind: "switch", reference: local.reference, oid: local.oid, upstream: reference }, active: local.current }
    : { target: { kind: "create", reference, oid }, active: false };
}

export function branchActionLabel({ kind, reference, upstream }: BranchTarget) {
  if (kind === "switch" && upstream && reference) return "Check out local branch “" + gitName(reference.slice("refs/heads/".length)) + "”";
  if (reference?.startsWith(prefix)) {
    if (kind === "create") return "Create local branch";
    if (kind === "detach") return "Check out detached";
  }
  return branchLabels[kind];
}

export type TagTarget =
  | { kind: "create"; commit: string }
  | { kind: "show" | "delete"; name: string; oid: string; commit: string };
export type PushTarget = { kind: "deleteBranch"; tracking: string; oid: string }
  | { kind: "publishTag" | "deleteTag"; name: string; oid: string };
export type TrackingTarget =
  | { kind: "setUpstream" | "unsetUpstream"; branch: string; upstream: string | null; suggested?: string }
  | { kind: "forgetTracking"; reference: string };
export type RemoteTarget = { kind: "add" } | { kind: "rename" | "remove" | "setUrl"; remote: GitRemote };
export type RemoteSelection = RemoteTarget | { kind: "contact"; remote: GitRemote };
export type WorktreeTarget = { kind: "create"; commit: string; branch: string | null }
  | { kind: "open" | "move" | "lock" | "unlock" | "remove"; tree: GitWorktree };
export const openWorktreeLabel = "Open in Git";

export function actionsFor(item: GitItem, workspace: WorkspaceSnapshot, inspect: (row: GitGraphRow) => void,
  activate: (item: NavigationItem) => void, copy: (value: string) => void,
  plan?: (target: PlanTarget) => void,
  branches?: { reset?(oid: string | null): void; push?(target: PushTarget): void; tag?(target: TagTarget): void; track?(target: TrackingTarget): void;
    tracking: ReferenceGroups["tracking"]; current: string | null; open(target: BranchTarget): void; reflog(reference: string | null): void },
  remotes?: { writable: boolean; open(target: RemoteSelection): void },
  worktrees?: { cwd?: string; writable: boolean; open(target: WorktreeTarget): void },
  ranges?: { left?: string; version: string; base?(oid: string): void; solo?(): void; pin(oid: string): void; show(choice: GitRangeChoice): void }): MenuAction[] {
  function compare(oid: string): MenuAction[] {
    if (!ranges) return [];
    const { left, version, pin, show } = ranges;
    const actions = [{ id: "pin", label: "Select for comparison", onSelect: () => pin(oid) }];
    if (left) {
      actions.push(
        { id: "direct", label: "Compare " + left.slice(0, 10) + " → this commit",
          onSelect: () => show({ kind: "direct", left, right: oid }) },
        { id: "mergeBase", label: "Compare from common base with " + left.slice(0, 10),
          onSelect: () => show({ kind: "mergeBase", left, right: oid }) },
      );
    }
    actions.push({ id: "working", label: "Compare with working tree",
      onSelect: () => show({ kind: "working", left: oid, version, untracked: false }) });
    return actions;
  }
  function createWorktree(commit: string, branch: string | null): MenuAction[] {
    return worktrees?.writable ? [{
      id: "createWorktree", label: "Create worktree…",
      onSelect: () => worktrees.open({ kind: "create", commit, branch }),
    }] : [];
  }
  function branchActions(oid: string, reference: string | null, checkout?: ReturnType<typeof branchCheckout>): MenuAction[] {
    if (!branches) return [];
    const action = (target: BranchTarget, disabled = false): MenuAction => ({
      id: target.kind, label: branchActionLabel(target) + "…", disabled,
      refusal: disabled ? "This is the current branch." : undefined,
      onSelect: () => branches.open(target),
    });
    const create = action({ kind: "create", oid, reference });
    if (!checkout) return [create, action({ kind: "detach", oid, reference })];
    const actions = [action(checkout.target, checkout.active)];
    if (checkout.target.kind !== "create") actions.push(create);
    if (reference?.startsWith("refs/heads/")) actions.push(
      action({ kind: "rename", oid, reference }), action({ kind: "delete", oid, reference }, checkout.active),
    );
    else actions.push(action({ kind: "detach", oid, reference }));
    return actions;
  }
  const integrate = (oid: string, reference: string | null = null): MenuAction[] => !plan ? [] : [
    { id: "merge", label: "Merge into current branch…", onSelect: () => plan({ kind: "merge", oid, reference }) },
    { id: "rebase", label: "Rebase current branch onto this…", onSelect: () => plan({ kind: "rebase", oid, reference }) },
  ];
  if ("parents" in item) return [
    { id: "inspect", label: "Show commit details", onSelect: () => inspect(item) },
    ...compare(item.oid),
    ...ranges?.base ? [{ id: "historyBase", label: "Use as branch history base", onSelect: () => ranges.base?.(item.oid) }] : [],
    ...branchActions(item.oid, null),
    ...createWorktree(item.oid, null),
    ...branches?.tag ? [{ id: "createTag", label: "Create tag here…",
      onSelect: () => branches.tag?.({ kind: "create", commit: item.oid }) }] : [],
    ...plan ? [
      { id: "cherryPick", label: "Cherry-pick into current branch…",
        onSelect: () => plan({ kind: "cherryPick", oid: item.oid, reference: null, parents: item.parents }) },
      { id: "revert", label: "Revert on current branch…",
        onSelect: () => plan({ kind: "revert", oid: item.oid, reference: null, parents: item.parents }) },
    ] : [],
    ...branches?.reset ? [
      { id: "reset", label: "Reset to this commit…", onSelect: () => branches.reset?.(item.oid) },
      { id: "resetPoints", label: "Restore a reset point…", onSelect: () => branches.reset?.(null) },
    ] : [],
    ...integrate(item.oid),
    ...plan ? [{ id: "interactiveRebase", label: "Interactive rebase after this commit…",
      onSelect: () => plan({ kind: "rebase", oid: item.oid, reference: null, rewrite: { kind: "plan", steps: null } }) }] : [],
    { id: "sha", label: "Copy commit SHA", onSelect: () => copy(item.oid) },
    { id: "subject", label: "Copy commit subject", disabled: !item.subject || item.subjectTruncated,
      onSelect: () => copy(item.subject) },
  ];
  if ("oid" in item) {
    const name = typeof item.name === "string" ? item.name : undefined;
    const tag = name?.startsWith("refs/tags/");
    const actions: MenuAction[] = [];
    const commit = item.commit;
    if (branches && name && commit && !item.symbolic && !tag) {
      actions.push(...branchActions(commit, name, branchCheckout(item, branches.tracking, name === branches.current)));
    }
    actions.push({ id: "open", label: "Show target commit", disabled: !commit, onSelect: () => activate(item) });
    if (ranges?.solo) actions.push({ id: "solo", label: "Solo branch", onSelect: ranges.solo });
    if (commit && ranges) {
      actions.push(...compare(commit), { id: "sha", label: "Copy commit SHA", onSelect: () => copy(commit) });
    }
    if (name && item.commit && !item.symbolic) {
      if (tag) actions.push(...branchActions(item.commit, name));
      if (name.startsWith("refs/heads/")) actions.push(...createWorktree(item.commit, name.slice("refs/heads/".length)));
      if (!tag) actions.push(...integrate(item.commit, name));
      if (tag && branches?.tag) {
        const selected = { name: name.slice("refs/tags/".length), oid: item.oid, commit: item.commit };
        actions.push(
          { id: "showTag", label: "Show tag details…", onSelect: () => branches.tag?.({ kind: "show", ...selected }) },
          ...branches.push ? [
            { id: "publishTag", label: "Publish tag…",
              onSelect: () => branches.push?.({ kind: "publishTag", ...selected }) },
            { id: "deleteRemoteTag", label: "Delete remote tag…",
              onSelect: () => branches.push?.({ kind: "deleteTag", ...selected }) },
          ] : [],
          { id: "deleteTag", label: "Delete local tag…", onSelect: () => branches.tag?.({ kind: "delete", ...selected }) },
        );
      }
    }
    if (branches && name?.startsWith("refs/heads/") && !item.symbolic) {
      if (branches.track && (item.upstream === null || typeof item.upstream === "string")) {
        const branch = name.slice("refs/heads/".length);
        const upstream = item.upstream;
        actions.push({ id: "setUpstream", label: upstream ? "Change upstream…" : "Set upstream…",
          onSelect: () => branches.track?.({ kind: "setUpstream", branch, upstream }) });
        if (upstream) actions.push({ id: "unsetUpstream", label: "Unset upstream…",
          onSelect: () => branches.track?.({ kind: "unsetUpstream", branch, upstream }) });
      }
      actions.push({ id: "reflog", label: "Show branch reflog…", onSelect: () => branches.reflog(name) });
    }
    if (branches?.track && name?.startsWith("refs/remotes/") && !item.symbolic && item.commit) {
      if (branches.push) actions.push({ id: "deleteRemoteBranch", label: "Delete remote branch…",
        onSelect: () => branches.push?.({ kind: "deleteBranch", tracking: name, oid: item.oid }) });
      actions.push({ id: "forgetTracking", label: "Delete local tracking ref…",
        onSelect: () => branches.track?.({ kind: "forgetTracking", reference: name }) });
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
    const commands: MenuAction[] = [];
    if (remotes) {
      const { open } = remotes;
      function action(kind: Exclude<RemoteSelection["kind"], "add">): MenuAction {
        return {
          id: kind, label: kind === "contact" ? "Check connection…" : remoteLabels[kind] + "…",
          disabled: remote.url === null,
          refusal: remote.url === null ? remoteRefusals.remoteUnsupported : undefined,
          onSelect: () => open({ kind, remote }),
        };
      }
      commands.push(action("contact"));
      if (remotes.writable) commands.push(action("setUrl"), action("rename"), action("remove"));
    }
    commands.push({ id: "copy", label: "Copy remote name", onSelect: () => copy(remote.name) });
    return commands;
  }
  const tree = item.worktree;
  const cwd = item.standalone ? item.worktree.path
    : item.folder ? item.folder.cwd
    : item.teamId === undefined ? workspace.cwd : workspace.teams.find(t => t.id === item.teamId)?.cwd;
  if (!cwd) return [];
  const actions: MenuAction[] = [];
  if (!item.standalone) actions.push({ id: "open", label: "Open working directory", onSelect: () => activate(item) });
  if (branches && worktrees?.cwd === cwd) {
    actions.push({ id: "reflog", label: "Show HEAD reflog…", onSelect: () => branches.reflog(null) });
  }
  if (worktrees && tree) {
    if (item.standalone && canOpenWorktree(tree, worktrees.cwd)) actions.push({
      id: "workspace", label: openWorktreeLabel + "…", onSelect: () => worktrees.open({ kind: "open", tree }),
    });
    if (worktrees.writable) {
      const manage = (kind: "move" | "lock" | "unlock" | "remove"): MenuAction => {
        const refusal = tree.main ? worktreeRefusals.worktreeMain
          : tree.path === worktrees.cwd ? "Switch to a different working directory first."
          : tree.bare || tree.prunable ? worktreeRefusals.worktreeUnsupported
          : tree.locked && kind !== "unlock" ? worktreeRefusals.worktreeLocked
          : kind === "remove" && !item.standalone ? "This directory belongs to a workspace or team." : undefined;
        return { id: kind, label: worktreeLabels[kind] + "…", disabled: !!refusal, refusal,
          onSelect: () => worktrees.open({ kind, tree }) };
      };
      actions.push(manage("move"), manage(tree.locked ? "unlock" : "lock"), manage("remove"));
    }
  }
  actions.push({ id: "path", label: "Copy directory path", onSelect: () => copy(cwd) });
  return actions;
}

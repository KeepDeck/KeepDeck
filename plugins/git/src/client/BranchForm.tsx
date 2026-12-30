import type { GitBranchAction, GitBranchPlan, GitOperations, GitRemote, GitSnapshot, GitWorktree, WorkspaceSnapshot } from "@keepdeck/plugin-api";
import { Button, noAutoCorrect } from "@keepdeck/ui-kit";
import { useLayoutEffect, useRef, useState } from "react";
import { reasons } from "./GitActivity";
import { gitName } from "./names";
import { branchOwner, occupiedTree } from "./navigationModel";
import { prefix, resolveTracking } from "./tracking";
import { ConfirmPlan } from "./NavigationForm";
import { branchActionLabel, type BranchTarget } from "./objectMenu";
import "./branchForm.css";

type BranchResult = Awaited<ReturnType<GitOperations["planBranch"]>>;

function consequence(plan: GitBranchPlan) {
  switch (plan.action.kind) {
    case "restore": return "Save this reflog position on a new branch. The current branch, index and working tree stay unchanged.";
    case "create": return "Create the branch at this commit and stay on the current checkout.";
    case "rename": return "Rename the local branch and its tracking configuration.";
    case "switch": return "Update the working tree and switch to this local branch.";
    case "detach": return "Check out this commit without a branch. Create a branch to keep new commits.";
    case "delete": return "Delete this local branch and its reflog. Remote branches will be kept.";
  }
}

function matches(plan: GitBranchPlan, scope: string, version: string, target: BranchTarget, action: GitBranchAction) {
  return plan.scope === scope && plan.version === version && plan.target === target.oid
    && plan.reference === target.reference && plan.action.kind === action.kind
    && (!("name" in action) || ("name" in plan.action && plan.action.name === action.name));
}

export function BranchForm({ git, snapshot, target, busy, leaving, workspace, teamId, visit, openWorktree,
  revision, remotes, start, close }: {
  git: Pick<GitOperations, "planBranch" | "worktrees">;
  snapshot: GitSnapshot;
  target: BranchTarget;
  busy: boolean;
  leaving: boolean;
  workspace: WorkspaceSnapshot;
  teamId?: string;
  visit(teamId?: string): void;
  openWorktree(tree: GitWorktree): void;
  revision: number;
  remotes?: GitRemote[];
  start(plan: GitBranchPlan, click: MouseEvent): void;
  close(): void;
}) {
  const { kind, reference, oid } = target;
  const local = reference?.startsWith("refs/heads/") ? reference.slice("refs/heads/".length) : null;
  const named = kind === "create" || kind === "restore" || kind === "rename";
  const remoteSource = kind === "create" && reference?.startsWith(prefix) ? reference : undefined;
  const [name, setName] = useState(() => {
    if (kind === "rename") return local ?? "";
    if (!remoteSource) return "";
    return resolveTracking(remoteSource, remotes ?? [])?.merge.slice("refs/heads/".length)
      ?? remoteSource.slice(remoteSource.lastIndexOf("/") + 1);
  });
  const [review, setReview] = useState(!named);
  const [result, setResult] = useState<BranchResult>();
  const input = useRef<HTMLInputElement>(null);
  const cancel = useRef<HTMLButtonElement>(null);
  const label = branchActionLabel(target);
  useLayoutEffect(() => {
    (input.current ?? cancel.current)?.focus({ preventScroll: true });
    input.current?.select();
  }, []);
  const { scope, version } = snapshot;
  useLayoutEffect(() => {
    if (!review || !oid || leaving) return;
    let active = true;
    const action: GitBranchAction = named ? { kind, name } : { kind };
    setResult(undefined);
    function accept(value: BranchResult) {
      if (!active) return;
      setResult(value.ok && !matches(value.value, scope, version, target, action) ? { ok: false, error: "stale" } : value);
    }
    void git.planBranch(scope, version, action, oid, reference)
      .then(accept, () => accept({ ok: false, error: "unavailable" }));
    return () => { active = false; };
  }, [git, scope, version, target, review, name, leaving, oid, reference, kind, named]);

  const owner = result && !result.ok && "occupied" in result ? result.occupied : undefined;
  const cwd = teamId === undefined ? workspace.cwd : workspace.teams.find(team => team.id === teamId)?.cwd;
  const [tree, setTree] = useState<GitWorktree>();
  useLayoutEffect(() => {
    setTree(undefined);
    if (!owner || leaving) return;
    let active = true;
    void git.worktrees(scope).then(rows => {
      if (!active || !rows.ok) return;
      setTree(occupiedTree(rows.value, owner, cwd, kind === "switch" ? { branch: local, oid } : undefined));
    }, () => {});
    return () => { active = false; };
  }, [git, scope, owner, leaving, revision, cwd, kind, local, oid]);

  const plan = result?.ok ? result.value : undefined;
  const other = owner && tree ? branchOwner(workspace, teamId, tree) : undefined;
  const head = plan?.branch ? gitName(plan.branch) : plan?.head ? "Detached HEAD" : "No commits";
  const canReview = !busy && !!name && (kind !== "rename" || name !== local);
  return (
    <section className="kdg-plan-form kdg-branch-form" aria-label={label}>
      <header><strong>{label}</strong><Button size="sm" ref={cancel} onClick={close}>Cancel</Button></header>
      {!oid ? <p role="status">Make a first commit or choose a reference with a local commit.</p> : <>
        <div className="kdg-plan-source">
          {cwd && (kind === "switch" || kind === "detach") && <><span>Working directory</span><bdi>{gitName(cwd)}</bdi></>}
          {target.upstream && <><span>Tracked remote branch</span><bdi>{gitName(target.upstream)}</bdi></>}
          <span>{kind === "restore" ? "Reflog position" : kind === "create" ? "Start from" : "Target"}</span>
          {reference ? <bdi>{gitName(reference)}</bdi> : kind === "restore" && <bdi>HEAD</bdi>}
          <code className="kd-selectable">{oid}</code>
        </div>
        {remoteSource && <p>After creating the branch, double-click it under Local branches to check it out.</p>}
        {named && <label>{kind === "rename" ? "New branch name" : "Branch name"}
          <input ref={input} {...noAutoCorrect} value={name} onChange={event => {
            setResult(undefined);
            setReview(false);
            setName(event.currentTarget.value);
          }} onKeyDown={event => {
            if (event.key === "Enter" && !event.nativeEvent.isComposing && canReview && !review) setReview(true);
          }} />
        </label>}
        {!review && <Button size="sm" disabled={!canReview}
          onClick={() => setReview(true)}>Review</Button>}
        {review && !result && <p role="status">Checking branch and working tree…</p>}
        {result && !result.ok && <p role="alert">{reasons[result.error]}</p>}
        {other && tree && <>
          <bdi className="kd-selectable">{gitName(tree.path)}</bdi>
          <Button size="sm" disabled={busy || leaving}
            onClick={() => other.item.standalone ? openWorktree(tree) : visit(other.item.teamId)}>
            {other.item.standalone ? "Open as workspace…" : "Open " + other.label}
          </Button>
        </>}
        {plan && <>
          <div className="kdg-plan-source">
            <span>Current checkout</span>
            <bdi>{head}</bdi>
            {plan.head && <code className="kd-selectable">{plan.head}</code>}
          </div>
          {"name" in plan.action && <strong><bdi>{gitName(plan.action.name)}</bdi></strong>}
          <p role="status">{consequence(plan)}</p>
          <ConfirmPlan plan={plan} disabled={busy || leaving} label={label} start={start} />
        </>}
      </>}
    </section>
  );
}

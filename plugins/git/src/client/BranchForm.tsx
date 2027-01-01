import type { GitBranchAction, GitBranchPlan, GitOperations, GitRemote, GitSnapshot, GitWorktree, WorkspaceSnapshot } from "@keepdeck/plugin-api";
import { Button, noAutoCorrect } from "@keepdeck/ui-kit";
import { useLayoutEffect, useMemo, useRef, useState } from "react";
import { reasons } from "./GitActivity";
import { gitName } from "./names";
import { branchOwner, occupiedTree } from "./navigationModel";
import { resolveTracking } from "./tracking";
import { ConfirmPlan } from "./NavigationForm";
import type { Session } from "./session";
import { branchActionLabel, openWorktreeLabel, remoteBranchSource, type BranchTarget } from "./objectMenu";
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

export function BranchForm({ git, worktrees, snapshot, target, busy, leaving, workspace, teamId, selectedPath, visit, openWorktree,
  revision, remotes, start, close }: {
  git: Pick<GitOperations, "planBranch">;
  worktrees: Session["worktrees"];
  snapshot: GitSnapshot;
  target: BranchTarget;
  busy: boolean;
  leaving: boolean;
  workspace: WorkspaceSnapshot;
  teamId?: string;
  selectedPath?: string;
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
  const remoteSource = remoteBranchSource(target);
  const [draft, setDraft] = useState(kind === "rename" ? local ?? "" : undefined);
  const name = draft ?? (remoteSource && remotes
    ? resolveTracking(remoteSource, remotes)?.merge.slice("refs/heads/".length) : undefined) ?? "";
  const [review, setReview] = useState(!named);
  const [result, setResult] = useState<BranchResult>();
  const [lookup, setLookup] = useState(revision);
  const [rows, setRows] = useState<GitWorktree[]>();
  const input = useRef<HTMLInputElement>(null);
  const cancel = useRef<HTMLButtonElement>(null);
  const label = branchActionLabel(target);
  useLayoutEffect(() => {
    (input.current ?? cancel.current)?.focus({ preventScroll: true });
    input.current?.select();
  }, []);
  // Re-registration can change the owner ID without changing the branch tip.
  // Only an occupied branch needs another plan on a worktree notification.
  if (lookup !== revision && (!review || (result && !result.ok && result.error === "branchOccupied"))) {
    setLookup(revision);
  }
  const { scope, version } = snapshot;
  useLayoutEffect(() => {
    if (!review || !oid || leaving) return;
    let active = true;
    const action: GitBranchAction = named ? { kind, name } : { kind };
    setResult(undefined);
    setRows(undefined);
    function accept(value: BranchResult) {
      if (!active) return;
      setResult(value.ok && !matches(value.value, scope, version, target, action) ? { ok: false, error: "stale" } : value);
      if (!value.ok && "occupied" in value && value.occupied) {
        void worktrees(scope, () => active).then(list => {
          if (active && list.ok) setRows(list.value);
        });
      }
    }
    void git.planBranch(scope, version, action, oid, reference)
      .then(accept, () => accept({ ok: false, error: "unavailable" }));
    return () => { active = false; };
  }, [git, scope, version, target, review, name, leaving, oid, reference, kind, named, lookup, worktrees]);

  const owner = result && !result.ok && "occupied" in result ? result.occupied : undefined;
  const cwd = selectedPath ?? (teamId === undefined ? workspace.cwd : workspace.teams.find(team => team.id === teamId)?.cwd);
  const tree = useMemo(() => owner && rows && !leaving
    ? occupiedTree(rows, owner, cwd, kind === "switch" ? { branch: local, oid } : undefined)
    : undefined, [owner, rows, leaving, cwd, kind, local, oid]);

  const plan = result?.ok ? result.value : undefined;
  const other = owner && tree ? branchOwner(workspace, teamId, tree, selectedPath) : undefined;
  const head = plan?.branch ? gitName(plan.branch) : plan?.head ? "Detached HEAD" : "No commits";
  const canReview = !busy && !!name && (kind !== "rename" || name !== local);
  function reviewName() {
    setDraft(name);
    setReview(true);
  }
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
            setDraft(event.currentTarget.value);
          }} onKeyDown={event => {
            if (event.key === "Enter" && !event.nativeEvent.isComposing && canReview && !review) reviewName();
          }} />
        </label>}
        {!review && <Button size="sm" disabled={!canReview}
          onClick={reviewName}>Review</Button>}
        {review && !result && <p role="status">Checking branch and working tree…</p>}
        {result && !result.ok && <p role="alert">{reasons[result.error]}</p>}
        {other && tree && <>
          <bdi className="kd-selectable">{gitName(tree.path)}</bdi>
          <Button size="sm" disabled={busy || leaving}
            onClick={() => other.item.standalone ? openWorktree(tree) : visit(other.item.teamId)}>
            {other.item.standalone ? openWorktreeLabel + "…" : "Open " + other.label}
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

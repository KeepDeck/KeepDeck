import type { GitBranchAction, GitBranchPlan, GitOperations, GitResult, GitSnapshot, WorkspaceSnapshot } from "@keepdeck/plugin-api";
import { Button, noAutoCorrect } from "@keepdeck/ui-kit";
import { useLayoutEffect, useRef, useState } from "react";
import { branchLabels } from "./activity";
import { reasons } from "./GitActivity";
import { gitName } from "./names";
import { ConfirmPlan } from "./NavigationForm";
import type { BranchTarget } from "./objectMenu";
import "./branchForm.css";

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

export function BranchForm({ git, snapshot, target, busy, leaving, workspace, teamId, visit, start, close }: {
  git: Pick<GitOperations, "planBranch" | "worktrees">;
  snapshot: GitSnapshot;
  target: BranchTarget;
  busy: boolean;
  leaving: boolean;
  workspace: WorkspaceSnapshot;
  teamId?: string;
  visit(teamId: string): void;
  start(plan: GitBranchPlan, click: MouseEvent): void;
  close(): void;
}) {
  const { kind, reference, oid } = target;
  const local = reference?.startsWith("refs/heads/") ? reference.slice("refs/heads/".length) : null;
  const named = kind === "create" || kind === "restore" || kind === "rename";
  const [name, setName] = useState(kind === "rename" ? local ?? "" : "");
  const [review, setReview] = useState(!named);
  const [result, setResult] = useState<GitResult<GitBranchPlan>>();
  const input = useRef<HTMLInputElement>(null);
  const cancel = useRef<HTMLButtonElement>(null);
  const label = branchLabels[kind];
  useLayoutEffect(() => {
    (input.current ?? cancel.current)?.focus({ preventScroll: true });
    input.current?.select();
  }, []);
  const { scope, version } = snapshot;
  useLayoutEffect(() => {
    if (!review || !oid || leaving) return;
    let active = true;
    const action: GitBranchAction = named ? { kind, name } : { kind };
    function accept(value: GitResult<GitBranchPlan>) {
      if (!active) return;
      setResult(value.ok && !matches(value.value, scope, version, target, action) ? { ok: false, error: "stale" } : value);
    }
    void git.planBranch(scope, version, action, oid, reference)
      .then(accept, () => accept({ ok: false, error: "unavailable" }));
    return () => { active = false; };
  }, [git, scope, version, target, review, name, leaving, oid, reference, kind, named]);

  const owner = result && !result.ok && "occupied" in result ? result.occupied : undefined;
  const [ownerPath, setOwnerPath] = useState<string>();
  useLayoutEffect(() => {
    setOwnerPath(undefined);
    if (!owner || leaving) return;
    let active = true;
    void git.worktrees(scope).then(rows => {
      if (!active || !rows.ok) return;
      const matches = rows.value.filter(row => row.id === owner && !row.bare && !row.prunable);
      if (matches.length === 1) setOwnerPath(matches[0].path);
    }, () => {});
    return () => { active = false; };
  }, [git, scope, owner, leaving]);

  const plan = result?.ok ? result.value : undefined;
  const cwd = teamId === undefined ? workspace.cwd : workspace.teams.find(team => team.id === teamId)?.cwd;
  // Older hosts have no worktree ID. Rename checks two names and cannot
  // identify the conflicting checkout from the requested spelling alone.
  const occupied = result && !result.ok && result.error === "branchOccupied"
    ? workspace.teams.filter(team => team.id !== teamId && team.cwd && team.cwd !== cwd &&
      (owner !== undefined ? team.cwd === ownerPath
        : kind !== "rename" && team.branch && team.branch === (named ? name : local))) : [];
  const other = occupied.length === 1 ? occupied[0] : undefined;
  const head = plan?.branch ? gitName(plan.branch) : plan?.head ? "Detached HEAD" : "No commits";
  const canReview = !busy && !!name && (kind !== "rename" || name !== local);
  return (
    <section className="kdg-plan-form kdg-branch-form" aria-label={label}>
      <header><strong>{label}</strong><Button size="sm" ref={cancel} onClick={close}>Cancel</Button></header>
      {!oid ? <p role="status">Make a first commit or choose a reference with a local commit.</p> : <>
        <div className="kdg-plan-source">
          <span>{kind === "restore" ? "Reflog position" : kind === "create" ? "Start from" : "Target"}</span>
          {reference ? <bdi>{gitName(reference)}</bdi> : kind === "restore" && <bdi>HEAD</bdi>}
          <code className="kd-selectable">{oid}</code>
        </div>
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
        {other && <Button size="sm" disabled={busy} onClick={() => visit(other.id)}>Open {other.name}</Button>}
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

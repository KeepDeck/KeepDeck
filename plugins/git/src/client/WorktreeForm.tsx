import type {
  GitFailure, GitOperations, GitResult, GitSnapshot, GitWorktree, GitWorktreeAction, GitWorktreePlan,
} from "@keepdeck/plugin-api";
import { Button, Dropdown, noAutoCorrect } from "@keepdeck/ui-kit";
import { Segmented } from "@keepdeck/ui-kit/Segmented";
import { useLayoutEffect, useMemo, useRef, useState } from "react";
import { worktreeLabels } from "./activity";
import { reasons } from "./GitActivity";
import { gitName } from "./names";
import { ConfirmPlan } from "./NavigationForm";
import { canOpenWorktree, freeBranches } from "./navigationModel";
import type { WorktreeTarget } from "./objectMenu";

type Mode = "new" | "existing" | "detached";

function matches(plan: GitWorktreePlan, target: WorktreeTarget, request: GitWorktreeAction) {
  const { action } = plan;
  if (action.kind !== request.kind) return false;
  if ("path" in request && (!("path" in action) || action.path !== request.path)) return false;
  if ("commit" in request) {
    return "commit" in action && action.commit === request.commit && plan.path === request.path
      && plan.head === request.commit && plan.branch === (request.kind === "detach" ? null : request.branch)
      && (request.kind === "detach" || (action.kind === "create" && action.branch === request.branch
        && action.newBranch === request.newBranch));
  }
  return "id" in action && action.id === request.id && target.kind !== "create"
    && plan.path === target.tree.path && plan.head === target.tree.head && plan.branch === target.tree.branch;
}

function consequence(action: GitWorktreeAction) {
  switch (action.kind) {
    case "create": return action.newBranch ? "Create this branch and check it out in a new directory."
      : "Check out this local branch in a new directory.";
    case "detach": return "Check out this commit without a branch. Create a branch to keep new commits.";
    case "move": return "Move this worktree and its files to the new directory.";
    case "lock": return "Protect this worktree from moving, removal and pruning.";
    case "unlock": return "Allow Git to move, remove or prune this worktree again.";
    case "remove": return "Delete this directory, its files and its HEAD reflog. All branches will be kept. Earlier detached commits recorded only in this reflog may become unreachable. Create a branch or tag for any you need before removing the worktree. This cannot be undone.";
  }
}

export function WorktreeForm({ git, snapshot, trees, target, busy, leaving, close, start, revision }: {
  git: Pick<GitOperations, "pickWorktreeParent" | "openWorktree" | "planWorktree">;
  snapshot: GitSnapshot;
  trees?: GitResult<GitWorktree[]>;
  target: WorktreeTarget;
  busy: boolean;
  leaving: boolean;
  close(): void;
  start(plan: GitWorktreePlan, click: MouseEvent): void;
  revision: number;
}) {
  const { scope, version } = snapshot;
  const { kind } = target;
  const tree = kind === "create" ? undefined : target.tree;
  const registered = kind === "open" && trees?.ok && trees.value.some(row =>
    row.id === target.tree.id && row.path === target.tree.path && canOpenWorktree(row));
  const label = kind === "open" ? "Open as workspace" : worktreeLabels[kind];
  const destination = kind === "create" || kind === "move";
  const [parent, setParent] = useState<string>();
  const [name, setName] = useState(kind === "move" ? target.tree.path.split("/").pop() ?? "" : "");
  const [branch, setBranch] = useState("");
  const [mode, setMode] = useState<Mode>("new");
  const [existing, setExisting] = useState(kind === "create" ? target.branch ?? "" : "");
  const choices = useMemo(() => mode === "existing" && trees?.ok ? freeBranches(snapshot, trees.value) : undefined,
    [mode, snapshot, trees]);
  const tip = choices?.get(existing);
  const sourceBranch = mode === "existing" ? undefined : kind === "create" ? target.branch : target.tree.branch;
  const sourceCommit = mode === "existing" ? tip : kind === "create" ? target.commit : target.tree.head;
  const [review, setReview] = useState<GitWorktreeAction | undefined>(
    kind === "lock" || kind === "unlock" || kind === "remove" ? { kind, id: target.tree.id } : undefined,
  );
  const [result, setResult] = useState<GitResult<GitWorktreePlan>>();
  const [failure, setFailure] = useState<GitFailure>();
  const [waiting, setWaiting] = useState(false);
  const request = useRef<symbol | undefined>(undefined);
  const form = useRef<HTMLElement>(null);

  useLayoutEffect(() => {
    if (leaving) return;
    const field = form.current?.querySelector("input");
    (field ?? form.current?.querySelector("button"))?.focus({ preventScroll: true });
    field?.select();
    return () => { request.current = undefined; };
  }, [leaving]);
  useLayoutEffect(() => {
    setResult(undefined);
    if (!review || leaving) return;
    if (review.kind === "create" && !review.newBranch && review.commit !== tip) {
      setReview(undefined);
      return;
    }
    let active = true;
    const action = review;
    function accept(value: GitResult<GitWorktreePlan>) {
      if (!active) return;
      setResult(value.ok && (scope !== value.value.scope || version !== value.value.version
        || !matches(value.value, target, action)) ? { ok: false, error: "stale" } : value);
    }
    void git.planWorktree(scope, version, action).then(accept, () => accept({ ok: false, error: "unavailable" }));
    return () => { active = false; };
  }, [git, scope, version, target, leaving, review, revision, tip]);

  function reset() {
    setResult(undefined);
    setReview(undefined);
    setFailure(undefined);
  }
  async function choose(click: MouseEvent) {
    if (busy || leaving || request.current || (kind === "open" && !registered)) return;
    const current = request.current = Symbol();
    setWaiting(true);
    reset();
    setParent(undefined);
    try {
      if (kind === "open") {
        const opened = await git.openWorktree(scope, target.tree.id, click);
        if (request.current !== current) return;
        if (opened.ok) close();
        else setFailure(opened.error);
      } else {
        const picked = await git.pickWorktreeParent(scope, click);
        if (request.current !== current) return;
        if (picked.ok) setParent(picked.value ?? undefined);
        else setFailure(picked.error);
      }
    } catch {
      if (request.current === current) setFailure("unavailable");
    } finally {
      if (request.current === current) {
        request.current = undefined;
        setWaiting(false);
      }
    }
  }

  const disabled = busy || leaving || waiting;
  const valid = name && name.trim() === name && !name.includes("/") && !name.includes("\0") && name !== "." && name !== "..";
  const path = parent && valid ? (parent.endsWith("/") ? parent : parent + "/") + name : undefined;
  const canReview = !disabled && path && path !== tree?.path
    && (kind !== "create" || (mode === "new" ? !!branch.trim() : mode === "detached" || !!tip));
  function check() {
    if (!canReview || !path || review) return;
    if (kind === "move") setReview({ kind, path, id: target.tree.id });
    if (kind !== "create") return;
    const { commit } = target;
    if (mode === "detached") setReview({ kind: "detach", path, commit });
    else if (mode === "new") setReview({ kind, path, commit, branch, newBranch: true });
    else if (tip) setReview({ kind, path, commit: tip, branch: existing, newBranch: false });
  }
  return (
    <section ref={form} className="kdg-plan-form kdg-worktree-form" aria-label={label}
      onChange={reset} onKeyDown={event => {
        if (event.key === "Escape" && kind === "open" && request.current) {
          event.preventDefault();
          event.stopPropagation();
        }
        if (event.key === "Enter" && !event.nativeEvent.isComposing &&
            event.currentTarget.ownerDocument.activeElement?.tagName === "INPUT") check();
      }}>
      <header><strong>{label}</strong><Button size="sm" disabled={kind === "open" && waiting} onClick={close}>Cancel</Button></header>
      <div className="kdg-plan-source kd-selectable">
        {tree && <><span>Current directory</span><bdi>{gitName(tree.path)}</bdi></>}
        {sourceBranch && <><span>Source branch</span><bdi>{gitName(sourceBranch)}</bdi></>}
        {sourceCommit && <code>{sourceCommit}</code>}
      </div>
      {kind === "open" && <>
        {waiting ? <p role="status">Opening workspace…</p>
          : !trees ? <p role="status">Checking worktrees…</p>
          : !registered ? <p role="alert">Cancel and select the worktree again after refreshing the list.</p>
          : <p>Open this directory in its workspace or create a workspace for it.</p>}
        <button type="button" className="kd-btn kd-btn--sm kd-btn--primary" data-git-open={registered ? target.tree.id : undefined}
          disabled={disabled || !registered} onClick={event => void choose(event.nativeEvent)}>{label}</button>
      </>}
      {kind === "create" && <>
        <Segmented<Mode> size="sm" ariaLabel="Worktree checkout" value={mode} onChange={value => {
          reset();
          setMode(value);
        }} options={[
          { value: "new", label: "New branch" },
          { value: "existing", label: "Existing" },
          { value: "detached", label: "Detached" },
        ]} />
        {mode === "new" && <label>New branch
          <input {...noAutoCorrect} value={branch} onChange={event => setBranch(event.currentTarget.value)} />
        </label>}
        {mode === "existing" && (!trees ? <p role="status">Checking local branches…</p>
          : !trees.ok ? <p role="alert">{reasons[trees.error]}</p>
          : choices?.size ? <div className="kdg-worktree-branch">
            <span>Existing branch</span>
            <Dropdown ariaLabel="Existing branch" className="kdg-worktree-branch-picker" size="sm" disabled={disabled}
              value={tip ? existing : ""} onChange={value => {
                if (value === existing) return;
                reset();
                setExisting(value);
              }} options={[
                { value: "", label: "Choose a free local branch", disabled: true },
                ...[...choices.keys()].map(name => ({ value: name, label: gitName(name) })),
              ]} />
          </div>
          : <p role="status">No free local branches. Create a new branch or use Detached.</p>)}
      </>}
      {destination && <>
        <button type="button" className="kd-btn kd-btn--sm kd-btn--secondary" data-git-parent=""
          disabled={disabled} onClick={event => void choose(event.nativeEvent)}>Choose parent</button>
        {parent && <bdi>{gitName(parent)}</bdi>}
        <label>Directory name
          <input {...noAutoCorrect} value={name} onChange={event => setName(event.currentTarget.value)} />
        </label>
        {name && !valid && <p role="alert">Enter a single directory name without slashes.</p>}
        {path && <div className="kdg-plan-source kd-selectable">
          <span>New directory</span><bdi>{gitName(path)}</bdi>
        </div>}
        {!review && <Button size="sm" disabled={!canReview} onClick={check}>Review</Button>}
      </>}
      {failure && <p role="alert">{reasons[failure]}</p>}
      {review && !result && <p role="status">Checking worktree…</p>}
      {result && !result.ok && <p role="alert">{reasons[result.error]}
        {kind === "remove" && result.error === "worktreeUnsupported"
          && " Check this worktree’s HEAD reflog. Save any detached commits on a local branch or tag before trying again."}
      </p>}
      {result?.ok && <>
        {result.value.action.kind === "create" && <strong><bdi>{gitName(result.value.action.branch)}</bdi></strong>}
        <p role="status">{consequence(result.value.action)}</p>
        <ConfirmPlan plan={result.value} disabled={disabled} label={worktreeLabels[result.value.action.kind]} start={start} />
      </>}
    </section>
  );
}

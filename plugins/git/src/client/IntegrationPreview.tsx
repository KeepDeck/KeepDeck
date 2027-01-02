import type { GitIntegrationPlan, GitOperations, GitResult, GitRewriteRequest, GitSnapshot } from "@keepdeck/plugin-api";
import { Button, Dropdown } from "@keepdeck/ui-kit";
import { useLayoutEffect, useState } from "react";
import type { PlanTarget } from "./objectMenu";
import { reasons } from "./GitActivity";
import { gitName } from "./names";
import { RewriteEditor, RewriteResult } from "./RewriteEditor";
import "./integrationPreview.css";

const publicationWarning = "These commits may already have been published. Rebasing rewrites shared history.";

interface Preview {
  target: PlanTarget;
  original?: GitIntegrationPlan;
  pending: boolean;
  result?: GitResult<GitIntegrationPlan>;
}

export function useIntegration(git: Pick<GitOperations, "planIntegration">, snapshot: GitSnapshot | undefined, interactive: boolean, place: string) {
  const [preview, setPreview] = useState<Preview>();
  const graph = snapshot?.repository?.graphVersion;
  const operation = snapshot?.repository?.operation;
  const status = operation?.kind === "rewrite" ? operation.status : undefined;
  const paused = status?.kind === "paused" ? status : undefined;
  const rewrite = JSON.stringify(paused ? { ...paused, canAbort: undefined } : status);
  useLayoutEffect(() => setPreview(undefined), [interactive, place, snapshot?.scope, snapshot?.version, graph, rewrite]);
  // Restore eligibility can change while the same group is paused. Retire
  // the confirmation and any pending reply, but keep the message editable.
  useLayoutEffect(() => setPreview(current => {
    const draft = current?.target.rewrite;
    return current?.original && draft?.kind === "resume" && !draft.abort && draft.message !== null
      ? { target: current.target, original: current.original, pending: false } : undefined;
  }), [paused?.canAbort]);
  return {
    preview,
    close: () => setPreview(undefined),
    edit(rewrite: GitRewriteRequest) {
      setPreview(current => current?.original ? {
        target: { ...current.target, rewrite }, original: current.original, pending: false,
      } : current);
    },
    open(target: PlanTarget) {
      if (!snapshot || !interactive) return;
      const { scope, version, head } = snapshot;
      if (target.parents && target.parents.length > 1 && !target.mainline) {
        setPreview({ target, pending: false });
        return;
      }
      const draft = preview?.target.rewrite;
      if (target.rewrite?.kind === "resume" && !target.rewrite.abort && target.rewrite.message === null &&
          draft?.kind === "resume" && !draft.abort && draft.id === target.rewrite.id && draft.message !== null &&
          preview && preview.target.oid === target.oid) {
        target = preview.target;
      }
      const sameDraft = target === preview?.target;
      const request: Preview = { target, pending: true, original: sameDraft ? preview?.original : undefined };
      setPreview(request);
      function accept(result: GitResult<GitIntegrationPlan>) {
        if (result.ok) {
          const plan = result.value;
          const resume = target.rewrite?.kind === "resume" ? target.rewrite : undefined;
          const receipt = target.rewrite?.kind === "acknowledge" ? target.rewrite.id : undefined;
          const matches = resume
            ? head.kind === "detached" && plan.rewrite?.resume?.id === resume.id && plan.rewrite.resume.abort === resume.abort
            : head.kind === "branch" && plan.branch === head.branch && plan.head === head.oid && !plan.rewrite?.resume;
          if (!matches || plan.rewrite?.acknowledge !== receipt || (receipt && plan.target !== plan.head) ||
              plan.scope !== scope || plan.version !== version || plan.kind !== target.kind ||
              plan.target !== target.oid || plan.reference !== target.reference || !plan.token ||
              plan.mainline !== target.mainline || !!plan.rewrite !== !!target.rewrite ||
              ((target.kind === "cherryPick" || target.kind === "revert") &&
                (plan.relation !== "single" || plan.commits.length !== 1 || plan.commits[0]?.oid !== target.oid))) {
            result = { ok: false, error: "stale" };
          }
        }
        const original = request.original ?? (result.ok && result.value.rewrite ? result.value : undefined);
        setPreview(current => current === request ? { target, original, result, pending: false } : current);
      }
      const args = [scope, version, target.kind, target.oid, target.reference] as const;
      const pending = target.mainline ? git.planIntegration(...args, undefined, target.mainline)
        : target.rewrite ? git.planIntegration(...args, target.rewrite) : git.planIntegration(...args);
      void pending.then(accept, () => accept({ ok: false, error: "unavailable" }));
    },
  };
}

function consequence(plan: GitIntegrationPlan) {
  if (plan.kind === "cherryPick") return "Apply the selected change as a new commit on this branch.";
  if (plan.kind === "revert") return "Create a new commit that reverses this change. Existing commits stay in history.";
  if (plan.relation === "current") return "Already up to date.";
  if (plan.relation === "fastForward") return "Fast-forward · No commits will be rewritten.";
  return plan.kind === "merge" ? "Create a merge commit." : "Replay these commits with new IDs.";
}

export function IntegrationPreview({ preview, busy, close, start, replan, edit, copy }: {
  copy?(): void;
  edit(request: GitRewriteRequest): void;
  preview: Preview;
  busy: boolean;
  close(): void;
  replan(target: PlanTarget): void;
  start(plan: GitIntegrationPlan, click: MouseEvent): void;
}) {
  const { target, result, original, pending } = preview;
  const plan = result?.ok ? result.value : undefined;
  const single = target.kind === "cherryPick" || target.kind === "revert";
  const name = single ? target.kind === "cherryPick" ? "Cherry-pick" : "Revert"
    : target.rewrite?.kind === "acknowledge" ? "Clear interrupted rebase"
    : target.rewrite?.kind === "resume" ? target.rewrite.abort ? "Abort rebase" : "Continue rebase"
    : target.rewrite ? "Start interactive rebase" : target.ffOnly ? "Fast-forward" : target.kind === "merge" ? "Merge" : "Rebase";
  const refused = target.ffOnly && plan?.relation !== "fastForward";
  const ref = target.reference?.replace(/^refs\/(heads|remotes)\//, "");
  const source = <bdi title={target.oid}>{ref && gitName(ref) + " "}{target.oid.slice(0, 10)}</bdi>;
  const branch = plan && <bdi title={plan.head}>{gitName(plan.branch)} {plan.head.slice(0, 10)}</bdi>;
  return (
    <section className="kdg-integration" aria-label={name + " preview"}>
      <header>
        <strong>{single ? <>{name} {source} on {branch ?? "current branch"}</>
          : target.rewrite?.kind === "acknowledge" ? <>Review recovery · {branch ?? source}</>
          : target.rewrite ? <>Interactive rebase after {source} · {branch ?? "current branch"}</>
          : target.kind === "merge" ? <>{name} {source} into {branch ?? "current branch"}</>
          : <>Rebase {branch ?? "current branch"} onto {source}</>}</strong>
        <Button size="sm" onClick={close}>Cancel</Button>
        {original && !plan && !pending &&
          <Button size="sm" disabled={busy} onClick={() => replan(target)}>Review plan</Button>}
        {plan && !refused && (plan.rewrite ? !plan.rewrite.needsMessage : plan.relation !== "current") &&
          <button type="button" className="kd-btn kd-btn--sm kd-btn--primary" disabled={busy}
            data-git-plan={plan.token} onClick={event => start(plan, event.nativeEvent)}>{name}</button>}
      </header>
      {single && target.parents && target.parents.length > 1 && (
        <div>
          <span>Mainline parent · compare the merge against</span>
          <Dropdown ariaLabel="Mainline parent" className="kdg-mainline" size="sm" disabled={busy}
            value={target.mainline ?? ""}
            options={[{ value: "", label: "Choose a parent", disabled: true },
              ...target.parents.map((oid, i) => ({ value: oid, label: <span title={oid}>{i + 1} · {oid.slice(0, 12)}</span> }))]}
            onChange={mainline => { if (mainline !== target.mainline) replan({ ...target, mainline }); }} />
        </div>
      )}
      {single && plan?.mainline &&
        <span>Selected base <bdi title={plan.mainline}>{plan.mainline}</bdi></span>}
      {single && result && !result.ok && result.error === "operationDirty" && copy && (
        <div>
          <p>Keep your local edits here. Create a separate worktree from the current HEAD on a new branch,
            open it and choose {name} there.</p>
          <Button size="sm" disabled={busy} onClick={copy}>Create separate worktree…</Button>
        </div>
      )}
      {plan?.rewrite?.needsMessage && <span role="alert">
        {plan.rewrite.resume
          ? "Enter a non-empty message for this group, then review the plan again."
          : "Each commit needs a message. Change the message, combine the commit or drop it, then review the plan again."}
      </span>}
      {pending && <span role="status">Checking history…</span>}
      {result && !result.ok && <span role="alert">{target.rewrite && result.error === "commitMessage"
        ? "Each resulting commit needs a non-empty message of up to 64 KiB without NUL characters."
        : reasons[result.error]}</span>}
      {plan?.rewrite?.acknowledge && <p>
        Clear the local reminder and checkpoint for this interrupted rebase. Files, the index and branch history
        stay unchanged. The outcome of the rebase remains unknown.
      </p>}
      {original && target.rewrite && target.rewrite.kind !== "acknowledge" && <div className="kdg-rewrite">
        <RewriteEditor original={original} request={target.rewrite} edit={edit} />
        {plan?.rewrite && <>
          {plan.published && !plan.rewrite.resume?.abort &&
            <strong role="alert">{publicationWarning}</strong>}
          <RewriteResult plan={plan.rewrite} />
        </>}
      </div>}
      {plan && !plan.rewrite && <>
        {refused && plan.relation === "diverged"
          ? <div>
            <p role="alert">Branches have diverged. Fast-forward only cannot update this branch.</p>
            <Button size="sm" disabled={busy} onClick={() => replan({ ...target, ffOnly: false })}>Review merge</Button>
            <Button size="sm" disabled={busy} onClick={() => replan({ ...target, ffOnly: false, kind: "rebase" })}>Review rebase</Button>
          </div>
          : <span role="status">{consequence(plan)}</span>}
        {plan.published && <strong role="alert">{publicationWarning}</strong>}
        {plan.commits.length > 0 && <ol aria-label="Commits in plan" tabIndex={0}>
          {plan.commits.map(commit => <li key={commit.oid} title={commit.oid}>
            <code>{commit.oid.slice(0, 10)}</code> <bdi>{commit.subject}</bdi>
          </li>)}
        </ol>}
      </>}
    </section>
  );
}

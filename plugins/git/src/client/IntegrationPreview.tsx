import type { GitIntegrationPlan, GitOperations, GitResult, GitSnapshot } from "@keepdeck/plugin-api";
import { Button } from "@keepdeck/ui-kit";
import { useLayoutEffect, useState } from "react";
import type { PlanTarget } from "./objectMenu";
import { reasons } from "./GitActivity";
import { gitName } from "./names";
import "./integrationPreview.css";

interface Preview {
  target: PlanTarget;
  result?: GitResult<GitIntegrationPlan>;
}

export function useIntegration(git: GitOperations, snapshot: GitSnapshot | undefined, interactive: boolean, place: string) {
  const [preview, setPreview] = useState<Preview>();
  const graph = snapshot?.repository?.graphVersion;
  useLayoutEffect(() => setPreview(undefined), [interactive, place, snapshot?.scope, snapshot?.version, graph]);
  return {
    preview,
    close: () => setPreview(undefined),
    open(target: PlanTarget) {
      if (!snapshot || !interactive) return;
      const { scope, version, head } = snapshot;
      const request = { target };
      setPreview(request);
      function accept(result: GitResult<GitIntegrationPlan>) {
        if (result.ok) {
          const plan = result.value;
          if (plan.scope !== scope || plan.version !== version || plan.kind !== target.kind ||
              plan.target !== target.oid || plan.reference !== target.reference || head.kind !== "branch" ||
              plan.branch !== head.branch || plan.head !== head.oid || !plan.token) {
            result = { ok: false, error: "stale" };
          }
        }
        setPreview(current => current === request ? { target, result } : current);
      }
      void git.planIntegration(snapshot.scope, snapshot.version, target.kind, target.oid, target.reference)
        .then(accept, () => accept({ ok: false, error: "unavailable" }));
    },
  };
}

function consequence(plan: GitIntegrationPlan) {
  if (plan.relation === "current") return "Already up to date.";
  if (plan.relation === "fastForward") return "Fast-forward · No commits will be rewritten.";
  return plan.kind === "merge" ? "Create a merge commit." : "Replay these commits with new IDs.";
}

export function IntegrationPreview({ preview, busy, close, start, replan }: {
  preview: Preview;
  busy: boolean;
  close(): void;
  replan(target: PlanTarget): void;
  start(plan: GitIntegrationPlan, click: MouseEvent): void;
}) {
  const { target, result } = preview;
  const plan = result?.ok ? result.value : undefined;
  const name = target.ffOnly ? "Fast-forward" : target.kind === "merge" ? "Merge" : "Rebase";
  const refused = target.ffOnly && plan?.relation !== "fastForward";
  const ref = target.reference?.replace(/^refs\/(heads|remotes)\//, "");
  const source = <bdi title={target.oid}>{ref && gitName(ref) + " "}{target.oid.slice(0, 10)}</bdi>;
  const branch = plan && <bdi title={plan.head}>{gitName(plan.branch)} {plan.head.slice(0, 10)}</bdi>;
  return (
    <section className="kdg-integration" aria-label={name + " preview"}>
      <header>
        <strong>{target.kind === "merge" ? <>{name} {source} into {branch ?? "current branch"}</>
          : <>Rebase {branch ?? "current branch"} onto {source}</>}</strong>
        <Button size="sm" onClick={close}>Cancel</Button>
        {plan && !refused && plan.relation !== "current" &&
          <button type="button" className="kd-btn kd-btn--sm kd-btn--primary" disabled={busy}
            data-git-plan={plan.token} onClick={event => start(plan, event.nativeEvent)}>{name}</button>}
      </header>
      {!result ? <span role="status">Checking history…</span>
        : !result.ok && <span role="alert">{reasons[result.error]}</span>}
      {plan && <>
        {refused && plan.relation === "diverged"
          ? <div>
            <p role="alert">Branches have diverged. Fast-forward only cannot update this branch.</p>
            <Button size="sm" disabled={busy} onClick={() => replan({ ...target, ffOnly: false })}>Review merge</Button>
            <Button size="sm" disabled={busy} onClick={() => replan({ ...target, ffOnly: false, kind: "rebase" })}>Review rebase</Button>
          </div>
          : <span role="status">{consequence(plan)}</span>}
        {plan.published && <strong role="alert">At least one commit is on a remote-tracking branch.
          Rebasing rewrites shared history.</strong>}
        {plan.commits.length > 0 && <ol aria-label="Commits in plan" tabIndex={0}>
          {plan.commits.map(commit => <li key={commit.oid} title={commit.oid}>
            <code>{commit.oid.slice(0, 10)}</code> <bdi>{commit.subject}</bdi>
          </li>)}
        </ol>}
      </>}
    </section>
  );
}

import type { GitIntegrationPlan, GitRewritePlan, GitRewriteRequest, GitRewriteStep } from "@keepdeck/plugin-api";
import { Button } from "@keepdeck/ui-kit";

interface Editor {
  original: GitIntegrationPlan;
  request: GitRewriteRequest;
  edit(request: GitRewriteRequest): void;
}

export function RewriteEditor({ original, request, edit }: Editor) {
  const initial = original.rewrite;
  if (!initial || request.kind === "acknowledge") return null;
  if (request.kind === "resume") {
    const group = initial.groups[(initial.resume?.group ?? 1) - 1];
    if (request.abort || !group) return null;
    return <label>Message for the current group
      <textarea rows={3} value={request.message ?? group.message}
        onChange={event => edit({ ...request, message: event.target.value })} />
    </label>;
  }
  const steps = request.steps ?? initial.steps;
  const rows = new Map(original.commits.map((row, i) => [row.oid, {
    subject: row.subject, message: initial.groups[i]?.message,
  }]));
  function replace(index: number, patch: Partial<GitRewriteStep>) {
    edit({ kind: "plan", steps: steps.map((step, i) => i === index ? { ...step, ...patch } : step) });
  }
  function move(index: number, direction: number) {
    const next = steps.slice();
    const [item] = next.splice(index, 1);
    if (!item) return;
    next.splice(index + direction, 0, item);
    edit({ kind: "plan", steps: next });
  }
  return <>
    <details>
      <summary>Original order · {original.commits.length} commits</summary>
      <ol aria-label="Original order">
        {original.commits.map((row, i) => <li key={row.oid}>{i + 1}. <code>{row.oid.slice(0, 10)}</code> <bdi>{row.subject}</bdi></li>)}
      </ol>
    </details>
    <p>Move commits into replay order. Squash combines messages. Fixup keeps the previous message.
      Edit pauses before committing the group so you can stage changes.</p>
    <ol aria-label="Replay order">
      {steps.map((step, i) => {
        const row = rows.get(step.oid);
        const short = step.oid.slice(0, 10);
        return <li key={step.oid}>
          <div className="kdg-rewrite-row">
            <span>{i + 1}.</span>
            <select aria-label={"Action for " + short} value={step.action} onChange={event => {
              const action = event.target.value;
              if (action === "pick" || action === "edit" || action === "fixup" || action === "squash" || action === "drop") {
                const keep = (step.action === "pick" || step.action === "edit") && (action === "pick" || action === "edit");
                replace(i, { action, message: keep ? step.message : null });
              }
            }}>
              <option value="pick">Pick</option>
              <option value="edit">Edit</option>
              <option value="squash">Squash</option>
              <option value="fixup">Fixup</option>
              <option value="drop">Drop</option>
            </select>
            <code title={step.oid}>{short}</code>
            <bdi>{row?.subject}</bdi>
            <Button size="sm" label={"Move " + short + " up"} disabled={!i} onClick={() => move(i, -1)}>↑</Button>
            <Button size="sm" label={"Move " + short + " down"} disabled={i === steps.length - 1} onClick={() => move(i, 1)}>↓</Button>
          </div>
          {step.action !== "fixup" && step.action !== "drop" &&
            <details>
              <summary>{step.action === "squash" ? "Replace combined message" : "Change message"}</summary>
              <textarea rows={3} aria-label={"Message for " + short}
                placeholder={step.action === "squash" ? "Use the combined messages" : undefined}
                value={step.message ?? (step.action === "squash" ? "" : row?.message ?? "")}
                onChange={event => replace(i, { message: event.target.value })} />
              <Button size="sm" disabled={step.message === null} onClick={() => replace(i, { message: null })}>Reset message</Button>
            </details>}
        </li>;
      })}
    </ol>
  </>;
}

export function RewriteResult({ plan }: { plan: GitRewritePlan }) {
  const removed = plan.steps.filter(step => step.action === "drop");
  if (plan.resume?.abort) return <strong role="alert">Discard the paused replay and restore the original branch and files.</strong>;
  return <div>
    <strong>Resulting commits · {plan.groups.length}</strong>
    <ol aria-label="Resulting commits">
      {plan.groups.map((group, i) => <li key={group.members[0]}>
        {i + 1}. <code>{group.members.map(oid => oid.slice(0, 10)).join(" + ")}</code>
        <div className="kdg-rewrite-message" dir="auto">{group.message}</div>
      </li>)}
    </ol>
    {!!removed.length && <strong role="alert">Dropped commits · {removed.map(step => step.oid.slice(0, 10)).join(", ")}</strong>}
  </div>;
}

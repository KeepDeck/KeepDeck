import type { GitFetchPlan, GitOperations, GitRemote, GitResult, GitSnapshot, GitSyncStrategy } from "@keepdeck/plugin-api";
import { Button, Segmented } from "@keepdeck/ui-kit";
import { useLayoutEffect, useState } from "react";
import { ContactForm } from "./ContactForm";
import { reasons } from "./GitActivity";
import { gitName } from "./names";
import type { PlanTarget } from "./objectMenu";
import type { Session } from "./session";
import { prefix, resolveTracking } from "./tracking";

// The server may hide or delete an upstream without changing any local ref.
// Only its exact advertised tip, observed again after publication, can be integrated.
export function PullForm({ session, git, snapshot, branch, upstream, strategy, busy, leaving, close, track, review }: {
  strategy: GitSyncStrategy;
  session: Session;
  git: GitOperations;
  snapshot: GitSnapshot;
  branch: string;
  upstream: string | null;
  busy: boolean;
  leaving: boolean;
  close(): void;
  track(): void;
  review(target: PlanTarget): void;
}) {
  const [list, setList] = useState<GitResult<GitRemote[]>>();
  const [tip, setTip] = useState<string>();
  const [failure, setFailure] = useState<string>();
  const [writing, setWriting] = useState(false);
  const { scope } = snapshot;
  useLayoutEffect(() => {
    if (!upstream || leaving) return;
    let active = true;
    void session.remotes(scope, () => active).then(result => { if (active) setList(result); });
    return () => { active = false; };
  }, [scope, session, leaving, upstream]);

  const source = upstream && list?.ok ? resolveTracking(upstream, list.value) : undefined;
  const remote = source && list?.ok && list.value.find(r => r.name === source.remote);
  const disabled = busy || leaving || writing;
  async function apply(plan: GitFetchPlan, click: MouseEvent) {
    if (disabled || !plan.tip || !plan.changes.length) return;
    setWriting(true);
    const result = await session.startPlan(snapshot, { ...plan, kind: "fetch" }, click);
    setWriting(false);
    if (result?.ok && result.value === "completed") setTip(plan.tip);
    else setFailure(!result ? reasons.stale : !result.ok ? reasons[result.error]
      : "Fetch not confirmed. Check the tracking branch before retrying.");
  }

  const strategyControl = <PullStrategy value={strategy} disabled={disabled}
    change={pull => session.chooseSync(snapshot, { pull })} />;
  const heading = <p>Update <bdi>{gitName(branch)}</bdi> from <bdi>{gitName(upstream?.slice(prefix.length) ?? "")}</bdi></p>;
  if (remote && source && !writing && !tip && !failure) {
    return <ContactForm git={git} snapshot={snapshot} remote={remote} busy={busy} leaving={leaving} close={close}
      fetch={{ prune: false, start: apply, pull: source.merge, unchanged: setTip }}>
      {heading}
      {strategyControl}
    </ContactForm>;
  }
  const matches = snapshot.repository?.refs.some(r => r.name === upstream && !r.symbolic && r.oid === tip);
  return <section className="kdg-plan-form" aria-label="Pull">
    <header><strong>Pull</strong><Button size="sm" onClick={close}>Close</Button></header>
    {writing ? <p role="status">Updating tracking branches…</p>
      : failure ? <p role="alert">{failure}</p>
      : upstream && !list ? <p role="status">Reading remotes…</p>
      : list && !list.ok ? <p role="alert">{reasons[list.error]}</p>
      : !source || !upstream ? <>
        <p>Set a remote upstream for <bdi>{gitName(branch)}</bdi> before pulling.</p>
        <Button size="sm" onClick={track} disabled={disabled}>Set upstream</Button>
      </> : tip && matches ? <>
        {heading}
        <code>{tip}</code>
        {strategyControl}
        <Button size="sm" disabled={disabled} onClick={() => review({
          kind: strategy === "rebase" ? "rebase" : "merge", ffOnly: strategy === "ffOnly", oid: tip, reference: upstream,
        })}>Compare before pull</Button>
      </> : <p role="alert">The tracking branch no longer matches the downloaded tip. Check the graph and restart Pull.</p>}
  </section>;
}

export function PullStrategy({ value, disabled, change }: {
  value: GitSyncStrategy;
  disabled: boolean;
  change(strategy: GitSyncStrategy): void;
}) {
  return <Segmented<GitSyncStrategy> size="sm" ariaLabel="Pull strategy" value={value}
    options={[{ value: "ffOnly", label: "Fast-forward only" }, { value: "merge", label: "Merge" },
      { value: "rebase", label: "Rebase" }]} disabled={disabled} onChange={change} />;
}

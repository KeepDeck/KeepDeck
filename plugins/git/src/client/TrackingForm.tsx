import type { GitOperations, GitRemote, GitRemoteAction, GitRemotePlan, GitResult, GitSnapshot } from "@keepdeck/plugin-api";
import { Button, Combobox } from "@keepdeck/ui-kit";
import { useLayoutEffect, useMemo, useState } from "react";
import { remoteLabels } from "./activity";
import { reasons } from "./GitActivity";
import { gitName } from "./names";
import { ConfirmPlan } from "./NavigationForm";
import type { TrackingTarget } from "./objectMenu";
import type { Session } from "./session";

const prefix = "refs/remotes/";

// A remote name can itself contain a slash. Never split the ref at the first slash.
function resolve(reference: string, remotes: GitRemote[]) {
  const matches = remotes.filter(r => reference.startsWith(prefix + r.name + "/"));
  if (matches.length !== 1 || !matches[0].url) return;
  const remote = matches[0].name;
  return { remote, merge: "refs/heads/" + reference.slice(prefix.length + remote.length + 1) };
}

function matches(target: TrackingTarget, action: GitRemoteAction, plan: GitRemotePlan, snapshot: GitSnapshot) {
  const actual = plan.action;
  const info = plan.tracking;
  if (!info || plan.scope !== snapshot.scope || plan.version !== snapshot.version || actual.kind !== action.kind) return false;
  const refs = snapshot.repository?.refs ?? [];
  if ("branch" in target && (!("branch" in actual) || actual.branch !== target.branch ||
    info.localOid !== refs.find(r => r.name === "refs/heads/" + target.branch)?.oid ||
    (info.before?.reference ?? null) !== target.upstream)) return false;
  if (action.kind === "unsetUpstream") return info.after === null;
  if (!("merge" in action) || !("merge" in actual) || action.remote !== actual.remote || action.merge !== actual.merge) return false;
  const tip = action.kind === "setUpstream" ? info.after : info.before;
  const reference = prefix + action.remote + "/" + action.merge.slice("refs/heads/".length);
  return tip?.reference === reference && tip.oid === refs.find(r => r.name === reference)?.oid;
}

export function TrackingForm({ target, git, session, snapshot, busy, leaving, close, start, revision }: {
  target: TrackingTarget;
  git: Pick<GitOperations, "planRemote">;
  session: Session;
  snapshot: GitSnapshot;
  busy: boolean;
  leaving: boolean;
  close(): void;
  start(plan: GitRemotePlan, event: MouseEvent): void;
  revision: number;
}) {
  const [list, setList] = useState<GitResult<GitRemote[]>>();
  const [choice, setChoice] = useState("");
  const [review, setReview] = useState<GitRemoteAction>();
  const [result, setResult] = useState<GitResult<GitRemotePlan>>();
  const { scope, version } = snapshot;
  const options = useMemo(() => {
    const names = new Map<string, string>();
    for (const ref of snapshot.repository?.refs ?? []) {
      if (typeof ref.name === "string" && ref.name.startsWith(prefix) && !ref.symbolic && ref.commit === ref.oid) {
        names.set(gitName(ref.name.slice(prefix.length)), ref.name);
      }
    }
    return names;
  }, [snapshot.repository]);
  const { kind } = target;
  useLayoutEffect(() => {
    if (leaving || kind === "unsetUpstream") return;
    let active = true;
    setList(undefined);
    setReview(undefined);
    void session.remotes(scope, () => active).then(value => { if (active) setList(value); });
    return () => { active = false; };
  }, [session, scope, kind, leaving, revision]);
  useLayoutEffect(() => {
    setResult(undefined);
    if (!review || leaving) return;
    const action = review;
    let active = true;
    function receive(response: GitResult<GitRemotePlan>) {
      if (!active) return;
      setResult(response.ok && !matches(target, action, response.value, snapshot)
        ? { ok: false, error: "stale" } : response);
    }
    void git.planRemote(scope, version, action).then(receive, () => receive({ ok: false, error: "unavailable" }));
    return () => { active = false; };
  }, [review, target, git, snapshot, scope, version, leaving, revision]);

  const reference = kind === "forgetTracking" ? target.reference : options.get(choice);
  const remote = reference && list?.ok ? resolve(reference, list.value) : undefined;
  function action(): GitRemoteAction | undefined {
    if (kind === "unsetUpstream") return { kind, branch: target.branch };
    if (!remote) return;
    if (kind === "forgetTracking") return { kind, ...remote };
    if (reference !== target.upstream) return { kind, branch: target.branch, ...remote };
  }
  const next = action();
  const label = remoteLabels[kind];
  const plan = result?.ok ? result.value : undefined;
  return <section className="kdg-plan-form" aria-label={label}>
    <header><strong>{label}</strong><Button size="sm" onClick={close}>Cancel</Button></header>
    {kind === "forgetTracking" ? <>
      <bdi>{gitName(target.reference)}</bdi>
      <p>Delete only this local reference. The server branch stays intact. Fetch may restore it.</p>
    </> : <>
      <bdi>{gitName(target.branch)}</bdi>
      <p>Current upstream · <bdi>{target.upstream ? gitName(target.upstream.slice(prefix.length)) : "None"}</bdi></p>
      {kind === "setUpstream" ? options.size
        ? <Combobox ariaLabel="Track remote branch" placeholder="Find remote branch" options={[...options.keys()]}
            value={choice} onChange={v => { setChoice(v); setReview(undefined); setResult(undefined); }} />
        : <p>Fetch a remote branch first.</p>
        : <p>Stop tracking this branch. Both branches and all their commits stay intact.</p>}
    </>}
    {list && !list.ok && <p role="alert">{reasons[list.error]}</p>}
    {reference && list?.ok && !remote && <p role="alert">{reasons.remoteUnsupported}</p>}
    {!review && <Button size="sm" disabled={busy || leaving || !next} onClick={() => setReview(next)}>Review</Button>}
    {review && !result && <p role="status">Checking tracking settings…</p>}
    {result && !result.ok && <p role="alert">{reasons[result.error]}</p>}
    {plan && review && <>
      {plan.tracking?.localOid && <code>{plan.tracking.localOid}</code>}
      {[plan.tracking?.before, plan.tracking?.after].map((tip, index) => tip &&
        <div className="kdg-plan-source kd-selectable" key={index}>
          <span>{index ? "New upstream" : "Current reference"}</span>
          <bdi>{gitName(tip.reference)}</bdi><code>{tip.oid ?? "Gone"}</code>
        </div>)}
      {plan.branches.length > 0 && <p>Upstream will show as gone for {plan.branches.map(gitName).join(", ")}.</p>}
      <ConfirmPlan key={plan.token} plan={plan} start={start} label={label} disabled={busy || leaving} />
    </>}
  </section>;
}

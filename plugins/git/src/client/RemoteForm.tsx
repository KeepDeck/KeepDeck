import type { GitOperations, GitRemoteAction, GitRemotePlan, GitResult, GitSnapshot } from "@keepdeck/plugin-api";
import { Button, noAutoCorrect } from "@keepdeck/ui-kit";
import { useLayoutEffect, useRef, useState } from "react";
import { remoteLabels } from "./activity";
import { reasons } from "./GitActivity";
import { gitName } from "./names";
import { ConfirmPlan } from "./NavigationForm";
import type { RemoteTarget } from "./objectMenu";

function sameAction(a: GitRemoteAction, b: GitRemoteAction) {
  if (!("name" in a) || !("name" in b) || a.kind !== b.kind || a.name !== b.name) return false;
  if ("url" in a) return "url" in b && a.url === b.url && a.push === b.push;
  return a.kind !== "rename" || (b.kind === "rename" && a.newName === b.newName);
}

function Effects({ plan }: { plan: GitRemotePlan }) {
  const { action, branches, refs, oldUrl, oldPush } = plan;
  const clears = action.kind === "remove" || (action.kind === "setUrl" && action.url !== oldUrl);
  return <>
    {oldUrl !== null && <div className="kdg-plan-source">
      <span>Current fetch URL</span><bdi>{gitName(oldUrl)}</bdi>
      <span>Current push URL</span><bdi>{gitName(oldPush ?? oldUrl)}</bdi>
    </div>}
    <p role="status">
      {action.kind === "add" && <>Add <bdi>{gitName(action.name)}</bdi> locally. No fetch will run.</>}
      {action.kind === "rename" && <>Rename <bdi>{gitName(action.name)}</bdi> to <bdi>{gitName(action.newName)}</bdi> and update references and tracking settings.</>}
      {action.kind === "remove" && "Remove only the local remote. The repository on the server will be kept. "}
      {clears && "Clear the old remote-tracking references, branch tracking and push settings."}
      {action.kind === "setUrl" && !clears && "Only the push URL changes. Keep tracking references and settings."}
    </p>
    {"url" in action && <div className="kdg-plan-source">
      <span>New fetch URL</span><bdi>{gitName(action.url)}</bdi>
      <span>New push URL</span><bdi>{gitName(action.push ?? action.url)}</bdi>
    </div>}
    {action.kind === "setUrl" && (action.push ?? action.url) !== (oldPush ?? oldUrl) &&
      <p>Branches without explicit remote settings may also push to <bdi>{gitName(action.name)}</bdi> by default, even if they aren’t listed.</p>}
    {branches.length > 0 && <details open>
      <summary>Local branches ({branches.length})</summary>
      <div className="kdg-remote-list kd-selectable">{branches.map(gitName).join("\n")}</div>
    </details>}
    {refs.length > 0 && <details open>
      <summary>Tracking references ({refs.length})</summary>
      <div className="kdg-remote-list kd-selectable">{refs.map(gitName).join("\n")}</div>
    </details>}
  </>;
}

export function RemoteForm({ git, snapshot, target, busy, leaving, close, start, revision }: {
  git: Pick<GitOperations, "planRemote">;
  snapshot: GitSnapshot;
  target: RemoteTarget;
  busy: boolean;
  leaving: boolean;
  close(): void;
  start(plan: GitRemotePlan, click: MouseEvent): void;
  revision: number;
}) {
  const { scope, version } = snapshot;
  const { kind } = target;
  const source = kind === "add" ? undefined : target.remote;
  const [name, setName] = useState(source?.name ?? "");
  const [url, setUrl] = useState(source?.url ?? "");
  const [push, setPush] = useState(source?.push ?? "");
  const [review, setReview] = useState<GitRemoteAction | undefined>(
    kind === "remove" ? { kind, name: target.remote.name } : undefined,
  );
  const [result, setResult] = useState<GitResult<GitRemotePlan>>();
  const form = useRef<HTMLElement>(null);
  useLayoutEffect(() => {
    const field = form.current?.querySelector("input");
    (field ?? form.current?.querySelector("button"))?.focus({ preventScroll: true });
    field?.select();
  }, []);
  useLayoutEffect(() => {
    setResult(undefined);
    if (!review || leaving) return;
    let active = true;
    const action = review;
    function accept(value: GitResult<GitRemotePlan>) {
      if (!active) return;
      if (value.ok) {
        const plan = value.value;
        if (scope !== plan.scope || version !== plan.version || !sameAction(plan.action, action)
          || plan.oldUrl !== (source?.url ?? null) || plan.oldPush !== (source?.push ?? null)) {
          setResult({ ok: false, error: "stale" });
          return;
        }
      }
      setResult(value);
    }
    void git.planRemote(scope, version, action).then(accept, () => accept({ ok: false, error: "unavailable" }));
    return () => { active = false; };
  }, [git, scope, version, source, leaving, review, revision]);
  const label = remoteLabels[kind];
  const changed = kind === "add" || (kind === "rename" ? name !== source?.name : url !== source?.url || (push || null) !== source?.push);
  const addresses = kind === "add" || kind === "setUrl";
  const canReview = !busy && changed && !!name && (!addresses || !!url);
  function check() {
    if (!canReview || review) return;
    if (kind === "rename") setReview({ kind, name: target.remote.name, newName: name });
    if (kind === "add" || kind === "setUrl") setReview({ kind, name, url, push: push || null });
  }
  return (
    <section ref={form} className="kdg-plan-form kdg-remote-form" aria-label={label}
      onChange={() => { setReview(undefined); setResult(undefined); }}
      onKeyDown={event => {
        if (event.key === "Enter" && !event.nativeEvent.isComposing &&
          event.currentTarget.ownerDocument.activeElement?.tagName === "INPUT") check();
      }}>
      <header><strong>{label}</strong><Button size="sm" onClick={close}>Cancel</Button></header>
      {source && <strong><bdi>{gitName(source.name)}</bdi></strong>}
      {(kind === "add" || kind === "rename") && <label>{kind === "add" ? "Remote name" : "New remote name"}
        <input {...noAutoCorrect} value={name} onChange={event => setName(event.currentTarget.value)} />
      </label>}
      {addresses && <>
        <p>Use an HTTPS or SSH address without passwords or tokens.</p>
        <label>Fetch URL
          <input {...noAutoCorrect} value={url} onChange={event => {
            setUrl(event.currentTarget.value);
            if (source && push === source.push) setPush("");
          }} />
        </label>
        <label>Push URL (optional)
          <input {...noAutoCorrect} placeholder="Use fetch URL" value={push} onChange={event => setPush(event.currentTarget.value)} />
        </label>
      </>}
      {!review && <Button size="sm" disabled={!canReview} onClick={check}>Review</Button>}
      {review && !result && <p role="status">Checking local remote settings…</p>}
      {result && !result.ok && <p role="alert">{reasons[result.error]}</p>}
      {result?.ok && <>
        <Effects plan={result.value} />
        <ConfirmPlan plan={result.value} disabled={busy || leaving} label={label} start={start} />
      </>}
    </section>
  );
}

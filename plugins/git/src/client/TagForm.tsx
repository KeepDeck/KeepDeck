import type { GitOperations, GitResult, GitSnapshot, GitTag, GitTagAction, GitTagPlan } from "@keepdeck/plugin-api";
import { Button, noAutoCorrect, Segmented } from "@keepdeck/ui-kit";
import { useLayoutEffect, useRef, useState } from "react";
import { reasons } from "./GitActivity";
import { gitName } from "./names";
import { ConfirmPlan } from "./NavigationForm";
import type { TagTarget } from "./objectMenu";

function detailsMatch(target: TagTarget, tag: GitTag) {
  return target.kind !== "create" && target.name === tag.name && target.oid === tag.oid && target.commit === tag.commit;
}

function Details({ tag }: { tag: GitTag }) {
  return <div className="kdg-plan-source kd-selectable">
    <span>{tag.message === null ? "Lightweight tag" : "Annotated tag"}</span>
    <bdi>{gitName(tag.name)}</bdi>
    <code>{tag.oid}</code>
    {tag.message !== null && <p className="kdg-tag-message" dir="auto">{tag.message}</p>}
  </div>;
}

export function TagForm({ git, snapshot, target, reviewKey, busy, leaving, close, start }: {
  git: Pick<GitOperations, "tag" | "planTag">;
  snapshot: GitSnapshot;
  target: TagTarget;
  reviewKey: string;
  busy: boolean;
  leaving: boolean;
  close(): void;
  start(plan: GitTagPlan, event: MouseEvent): void;
}) {
  const { scope, version } = snapshot;
  const [name, setName] = useState("");
  const [message, setMessage] = useState("");
  const [annotated, annotate] = useState(false);
  const [preview, review] = useState<{ key: string; action: GitTagAction } | undefined>(() => target.kind === "delete"
    ? { key: reviewKey, action: { kind: "delete", name: target.name, oid: target.oid } } : undefined);
  const request = preview?.key === reviewKey ? preview.action : undefined;
  useLayoutEffect(() => {
    if (preview && !request) review(undefined);
  }, [preview, request]);
  const [result, setResult] = useState<GitResult<GitTagPlan>>();
  const [details, setDetails] = useState<GitResult<GitTag>>();
  const input = useRef<HTMLInputElement>(null);
  useLayoutEffect(() => { input.current?.focus({ preventScroll: true }); }, []);
  useLayoutEffect(() => {
    setResult(undefined);
    setDetails(undefined);
    if (leaving) return;
    let active = true;
    if (target.kind === "show") {
      void git.tag(scope, version, target.name).then(response => {
        if (active) setDetails(response.ok && !detailsMatch(target, response.value)
          ? { ok: false, error: "stale" } : response);
      }, () => { if (active) setDetails({ ok: false, error: "unavailable" }); });
    } else if (request) {
      void git.planTag(scope, version, request).then(response => {
        if (!active) return;
        if (response.ok) {
          const { value: plan } = response;
          const matches = request.kind === "delete" ? plan.deleting && detailsMatch(target, plan.tag)
            : !plan.deleting && plan.tag.name === request.name && plan.tag.commit === request.commit &&
              plan.tag.message === request.message;
          if (!matches || plan.version !== version || plan.scope !== scope) {
            setResult({ ok: false, error: "stale" });
            return;
          }
        }
        setResult(response);
      }, () => { if (active) setResult({ ok: false, error: "unavailable" }); });
    }
    return () => { active = false; };
  }, [scope, version, git, target, request, leaving]);
  const label = target.kind === "create" ? "Create tag" : target.kind === "delete" ? "Delete local tag" : "Tag details";
  const canReview = !busy && !leaving && !!name && (!annotated || !!message.trim());
  function edit() { setResult(undefined); review(undefined); }
  return <section className="kdg-plan-form kdg-tag-form" aria-label={label}>
    <header><strong>{label}</strong><Button size="sm" onClick={close}>{target.kind === "show" ? "Close" : "Cancel"}</Button></header>
    <div className="kdg-plan-source kd-selectable"><span>Target commit</span><code>{target.commit}</code></div>
    {target.kind === "create" && <>
      <label>Tag name<input {...noAutoCorrect} ref={input} value={name}
        onChange={event => { edit(); setName(event.currentTarget.value); }} /></label>
      <Segmented size="sm" ariaLabel="Tag type" value={annotated ? "annotated" : "lightweight"}
        options={[{ value: "lightweight", label: "Lightweight" }, { value: "annotated", label: "Annotated" }]}
        onChange={value => { edit(); annotate(value === "annotated"); }} />
      {annotated && <label>Tag message<textarea rows={4} value={message}
        onChange={event => { edit(); setMessage(event.currentTarget.value); }} /></label>}
      {!request && <Button size="sm" disabled={!canReview}
        onClick={() => review({ key: reviewKey, action: { kind: "create", name, commit: target.commit, message: annotated ? message : null } })}>Review</Button>}
    </>}
    {target.kind === "delete" && <p>Remove only this local tag. The commit and remote tags stay intact.</p>}
    {target.kind === "show" && !details && <p role="status">Reading tag…</p>}
    {details && (details.ok ? <Details tag={details.value} /> : <p role="alert">{reasons[details.error]}</p>)}
    {request && !result && <p role="status">Checking local tag…</p>}
    {result && !result.ok && <p role="alert">{reasons[result.error]}</p>}
    {request && result?.ok && <>
      <Details tag={result.value.tag} />
      <ConfirmPlan key={result.value.token} plan={result.value} disabled={leaving || busy} start={start} label={label} />
    </>}
  </section>;
}

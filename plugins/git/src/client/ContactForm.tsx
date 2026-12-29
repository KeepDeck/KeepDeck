import type {
  GitAccess, GitPushCheck, GitAdvertisement, GitFetchPlan, GitContactPurpose, GitPushPlan, GitContact, GitDirection, GitOperations, GitRemote, GitResult, GitSnapshot,
} from "@keepdeck/plugin-api";
import { Button, Segmented } from "@keepdeck/ui-kit";
import { type ReactNode, useLayoutEffect, useRef, useState } from "react";
import { reasons } from "./GitActivity";
import { gitName } from "./names";
import { ConfirmPlan } from "./NavigationForm";

import type { PushPurpose } from "./PushForm";

type Inspection = GitAdvertisement | GitFetchPlan | GitPushPlan | GitPushCheck;

function samePurpose(asked: GitContactPurpose, received: GitContactPurpose) {
  if (typeof asked === "string" || typeof received === "string") return asked === received;
  if ("reconcilePush" in asked) return "reconcilePush" in received && received.reconcilePush.id === asked.reconcilePush.id;
  if ("deleteBranch" in asked) return "deleteBranch" in received &&
    received.deleteBranch.reference === asked.deleteBranch.reference && received.deleteBranch.oid === asked.deleteBranch.oid;
  if ("publishTag" in asked) return "publishTag" in received &&
    received.publishTag.name === asked.publishTag.name && received.publishTag.oid === asked.publishTag.oid;
  return "deleteTag" in received && received.deleteTag.name === asked.deleteTag.name && received.deleteTag.oid === asked.deleteTag.oid;
}

function matchesPush(plan: GitPushPlan, purpose: PushPurpose) {
  if ("deleteBranch" in purpose) return plan.reference === purpose.deleteBranch.reference &&
    plan.before === purpose.deleteBranch.oid && plan.after === null;
  const publish = "publishTag" in purpose;
  const tag = publish ? purpose.publishTag : purpose.deleteTag;
  return plan.reference === "refs/tags/" + tag.name &&
    plan.before === (publish ? null : tag.oid) && plan.after === (publish ? tag.oid : null);
}

const explanation: Record<GitAccess, string> = {
  anonymous: "Connect over HTTPS without sending credentials.",
  systemCredentials: "Git can send credentials saved in your system keychain to this HTTPS address.",
  sshAgent: "Use your SSH agent to authenticate. The host key must already be trusted.",
};

export function ContactForm({ git, snapshot, remote, busy, leaving, close, fetch, upload, reconcile, children }: {
  children?: ReactNode;
  reconcile?: { reconcilePush: { id: string } };
  upload?: { label: string; purpose: PushPurpose; start(plan: GitPushPlan, click: MouseEvent): void };
  fetch?: {
    prune: boolean;
    start(plan: GitFetchPlan, click: MouseEvent): void;
    skip(reason: string): void;
  };
  git: Pick<GitOperations, "planContact" | "inspectContact" | "cancelContact">;
  snapshot: GitSnapshot;
  remote: GitRemote;
  busy: boolean;
  leaving: boolean;
  close(): void;
}) {
  const { scope, version } = snapshot;
  const { name, url, push } = remote;
  const purpose = reconcile ?? upload?.purpose ?? (!fetch ? "check" : fetch.prune ? "prune" : "fetch");
  const [direction, setDirection] = useState<GitDirection>(upload || reconcile ? "push" : "fetch");
  const [credentials, setCredentials] = useState(false);
  const destination = direction === "push" ? push ?? url : url;
  const access: GitAccess = destination?.startsWith("https://")
    ? credentials ? "systemCredentials" : "anonymous"
    : "sshAgent";
  const [attempt, setAttempt] = useState(0);
  const [review, setReview] = useState<GitResult<GitContact>>();
  const [checking, setChecking] = useState(false);
  const [result, setResult] = useState<GitResult<Inspection>>();
  const active = useRef<GitContact | null>(null);
  const form = useRef<HTMLElement>(null);

  useLayoutEffect(() => {
    form.current?.querySelector<HTMLButtonElement>('[aria-checked="true"]')?.focus({ preventScroll: true });
  }, []);
  useLayoutEffect(() => {
    if (leaving) return;
    setReview(undefined);
    setResult(undefined);
    setChecking(false);
    let current = true;
    function release(plan: GitContact) {
      void git.cancelContact(plan.scope, plan.token).catch(() => undefined);
    }
    function accept(reply: GitResult<GitContact>) {
      if (!current) {
        if (reply.ok) release(reply.value);
        return;
      }
      if (reply.ok) {
        const plan = reply.value;
        if (plan.scope !== scope || plan.version !== version || plan.name !== name ||
            !samePurpose(purpose, plan.purpose) || plan.direction !== direction || plan.access !== access || !plan.address || !plan.token) {
          release(plan);
          setReview({ ok: false, error: "stale" });
          return;
        }
        active.current = plan;
      }
      setReview(reply);
    }
    void git.planContact(scope, version, name, direction, access, purpose)
      .then(accept, () => accept({ ok: false, error: "unavailable" }));
    return () => {
      current = false;
      const request = active.current;
      active.current = null;
      if (request) release(request);
    };
  }, [git, scope, version, name, direction, access, purpose, attempt, leaving]);

  function check(plan: GitContact, click: MouseEvent) {
    if (active.current !== plan || leaving || busy) return;
    setChecking(true);
    function finish(reply: GitResult<Inspection>) {
      if (active.current !== plan) return;
      setChecking(false);
      const value = reply.ok ? reply.value : undefined;
      const download = value && "changes" in value ? value : undefined;
      const send = value && "reference" in value ? value : undefined;
      const check = value && "observation" in value ? value : undefined;
      if (!download?.changes.length && !send) active.current = null;
      if (value && (value.scope !== scope || value.version !== version || !!download !== !!fetch || !!send !== !!upload ||
          !!check !== !!reconcile || (check && check.id !== reconcile?.reconcilePush.id) ||
          (send && (!upload || send.name !== name || !send.token || send.token === plan.token || !matchesPush(send, upload.purpose))) ||
          (download && (download.name !== name || download.prune !== !!fetch?.prune ||
            !download.token || download.token === plan.token || (!download.prune && download.changes.some(c => !c.new)))))) {
        setResult({ ok: false, error: "stale" });
      } else setResult(reply);
    }
    void git.inspectContact(scope, plan.token, click)
      .then(finish, () => finish({ ok: false, error: "remoteFailed" }));
  }

  const failure = review && !review.ok ? review.error : result && !result.ok ? result.error : undefined;
  const disabled = busy || leaving || checking;
  const download = result?.ok && "changes" in result.value ? result.value : undefined;
  const send = result?.ok && "reference" in result.value ? result.value : undefined;
  const title = reconcile ? "Check previous push" : upload?.label ?? (fetch ? "Fetch" : "Check connection");
  return (
    <section ref={form} className="kdg-plan-form kdg-contact-form" aria-label={title}>
      <header><strong>{title}</strong>
        <Button size="sm" onClick={close}>{result?.ok && !fetch && !upload ? "Close" : "Cancel"}</Button>
      </header>
      {children}
      <strong><bdi>{gitName(name)}</bdi></strong>
      {!fetch && !upload && !reconcile && <Segmented<GitDirection> size="sm" ariaLabel="Destination" value={direction} disabled={disabled}
        onChange={next => { setCredentials(false); setDirection(next); }}
        options={[{ value: "fetch", label: "Fetch destination" }, { value: "push", label: "Push destination" }]} />}
      {review?.ok && <div className="kdg-plan-source kd-selectable">
        <span>Server address</span><bdi>{gitName(review.value.address)}</bdi>
      </div>}
      {access === "sshAgent" ? <strong>SSH agent</strong> :
        <Segmented<GitAccess> size="sm" ariaLabel="HTTPS access" value={access} disabled={disabled || !!download || !!send}
          onChange={next => setCredentials(next === "systemCredentials")}
          options={[{ value: "anonymous", label: "Anonymous" }, { value: "systemCredentials", label: "System credentials" }]} />}
      <p>{explanation[access]}</p>
      {!review && <p role="status">Reading local settings…</p>}
      {checking && <p role="status">{fetch ? "Downloading into temporary storage…" : "Reading branches and tags…"}</p>}
      {failure && <p role="alert">{reasons[failure]}</p>}
      {result?.ok && "observation" in result.value && <div role="status" className="kdg-plan-source kd-selectable">
        <span>{{ before: "The reference currently matches its previous value.",
          after: "The reference currently matches the requested value.",
          diverged: "The reference now points to a different object.",
          unadvertised: "The server did not advertise this reference. It may be hidden or missing.",
        }[result.value.observation]}</span>
        {result.value.observed && <code>{result.value.observed}</code>}
        <span>This check cannot tell who changed the reference.</span>
      </div>}
      {send && upload && <>
        <div className="kdg-plan-source kd-selectable">
          <span>Remote reference</span><bdi>{gitName(send.reference)}</bdi>
          <span>Current</span><code>{send.before ?? "Not advertised"}</code>
          <span>Requested</span><code>{send.after ?? "Delete"}</code>
        </div>
        <p>{"deleteBranch" in upload.purpose
          ? "Delete the branch on the server. Local branches, tracking references and upstream settings stay intact."
          : send.after ? "Publish the tag and its reachable objects." : "Delete the tag on the server. Your local tag stays intact."}</p>
        <ConfirmPlan key={send.token} plan={send} disabled={disabled} label={upload.label} start={upload.start} />
      </>}
      {download && fetch && (download.changes.length
        ? <TrackingChanges plan={download} disabled={disabled} start={fetch.start} />
        : <p role="status">Already up to date · {download.heads} remote branches</p>)}
      {result?.ok && "branches" in result.value && <p role="status">Connected. Branches {result.value.branches} · Tags {result.value.tags}.
        {" "}Write access was not checked.</p>}
      {review?.ok && !checking && !result && <>
        <p>{reconcile ? "Read the current reference at the original push address. Nothing will be sent again." : upload ? "Check this push address first. Sending changes requires a separate confirmation." : fetch
          ? "Download branches for review. Tracking refs won’t change until you apply the update."
          : "Read branch and tag names only. No files will be fetched or changes pushed."}</p>
        <ConfirmPlan plan={review.value} disabled={disabled} label={fetch ? "Download for review" : upload ? "Inspect destination" : "Check remote"} start={check} />
      </>}
      {fetch && !checking && <Button size="sm" disabled={disabled}
        onClick={() => fetch.skip(download?.changes.length === 0 ? "Up to date" : failure ? reasons[failure] : "Skipped")}>
        {download?.changes.length === 0 ? "Continue" : "Skip remote"}</Button>}
      {(failure || (result && !fetch && !upload)) && <Button size="sm" disabled={disabled}
        onClick={() => setAttempt(value => value + 1)}>Review again</Button>}
    </section>
  );
}

function TrackingChanges({ plan, disabled, start }: {
  plan: GitFetchPlan;
  disabled: boolean;
  start(plan: GitFetchPlan, click: MouseEvent): void;
}) {
  const [offset, setOffset] = useState(0);
  const removed = plan.changes.filter(c => !c.new);
  const changes = removed.length ? [...removed, ...plan.changes.filter(c => c.new)] : plan.changes;
  const limit = 50;
  return <>
    <strong>{changes.length} tracking ref changes</strong>
    {removed.length > 0 && <p role="alert">Remove {removed.length} local tracking refs. Remote branches are unaffected.</p>}
    <div className="kdg-plan-source kd-selectable">
      {changes.slice(offset, offset + limit).map(c => <div key={c.reference}>
        <bdi>{gitName(c.reference)}</bdi>
        <div><code>{!c.new ? "Remove " : !c.old ? "Create " : ""}
          {c.old?.slice(0, 10)}{c.old && c.new ? " → " : ""}{c.new?.slice(0, 10)}</code></div>
      </div>)}
    </div>
    {changes.length > limit && <div>
      <Button size="sm" disabled={!offset} onClick={() => setOffset(offset - limit)}>Previous</Button>
      <span> {offset + 1}–{Math.min(changes.length, offset + limit)} </span>
      <Button size="sm" disabled={offset + limit >= changes.length} onClick={() => setOffset(offset + limit)}>Next</Button>
    </div>}
    <p>Only local tracking refs will change. This preview expires after five minutes.</p>
    <ConfirmPlan plan={plan} disabled={disabled} label={removed.length ? "Apply and prune" : "Apply fetch"} start={start} />
  </>;
}

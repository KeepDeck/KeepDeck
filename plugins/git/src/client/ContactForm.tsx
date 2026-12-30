import type {
  GitAccess, GitPushCheck, GitAdvertisement, GitFetchPlan, GitContactPurpose, GitPushPlan, GitContact, GitDirection, GitOperations, GitRemote, GitResult, GitSnapshot,
} from "@keepdeck/plugin-api";
import { Button, Segmented } from "@keepdeck/ui-kit";
import { type ReactNode, useLayoutEffect, useMemo, useRef, useState } from "react";
import { reasons } from "./GitActivity";
import { gitName } from "./names";
import { ConfirmPlan } from "./NavigationForm";

import type { PushPurpose } from "./PushForm";

type Inspection = GitAdvertisement | GitFetchPlan | GitPushPlan | GitPushCheck;

function samePurpose(asked: GitContactPurpose, received: GitContactPurpose) {
  if (typeof asked === "string" || typeof received === "string") return asked === received;
  if ("pull" in asked) return "pull" in received && received.pull.reference === asked.pull.reference;
  if ("publishBranch" in asked) {
    const a = asked.publishBranch;
    const b = "publishBranch" in received ? received.publishBranch : undefined;
    return !!b && a.branch === b.branch && a.oid === b.oid && a.reference === b.reference
      && a.force?.token === b.force?.token && a.force?.expected === b.force?.expected;
  }
  if ("reconcilePush" in asked) return "reconcilePush" in received && received.reconcilePush.id === asked.reconcilePush.id;
  if ("deleteBranch" in asked) return "deleteBranch" in received &&
    received.deleteBranch.reference === asked.deleteBranch.reference && received.deleteBranch.oid === asked.deleteBranch.oid;
  if ("publishTag" in asked) return "publishTag" in received &&
    received.publishTag.name === asked.publishTag.name && received.publishTag.oid === asked.publishTag.oid;
  return "deleteTag" in received && received.deleteTag.name === asked.deleteTag.name && received.deleteTag.oid === asked.deleteTag.oid;
}

function matchesPush(plan: GitPushPlan, purpose: PushPurpose) {
  if ("publishBranch" in purpose) {
    const { branch, reference, oid, force } = purpose.publishBranch;
    const h = plan.history;
    if (!h || h.branch !== branch || plan.reference !== reference || plan.after !== oid) return false;
    if (force) return h.mode === "force" && plan.before === force.expected && h.lost.length === h.lostTotal;
    return h.mode === "normal" ? h.lostTotal === 0 : h.mode === "diverged" && h.lostTotal > 0 && !!plan.before;
  }
  if (plan.history) return false;
  if ("deleteBranch" in purpose) return plan.reference === purpose.deleteBranch.reference &&
    plan.before === purpose.deleteBranch.oid && plan.after === null;
  const publish = "publishTag" in purpose;
  const tag = publish ? purpose.publishTag : purpose.deleteTag;
  return plan.reference === "refs/tags/" + tag.name &&
    plan.before === (publish ? null : tag.oid) && plan.after === (publish ? tag.oid : null);
}

export const explanation: Record<GitAccess, string> = {
  anonymous: "Connect over HTTPS without sending credentials.",
  systemCredentials: "Git can send credentials saved in your system keychain to this HTTPS address.",
  sshAgent: "Use your SSH agent to authenticate. The host key must already be trusted.",
};

export function useContactStop(git: Pick<GitOperations, "cancelContact">, close: () => void) {
  const [request, setRequest] = useState<{
    scope: string; token: string; status: "sending" | "requested" | "failed";
  }>();
  async function send({ scope, token }: Pick<GitContact, "scope" | "token">) {
    setRequest({ scope, token, status: "sending" });
    try {
      await git.cancelContact(scope, token);
      setRequest({ scope, token, status: "requested" });
    } catch {
      setRequest({ scope, token, status: "failed" });
    }
  }
  function stop(active: { current: GitContact | null }) {
    const plan = active.current;
    if (!plan) return;
    active.current = null;
    void send(plan);
  }
  const notice = request && <section className="kdg-plan-form" aria-label="Stop remote operation">
    <header><strong>Approval withdrawn</strong><Button size="sm" onClick={close}>Close</Button></header>
    {request.status === "failed" ? <>
      <p role="alert">Couldn’t confirm the stop request. The remote operation may still be running.</p>
      <Button size="sm" onClick={() => void send(request)}>Retry stop request</Button>
    </> : <p role="status">{request.status === "sending" ? "Requesting cancellation…"
      : "Stop requested. The operation and cleanup may still be running."}</p>}
  </section>;
  return { stop, notice };
}

export function ConnectionForm({ name, list, ...props }: {
  name: string;
  list?: GitResult<GitRemote[]>;
  git: GitOperations;
  snapshot: GitSnapshot;
  busy: boolean;
  leaving: boolean;
  close(): void;
}) {
  const [direction, select] = useState<GitDirection>("fetch");
  const current = list?.ok ? list.value.find(item => item.name === name) : undefined;
  // A worktree notification can be unrelated. Keep a pending check mounted
  // but prevent new contact until the destination has been verified again.
  const [previous, remember] = useState(current);
  useLayoutEffect(() => { if (list) remember(current); }, [list, current]);
  const remote = list ? current : previous;
  if (remote?.url) {
    return <ContactForm key={JSON.stringify([name, remote.url, remote.push])} remote={remote}
      {...props} busy={props.busy || !list} checkDirection={{ direction, select }} />;
  }
  return <section className="kdg-plan-form" aria-label="Check connection">
    <header><strong>Check connection</strong><Button size="sm" onClick={props.close}>Close</Button></header>
    {!list ? <p role="status">Reading remotes…</p> :
      <p role="alert">{list.ok ? "This remote is no longer available." : reasons[list.error]}</p>}
  </section>;
}

export function ContactForm({ git, snapshot, remote, busy, leaving, close, fetch, upload, reconcile, children, checkDirection }: {
  children?: ReactNode;
  checkDirection?: { direction: GitDirection; select(value: GitDirection): void };
  reconcile?: { reconcilePush: { id: string } };
  upload?: { label: string; purpose: PushPurpose; start(plan: GitPushPlan, click: MouseEvent): void };
  fetch?: {
    start(plan: GitFetchPlan, click: MouseEvent): void;
  } & ({ prune: boolean; skip(reason: string): void } |
    { prune: false; pull: string; unchanged(tip: string): void });
  git: Pick<GitOperations, "planContact" | "inspectContact" | "cancelContact">;
  snapshot: GitSnapshot;
  remote: GitRemote;
  busy: boolean;
  leaving: boolean;
  close(): void;
}) {
  const { scope, version } = snapshot;
  const { name, url, push } = remote;
  const [lease, setForce] = useState<{ token: string; expected: string; source: PushPurpose; name: string }>();
  const requested = upload?.purpose;
  const force = lease && lease.source === requested && lease.name === name ? lease : undefined;
  const sending = useMemo(() => requested && force && "publishBranch" in requested
    ? { publishBranch: { ...requested.publishBranch, force: { token: force.token, expected: force.expected } } }
    : requested, [requested, force]);
  const pull = fetch && "pull" in fetch ? fetch : undefined;
  const reference = pull?.pull;
  const receive = useMemo(() => reference ? { pull: { reference } } : undefined, [reference]);
  const purpose = reconcile ?? sending ?? receive ?? (!fetch ? "check" : fetch.prune ? "prune" : "fetch");
  const direction = checkDirection?.direction ?? (upload || reconcile ? "push" : "fetch");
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
  const { stop, notice } = useContactStop(git, close);
  const stopping = !!notice;
  const form = useRef<HTMLElement>(null);

  useLayoutEffect(() => {
    form.current?.querySelector<HTMLButtonElement>('[aria-checked="true"]')?.focus({ preventScroll: true });
  }, []);
  useLayoutEffect(() => {
    if (leaving || stopping) return;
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
  }, [git, scope, version, name, direction, access, purpose, attempt, leaving, stopping]);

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
          (send && (!sending || send.name !== name || !send.token || send.token === plan.token || !matchesPush(send, sending))) ||
          (download && (download.name !== name || download.prune !== !!fetch?.prune ||
            !download.token || download.token === plan.token || (!download.prune && download.changes.some(c => !c.new)))))) {
        setResult({ ok: false, error: "stale" });
      } else setResult(reply);
    }
    void git.inspectContact(scope, plan.token, click)
      .then(reply => {
        if (!reply.ok) return finish(reply);
        const value = reply.value;
        if ("kind" in value) return finish({ ok: false, error: "stale" });
        finish({ ok: true, value });
      }, () => finish({ ok: false, error: "remoteFailed" }));
  }

  if (notice) return notice;
  const failure = review && !review.ok ? review.error : result && !result.ok ? result.error : undefined;
  const disabled = busy || leaving || checking;
  const download = result?.ok && "changes" in result.value ? result.value : undefined;
  const send = result?.ok && "reference" in result.value ? result.value : undefined;
  const downloadedTip = download?.tip;
  const title = pull ? "Pull" : reconcile ? "Check previous push" : upload?.label ?? (fetch ? "Fetch" : "Check connection");
  return (
    <section ref={form} className="kdg-plan-form kdg-contact-form" aria-label={title}>
      <header><strong>{title}</strong>
        <Button size="sm" onClick={checking ? () => stop(active) : close}>
          {result?.ok && !fetch && !upload ? "Close" : "Cancel"}
        </Button>
      </header>
      {children}
      <strong><bdi>{gitName(name)}</bdi></strong>
      {checkDirection && <Segmented<GitDirection> size="sm" ariaLabel="Destination" value={direction} disabled={disabled}
        onChange={next => { setCredentials(false); checkDirection.select(next); }}
        options={[{ value: "fetch", label: "Fetch destination" }, { value: "push", label: "Push destination" }]} />}
      {review?.ok && <div className="kdg-plan-source kd-selectable">
        <span>Server address</span><bdi>{gitName(review.value.address)}</bdi>
      </div>}
      {access === "sshAgent" ? <strong>SSH agent</strong> :
        <Segmented<GitAccess> size="sm" ariaLabel="HTTPS access" value={access} disabled={disabled || !!download || !!send || !!force}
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
        <p>Proceed only if the server preserves exact names and uses direct references.
          A hidden symbolic reference could {send.after ? "update" : "delete"} a different branch or tag.</p>
        {send.history ? <BranchHistory plan={send} disabled={disabled} start={upload.start}
          reviewForce={expected => {
            // The next preview consumes this comparison. Cleanup must not cancel it first.
            active.current = null;
            setForce({ token: send.token, expected, source: upload.purpose, name });
          }} /> : <>
        <p>{"deleteBranch" in upload.purpose
          ? "Delete the branch on the server. Local branches, tracking references and upstream settings stay intact."
          : send.after ? "Publish the tag and its reachable objects." : "Delete the tag on the server. Your local tag stays intact."}</p>
        <ConfirmPlan key={send.token} plan={send} disabled={disabled} label={upload.label} start={upload.start} />
        </>}
      </>}
      {download && pull && !download.tip
        ? <p role="alert">The server did not advertise this upstream branch. Check the upstream settings.</p>
        : download && fetch && (download.changes.length
        ? <TrackingChanges plan={download} disabled={disabled} start={fetch.start} />
        : <p role="status">{pull ? "Tracking refs unchanged. Compare to check your branch." : "Already up to date"}
            {" · "}{download.heads} remote branches</p>)}
      {result?.ok && "branches" in result.value && <p role="status">Connected. Branches {result.value.branches} · Tags {result.value.tags}.
        {" "}Write access was not checked.</p>}
      {review?.ok && !checking && !result && <>
        {force && <p role="alert">Check the destination again before replacing history. Expected tip <code>{force.expected}</code></p>}
        <p>{reconcile ? "Read the current reference at the original push address. Nothing will be sent again." : upload ? "Check this push address first. Sending changes requires a separate confirmation." : fetch
          ? "Download branches for review. Tracking refs won’t change until you apply the update."
          : "Read branch and tag names only. No files will be fetched or changes pushed."}</p>
        <ConfirmPlan plan={review.value} disabled={disabled} label={fetch ? "Download for review" : force ? "Recheck for force push" : upload ? "Inspect destination" : "Check remote"} start={check} />
      </>}
      {pull && downloadedTip && !download?.changes.length &&
        <Button size="sm" disabled={disabled} onClick={() => pull.unchanged(downloadedTip)}>Continue</Button>}
      {fetch && "skip" in fetch && !checking && <Button size="sm" disabled={disabled}
        onClick={() => fetch.skip(download?.changes.length === 0 ? "Up to date" : failure ? reasons[failure] : "Skipped")}>
        {download?.changes.length === 0 ? "Continue" : "Skip remote"}</Button>}
      {(failure || (result && !fetch && !upload)) && <Button size="sm" disabled={disabled}
        onClick={() => { setForce(undefined); setAttempt(value => value + 1); }}>Review again</Button>}
    </section>
  );
}

function BranchHistory({ plan, disabled, start, reviewForce }: {
  plan: GitPushPlan;
  disabled: boolean;
  start(plan: GitPushPlan, click: MouseEvent): void;
  reviewForce(expected: string): void;
}) {
  const h = plan.history;
  if (!h) return null;
  const expected = plan.before;
  const partialOutgoing = h.outgoing.length < h.outgoingTotal;
  const partialLoss = h.lost.length < h.lostTotal;
  return <>
    <strong>Outgoing commits · {h.outgoingTotal}</strong>
    {partialOutgoing && <p>This preview read the latest {h.outgoing.length} of {h.outgoingTotal} outgoing commits counted by Git.</p>}
    {(partialOutgoing || partialLoss) && <p role="status">Git can count commits from its commit graph even when objects are missing.
      This preview did not verify the availability of older commits outside the lists.</p>}
    <div className="kdg-plan-source kd-selectable">
      {h.outgoing.map(row => <div key={row.oid}><code title={row.oid}>{row.oid.slice(0, 10)}</code> <bdi>{row.subject}</bdi></div>)}
    </div>
    {h.lostTotal > 0 && <>
      <p role="alert">Git counted {h.lostTotal} commits that the remote branch would lose.
        {partialLoss && <> This preview read only the latest {h.lost.length} of them.</>}
        {h.mode === "diverged" && <> Integrate the remote changes first.</>}</p>
      <div className="kdg-plan-source kd-selectable">
        {h.lost.map(row => <div key={row.oid}><code title={row.oid}>{row.oid.slice(0, 10)}</code> <bdi>{row.subject}</bdi></div>)}
      </div>
    </>}
    {h.mode === "diverged" ? expected && h.lost.length === h.lostTotal
      ? <Button size="sm" disabled={disabled} onClick={() => reviewForce(expected)}>Review force push</Button>
      : <p>Remote history is incomplete. Force push unavailable.</p>
      : <ConfirmPlan key={plan.token} plan={plan} disabled={disabled}
          label={h.mode === "force" ? "Force push with lease" : "Push"} start={start} />}
  </>;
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

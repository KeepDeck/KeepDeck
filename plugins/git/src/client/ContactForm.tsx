import type {
  GitAccess, GitAdvertisement, GitContact, GitDirection, GitOperations, GitRemote, GitResult, GitSnapshot,
} from "@keepdeck/plugin-api";
import { Button, Segmented } from "@keepdeck/ui-kit";
import { useLayoutEffect, useRef, useState } from "react";
import { reasons } from "./GitActivity";
import { gitName } from "./names";
import { ConfirmPlan } from "./NavigationForm";

const explanation: Record<GitAccess, string> = {
  anonymous: "Connect over HTTPS without sending credentials.",
  systemCredentials: "Git can send credentials saved in your system keychain to this HTTPS address.",
  sshAgent: "Use your SSH agent to authenticate. The host key must already be trusted.",
};

export function ContactForm({ git, snapshot, remote, busy, leaving, close }: {
  git: Pick<GitOperations, "planContact" | "inspectContact" | "cancelContact">;
  snapshot: GitSnapshot;
  remote: GitRemote;
  busy: boolean;
  leaving: boolean;
  close(): void;
}) {
  const { scope, version } = snapshot;
  const { name, url, push } = remote;
  const [direction, setDirection] = useState<GitDirection>("fetch");
  const [credentials, setCredentials] = useState(false);
  const destination = direction === "push" ? push ?? url : url;
  const access: GitAccess = destination?.startsWith("https://")
    ? credentials ? "systemCredentials" : "anonymous"
    : "sshAgent";
  const [attempt, setAttempt] = useState(0);
  const [review, setReview] = useState<GitResult<GitContact>>();
  const [checking, setChecking] = useState(false);
  const [result, setResult] = useState<GitResult<GitAdvertisement>>();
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
            plan.direction !== direction || plan.access !== access || !plan.address || !plan.token) {
          release(plan);
          setReview({ ok: false, error: "stale" });
          return;
        }
        active.current = plan;
      }
      setReview(reply);
    }
    void git.planContact(scope, version, name, direction, access)
      .then(accept, () => accept({ ok: false, error: "unavailable" }));
    return () => {
      current = false;
      const request = active.current;
      active.current = null;
      if (request) release(request);
    };
  }, [git, scope, version, name, direction, access, attempt, leaving]);

  function check(plan: GitContact, click: MouseEvent) {
    if (active.current !== plan || leaving || busy) return;
    setChecking(true);
    function finish(reply: GitResult<GitAdvertisement>) {
      if (active.current !== plan) return;
      active.current = null;
      setChecking(false);
      setResult(reply.ok && (reply.value.scope !== scope || reply.value.version !== version)
        ? { ok: false, error: "stale" } : reply);
    }
    void git.inspectContact(scope, plan.token, click)
      .then(finish, () => finish({ ok: false, error: "remoteFailed" }));
  }

  const failure = review && !review.ok ? review.error : result && !result.ok ? result.error : undefined;
  const disabled = busy || leaving || checking;
  return (
    <section ref={form} className="kdg-plan-form kdg-contact-form" aria-label="Check connection">
      <header><strong>Check connection</strong>
        <Button size="sm" onClick={close}>{result?.ok ? "Close" : "Cancel"}</Button>
      </header>
      <strong><bdi>{gitName(name)}</bdi></strong>
      <Segmented<GitDirection> size="sm" ariaLabel="Destination" value={direction} disabled={disabled}
        onChange={next => { setCredentials(false); setDirection(next); }}
        options={[{ value: "fetch", label: "Fetch destination" }, { value: "push", label: "Push destination" }]} />
      {review?.ok && <div className="kdg-plan-source kd-selectable">
        <span>Server address</span><bdi>{gitName(review.value.address)}</bdi>
      </div>}
      {access === "sshAgent" ? <strong>SSH agent</strong> :
        <Segmented<GitAccess> size="sm" ariaLabel="HTTPS access" value={access} disabled={disabled}
          onChange={next => setCredentials(next === "systemCredentials")}
          options={[{ value: "anonymous", label: "Anonymous" }, { value: "systemCredentials", label: "System credentials" }]} />}
      <p>{explanation[access]}</p>
      {!review && <p role="status">Reading local settings…</p>}
      {checking && <p role="status">Reading branches and tags…</p>}
      {failure && <p role="alert">{reasons[failure]}</p>}
      {result?.ok && <p role="status">Connected. Branches {result.value.branches} · Tags {result.value.tags}.
        {" "}Write access was not checked.</p>}
      {review?.ok && !checking && !result && <>
        <p>Read branch and tag names only. No files will be fetched or changes pushed.</p>
        <ConfirmPlan plan={review.value} disabled={disabled} label="Check remote" start={check} />
      </>}
      {(failure || result) && <Button size="sm" disabled={disabled}
        onClick={() => setAttempt(value => value + 1)}>Review again</Button>}
    </section>
  );
}

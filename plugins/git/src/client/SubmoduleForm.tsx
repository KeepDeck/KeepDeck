import type { GitAccess, GitContact, GitOperations, GitResult, GitSnapshot, GitSubmodule, GitSubmodulePlan,
  GitSubmoduleSelection } from "@keepdeck/plugin-api";
import { Button, Segmented } from "@keepdeck/ui-kit";
import { useLayoutEffect, useRef, useState } from "react";
import { explanation, useContactStop } from "./ContactForm";
import { reasons } from "./GitActivity";
import { gitName } from "./names";
import { ConfirmPlan } from "./NavigationForm";

function status(row: GitSubmodule) {
  const { state } = row;
  if (state.kind === "unknown") return "Checkout unavailable";
  if (state.kind === "uninitialized") return "Not initialized";
  return [row.index === null ? "Checkout" : state.oid === row.index ? "At indexed commit" : "Different commit",
    state.staged && "Staged",
    state.unstaged && "Unstaged", state.untracked && "Untracked", state.conflicted && "Checkout conflicts",
    state.absorbed && "Git directory in parent", state.nested && "Nested modules unchecked"].filter(Boolean).join(" · ");
}

function matches(plan: GitSubmodulePlan, request: GitSubmoduleSelection) {
  return plan.path === request.path && plan.index === request.index && plan.current === request.current;
}

function selection(row: GitSubmodule): GitSubmoduleSelection | undefined {
  const { path, index, state } = row;
  if (typeof path !== "string" || index === null || state.kind === "unknown") return;
  if (state.kind === "uninitialized") return { path, index, current: null, access: null };
  if (!state.staged && !state.unstaged && !state.untracked && !state.conflicted && !state.nested && state.oid !== index) {
    return { path, index, current: state.oid, access: null };
  }
}

export function SubmoduleForm({ git, snapshot, navigationRevision, writable, busy, leaving, close, start }: {
  navigationRevision: number;
  git: Pick<GitOperations, "submodules" | "planSubmodule" | "inspectContact" | "cancelContact">;
  snapshot: GitSnapshot;
  writable: boolean;
  busy: boolean;
  leaving: boolean;
  close(): void;
  start(plan: GitSubmodulePlan, event: MouseEvent): void;
}) {
  const { scope, version } = snapshot;
  const [list, setList] = useState<GitResult<GitSubmodule[]>>();
  const [revision, reload] = useState(0);
  const [selected, select] = useState<GitSubmoduleSelection>();
  const [review, show] = useState<GitResult<GitSubmodulePlan | GitContact>>();
  const [loading, setLoading] = useState(false);
  const active = useRef<GitContact | null>(null);
  const { stop, notice } = useContactStop(git, close);
  const stopping = !!notice;
  const cancel = useRef<HTMLButtonElement>(null);
  useLayoutEffect(() => { cancel.current?.focus({ preventScroll: true }); }, []);
  useLayoutEffect(() => {
    if (leaving || stopping) return;
    let current = true;
    setList(undefined);
    void git.submodules(scope, version).then(result => {
      if (!current) return;
      setList(result);
      // A focus or watch refresh owns the list, not the one-shot download.
      // Keep the selection object (including its access choice) while valid.
      if (result.ok) select(previous => {
        if (!previous) return;
        const row = result.value.find(entry => entry.path === previous.path);
        const next = row && selection(row);
        return next && next.index === previous.index && next.current === previous.current ? previous : undefined;
      });
    }, () => { if (current) setList({ ok: false, error: "unavailable" }); });
    return () => { current = false; };
  }, [scope, version, navigationRevision, revision, git, leaving, stopping]);

  useLayoutEffect(() => {
    show(undefined);
    setLoading(false);
    if (!selected || !writable || leaving || stopping) return;
    let current = true;
    function release(contact: GitContact) {
      void git.cancelContact(contact.scope, contact.token).catch(() => undefined);
    }
    void git.planSubmodule(scope, version, selected).then(result => {
      if (result.ok) {
        const plan = result.value;
        const valid = plan.scope === scope && plan.version === version && plan.token && ("kind" in plan
          ? matches(plan, selected) && plan.address === null && !!selected.current
          : plan.purpose === "submodule" && plan.name === selected.path && plan.direction === "fetch" &&
            !!plan.address && (selected.access ? selected.access === plan.access : plan.access !== "systemCredentials"));
        if (!valid || !current) {
          if ("access" in plan) release(plan);
          if (current) show({ ok: false, error: "stale" });
          return;
        }
        if ("access" in plan) active.current = plan;
      }
      if (current) show(result);
    }, () => { if (current) show({ ok: false, error: "unavailable" }); });
    return () => {
      current = false;
      if (active.current) release(active.current);
      active.current = null;
    };
  }, [scope, version, selected, git, leaving, writable, stopping]);

  const disabled = busy || leaving || loading || (!!selected && !list?.ok);
  function download(contact: GitContact, click: MouseEvent) {
    if (!selected || disabled || active.current !== contact) return;
    setLoading(true);
    void git.inspectContact(scope, contact.token, click).then(reply => {
      if (active.current !== contact) return;
      setLoading(false);
      if (!reply.ok) return show(reply);
      const plan = reply.value;
      if (!("kind" in plan) || !matches(plan, selected) || !plan.token || plan.token === contact.token ||
        plan.scope !== scope || plan.version !== version || plan.address !== contact.address) {
        show({ ok: false, error: "stale" });
      } else show({ ok: true, value: plan });
    }, () => {
      if (active.current !== contact) return;
      setLoading(false);
      show({ ok: false, error: "remoteFailed" });
    });
  }

  if (notice) return notice;
  const plan = review?.ok ? review.value : undefined;
  return <section className="kdg-plan-form kdg-submodules" aria-label="Submodules">
    <header><strong>Submodules</strong><Button size="sm" ref={cancel} onClick={loading ? () => stop(active) : close}>{loading ? "Cancel download" : "Close"}</Button></header>
    {!writable && <p>Read only. Open the full checkout and finish any pending operation to make changes.</p>}
    {!selected ? <>
      <Button size="sm" disabled={disabled || !list} onClick={() => reload(revision + 1)}>Reload list</Button>
      {!list ? <p role="status">Reading submodules…</p>
        : !list.ok ? <p role="alert">{reasons[list.error]}</p>
        : !list.value.length ? <p>No submodules in this index.</p>
        : list.value.map(row => {
          const { path, state, index } = row;
          const child = state.kind === "checkout" ? state : undefined;
          const target = selection(row);
          return <div key={JSON.stringify(path)} className="kdg-plan-source kd-selectable">
            <strong><bdi>{gitName(path)}</bdi></strong>
            <span>{status(row)}</span>
            <code>Parent HEAD {row.head ?? "—"}</code>
            {index === null ? <p role="alert">Gitlink conflict in the parent index. Resolve it before updating.</p>
              : <code>Index {index}</code>}
            <code>Checkout {child?.oid ?? "—"}</code>
            {child && child.oid === index && <small>No update needed. HEAD stays as it is.</small>}
            {writable && target &&
              <Button size="sm" disabled={disabled} onClick={() => select(target)}>
                {child ? "Review update" : "Review initialization"}
              </Button>}
          </div>;
        })}
    </> : <>
      <strong><bdi>{gitName(selected.path)}</bdi></strong>
      {!list ? <p role="status">Rechecking submodule…</p> : !list.ok && <>
        <p role="alert">{reasons[list.error]}</p>
        <Button size="sm" disabled={busy || leaving} onClick={() => reload(revision + 1)}>Reload list</Button>
      </>}
      {selected.current ? <><code>Current {selected.current}</code>
        <p>After the update, HEAD will be detached. Branches keep their current commits.</p></>
        : <p>Initialization downloads the module, registers its URL in the parent config and stores its history under the parent Git directory.</p>}
      <div className="kdg-plan-source kd-selectable"><span>Detached checkout at the indexed commit</span><code>{selected.index}</code></div>
      {plan?.address && <div className="kdg-plan-source kd-selectable"><span>Server address</span><bdi>{gitName(plan.address)}</bdi></div>}
      {!review ? <p role="status">Checking local settings…</p> : !review.ok && <p role="alert">{reasons[review.error]}</p>}
      {plan && writable && ("access" in plan ? <>
        {plan.access === "sshAgent" ? <strong>SSH agent</strong> :
          <Segmented<GitAccess> size="sm" ariaLabel="HTTPS access" value={plan.access} disabled={disabled}
            onChange={access => select({ ...selected, access })}
            options={[{ value: "anonymous", label: "Anonymous" }, { value: "systemCredentials", label: "System credentials" }]} />}
        <p>{explanation[plan.access]}</p>
        {loading ? <p role="status">Downloading into temporary storage…</p>
          : <ConfirmPlan key={plan.token} plan={plan} disabled={disabled} label="Download for review" start={download} />}
      </> : <>
        <p>{plan.address ? "Download ready. Confirm to apply the selected commit." : "The commit is available locally."}</p>
        <ConfirmPlan key={plan.token} plan={plan} disabled={disabled}
          label={selected.current ? "Update submodule" : "Initialize submodule"}
          start={(approved, click) => { active.current = null; start(approved, click); }} />
      </>)}
      <Button size="sm" disabled={loading} onClick={() => select(undefined)}>Back to list</Button>
    </>}
  </section>;
}

import type { GitOperations, GitResult, GitSnapshot, GitStage, GitStashAction, GitStashEntry,
  GitStashFile, GitStashPlan } from "@keepdeck/plugin-api";
import { Button, noAutoCorrect, Segmented } from "@keepdeck/ui-kit";
import { useLayoutEffect, useRef, useState } from "react";
import { stashLabels } from "./activity";
import { reasons } from "./GitActivity";
import { commitDate } from "./Graph";
import { gitName, submoduleNotice } from "./names";
import { ConfirmPlan } from "./NavigationForm";

function differs(a: GitStage | null, b: GitStage | null) {
  return a?.oid !== b?.oid || a?.mode !== b?.mode;
}

function layers(file: GitStashFile) {
  if (file.untracked) return "Untracked";
  const staged = differs(file.base, file.index);
  const working = differs(file.index, file.working);
  return staged ? working ? "Staged and unstaged" : "Staged" : "Unstaged";
}

function matches(action: GitStashAction, plan: GitStashPlan) {
  if (action.kind === "save") return plan.operation === "saveStash";
  if (plan.oid !== action.key.oid) return false;
  if (action.kind === "drop") return plan.operation === "dropStash";
  return plan.operation === (action.pop && !plan.retains ? "popStash" : "applyStash");
}

type StashProps = {
  git: Pick<GitOperations, "stashes" | "planStash">;
  snapshot: GitSnapshot;
  busy: boolean;
  leaving: boolean;
  close(): void;
  start(plan: GitStashPlan, event: MouseEvent): void;
};

export function StashForm(props: StashProps) {
  // Only free text follows a refresh. Indices, entry keys and approval
  // tokens all belong to the snapshot in which they were selected.
  const [message, setMessage] = useState("");
  return <StashContents key={props.snapshot.version} {...props} message={message} setMessage={setMessage} />;
}

function StashContents({ git, snapshot, busy, leaving, close, start, message, setMessage }: StashProps & {
  message: string;
  setMessage(value: string): void;
}) {
  const { scope, version, changes } = snapshot;
  const [stack, setStack] = useState<GitResult<GitStashEntry[]>>();
  const [revision, reload] = useState(0);
  const cancel = useRef<HTMLButtonElement>(null);
  useLayoutEffect(() => { cancel.current?.focus({ preventScroll: true }); }, []);
  const [entry, select] = useState<GitStashEntry>();
  const [indices, choose] = useState(() => new Set<number>());
  const restoreIndex = useRef(true);
  const [limit, setLimit] = useState(50);
  const [request, review] = useState<GitStashAction>();
  const [result, setResult] = useState<GitResult<GitStashPlan>>();
  const disabled = busy || leaving;
  useLayoutEffect(() => {
    if (leaving) return;
    let active = true;
    setStack(undefined);
    void git.stashes(scope, version).then(response => {
      if (active) setStack(response);
    }, () => { if (active) setStack({ ok: false, error: "unavailable" }); });
    return () => { active = false; };
  }, [scope, version, git, leaving, revision]);
  useLayoutEffect(() => {
    setResult(undefined);
    if (leaving || !request) return;
    let active = true;
    void git.planStash(scope, version, request).then(response => {
      if (!active) return;
      setResult(response.ok && (response.value.scope !== scope || response.value.version !== version ||
        !matches(request, response.value)) ? { ok: false, error: "stale" } : response);
    }, () => { if (active) setResult({ ok: false, error: "unavailable" }); });
    return () => { active = false; };
  }, [scope, version, git, request, leaving]);
  const invalidMessage = /\p{Cc}/u.test(message) || new TextEncoder().encode(message).length > 1024;
  const plan = result?.ok ? result.value : undefined;
  const restore = request?.kind === "apply" ? request : undefined;
  const overlaps = new Set<number>();
  plan?.files.forEach((file, i, files) => {
    if (i && file.untracked && gitName(files[i - 1].path) === gitName(file.path)) {
      overlaps.add(i - 1);
      overlaps.add(i);
    }
  });
  return <section className="kdg-plan-form kdg-stash" aria-label="Stash">
    <header><strong>Stash</strong><Button ref={cancel} size="sm" onClick={close}>Close</Button></header>
    {snapshot.submodulesUnchecked && <p role="status">{submoduleNotice}</p>}
    {!entry && !request && <>
      {changes.length > 0 && <>
        <label>Stash message<input {...noAutoCorrect} value={message}
          onChange={event => setMessage(event.currentTarget.value)} /></label>
        {invalidMessage && <p role="alert">Use up to 1,024 bytes without control characters.</p>}
        <div className="kdg-stash-list">
          {changes.slice(0, limit).map((row, i) => <label key={i}>
            <input type="checkbox" checked={indices.has(i)} onChange={event => {
              const next = new Set(indices);
              if (event.currentTarget.checked) next.add(i);
              else next.delete(i);
              choose(next);
            }} />
            <span><bdi>{gitName(row.path)}</bdi>
              {row.detail.kind === "untracked" && <small> · Untracked</small>}</span>
          </label>)}
          {changes.length > limit && <Button size="sm" onClick={() => setLimit(limit + 50)}>Show more files</Button>}
        </div>
        <Button size="sm" disabled={disabled || !indices.size || invalidMessage || !message.trim()}
          onClick={() => review({ kind: "save", message, indices: [...indices] })}>Review selected ({indices.size})</Button>
      </>}
      <header><strong>Saved stashes</strong>
        <Button size="sm" disabled={disabled || !stack} onClick={() => reload(revision + 1)}>Reload list</Button>
      </header>
      {!stack ? <p role="status">Reading stashes…</p>
        : !stack.ok ? <p role="alert">{reasons[stack.error]}
          {stack.error === "stale" && " If Drop or Pop was interrupted, do not repeat it or remove a lock. Check refs/stash and its reflog. Activity may show the saved commit in the working directory where you started."}</p>
        : !stack.value.length ? <p>No saved stashes.</p>
        : stack.value.map(item => <button key={item.key.position} type="button" className="kdg-stash-entry"
            disabled={disabled} onClick={() => {
              restoreIndex.current = true;
              select(item);
              review({ kind: "apply", key: item.key, index: true, pop: false });
            }}>
            <code>{"stash@{" + item.key.position + "}"} · {item.key.oid.slice(0, 10)}</code>
            <bdi>{gitName(item.message)}</bdi>
            <small>{commitDate(item.timestamp)}</small>
          </button>)}
    </>}
    {request && <>
      <Button size="sm" onClick={() => { select(undefined); review(undefined); }}>Back</Button>
      {entry && <>
        <div className="kdg-plan-source kd-selectable">
          <strong>{"stash@{" + entry.key.position + "}"}</strong>
          <bdi>{gitName(entry.message)}</bdi>
          <code>{entry.key.oid}</code>
        </div>
        <Segmented<"apply" | "pop" | "drop"> size="sm" ariaLabel="Stash operation" disabled={disabled}
          value={request.kind === "drop" ? "drop" : restore?.pop ? "pop" : "apply"}
          options={[{ value: "apply", label: "Apply" }, { value: "pop", label: "Pop" }, { value: "drop", label: "Drop" }]}
          onChange={value => review(value === "drop" ? { kind: "drop", key: entry.key }
            : { kind: "apply", key: entry.key, pop: value === "pop", index: restoreIndex.current })} />
        {restore && <label>
          <input type="checkbox" checked={restore.index} disabled={disabled} onChange={event => {
            restoreIndex.current = event.currentTarget.checked;
            review({ ...restore, index: restoreIndex.current });
          }} />
          Restore staged changes to the index
        </label>}
      </>}
      {request.kind === "save" && <><bdi>{gitName(request.message)}</bdi>
        <p>Save both staged and unstaged changes, then clear the selected paths from the working tree and index.</p></>}
      {!result && <p role="status">Checking stash…</p>}
      {result && !result.ok && <p role="alert">{reasons[result.error]}</p>}
      {plan && <>
        <strong>Files ({plan.files.length})</strong>
        <div className="kdg-stash-list kd-selectable">
          {plan.files.map((file, i) => <div className="kdg-plan-source" key={i}>
            <bdi>{gitName(file.path)}</bdi><span>{layers(file)}</span>
            {overlaps.has(i) && <code>{file.untracked
              ? file.working?.oid
              : <>Base {file.base?.oid ?? "absent"}<br />Index {file.index?.oid ?? "absent"}
                  <br />Working tree {file.working?.oid ?? "absent"}</>}</code>}
          </div>)}
        </div>
        {!!plan.conflicts.length ? <div role="alert">
          <p>{overlaps.size
            ? "The stash contains tracked and untracked versions of the same path. Neither was applied. The stash is still available."
            : "Nothing changed. The stash is still available. Resolve these paths, refresh and try again."}</p>
          <ul>{plan.conflicts.map((path, i) => <li key={i}><bdi>{gitName(path)}</bdi></li>)}</ul>
          <Button size="sm" disabled={disabled} onClick={() => review({ ...request })}>Check again</Button>
        </div> : <>
          {request.kind === "drop" && <p role="alert">Remove this stash without applying it. This cannot be undone here.</p>}
          {restore && <p>{restore.index ? "Restore the working tree and index." : "Restore only the working tree."}
            {" "}{plan.retains ? "A separate staged version will stay in the stash."
              : restore.pop ? "Remove the stash after applying it." : "Keep the stash."}</p>}
          <ConfirmPlan key={plan.token} plan={plan} disabled={disabled} start={start}
            label={plan.retains && restore?.pop ? "Apply and keep stash" : stashLabels[plan.operation]} />
        </>}
      </>}
    </>}
  </section>;
}

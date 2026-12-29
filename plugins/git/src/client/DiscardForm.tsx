import type { GitDiscardAction, GitDiscardImage, GitDiscardPlan, GitDiscardPoint, GitOperations,
  GitResult, GitSnapshot } from "@keepdeck/plugin-api";
import { Button } from "@keepdeck/ui-kit";
import { useLayoutEffect, useRef, useState } from "react";
import { reasons } from "./GitActivity";
import { commitDate } from "./Graph";
import { gitName, submoduleNotice } from "./names";
import { ConfirmPlan } from "./NavigationForm";
import { pointLabeler, RecoveryExport, type ExportControl } from "./RecoveryExport";
import { workingRows } from "./workingRows";

type Props = {
  git: Pick<GitOperations, "planDiscard" | "discardPoints">;
  copies: ExportControl;
  snapshot: GitSnapshot;
  restore: boolean;
  writable: boolean;
  busy: boolean;
  leaving: boolean;
  close(): void;
  start(plan: GitDiscardPlan, event: MouseEvent): void;
};

function image(file: GitDiscardImage | null) {
  return file ? <code title={"SHA-256 " + file.digest}>
    {file.bytes} bytes · mode {file.mode.toString(8)} · {file.digest.slice(0, 12)}
  </code> : "absent";
}

function Preview({ plan, disabled, start }: Pick<Props, "start"> & { plan: GitDiscardPlan; disabled: boolean }) {
  const [confirmed, confirm] = useState(false);
  const restoring = plan.operation === "restoreDiscard";
  const label = restoring ? "Restore files" : "Discard changes";
  return <>
    <strong>Working files ({plan.files.length})</strong>
    <div className="kdg-stash-list kd-selectable">
      {plan.files.map(file => <div className="kdg-plan-source" key={JSON.stringify(file.path)}>
        <strong>{!file.after ? "Delete" : !file.before ? "Create" : "Replace"} <bdi>{gitName(file.path)}</bdi></strong>
        <span>Now {image(file.before)}</span>
        <span>After {image(file.after)}</span>
      </div>)}
    </div>
    <p>Staged changes stay in the index.</p>
    {!restoring && <p>KeepDeck saves a recovery point before changing any files. Use Restore discarded changes
      in the working tree to recover them. Later edits can prevent automatic recovery.</p>}
    <label role="alert">
      <input type="checkbox" checked={confirmed} disabled={disabled}
        onChange={event => confirm(event.currentTarget.checked)} />
      {restoring ? "Restore the working files as shown." : "Discard all unstaged changes in the files shown."}
    </label>
    <ConfirmPlan plan={plan} disabled={disabled || !confirmed} start={start} label={label} />
  </>;
}

function matches(action: GitDiscardAction, plan: GitDiscardPlan) {
  if (!plan.files.length) return false;
  if (action.kind === "restore") return plan.operation === "restoreDiscard";
  return plan.operation === "discard" && action.paths.length === plan.files.length &&
    plan.files.every((file, i) => JSON.stringify(file.path) === JSON.stringify(action.paths[i]));
}

export function DiscardForm({ git, copies, snapshot, restore, writable, busy, leaving, close, start }: Props) {
  const { scope, version, changes } = snapshot;
  const [points, setPoints] = useState<GitResult<GitDiscardPoint[]>>();
  const [request, review] = useState<GitDiscardAction>();
  const [result, receive] = useState<GitResult<GitDiscardPlan>>();
  const { exporting } = copies;
  const [indices, choose] = useState(() => new Set<number>());
  const [limit, setLimit] = useState(50);
  const cancel = useRef<HTMLButtonElement>(null);
  const disabled = busy || leaving || exporting;
  const title = restore ? "Restore discarded changes" : "Discard working changes";
  const label = pointLabeler(points?.ok ? points.value : []);
  const rows = restore ? [] : workingRows(changes).filter(row => row.kind === "file" && row.group === "unstaged");
  useLayoutEffect(() => { cancel.current?.focus({ preventScroll: true }); }, []);
  useLayoutEffect(() => {
    if (!restore || leaving) return;
    let active = true;
    void git.discardPoints(scope, version).then(response => {
      if (active) setPoints(response);
    }, () => { if (active) setPoints({ ok: false, error: "unavailable" }); });
    return () => { active = false; };
  }, [scope, version, git, leaving, restore]);
  useLayoutEffect(() => {
    receive(undefined);
    if (!request || !writable || leaving) return;
    let active = true;
    void git.planDiscard(scope, version, request).then(response => {
      if (!active) return;
      receive(response.ok && (response.value.scope !== scope || response.value.version !== version ||
        !matches(request, response.value)) ? { ok: false, error: "stale" } : response);
    }, () => { if (active) receive({ ok: false, error: "unavailable" }); });
    return () => { active = false; };
  }, [scope, version, git, request, leaving, writable]);
  return <section className="kdg-plan-form kdg-stash" aria-label={title}>
    <header><strong>{title}</strong><Button ref={cancel} size="sm" disabled={exporting} onClick={close}>Close</Button></header>
    {snapshot.submodulesUnchecked && <p role="status">{submoduleNotice}</p>}
    {request ? <>
      <Button size="sm" disabled={disabled} onClick={() => review(undefined)}>
        {restore ? "All discard points" : "Change selection"}
      </Button>
      {request.kind === "restore" && <>
        <small>Point {label(request.id)}</small>
        <RecoveryExport key={request.id} control={copies} snapshot={snapshot} kind="discard" id={request.id}
          disabled={disabled} />
      </>}
      {!writable ? <p role="status">Automatic recovery is unavailable. You can still export copies.</p>
        : !result ? <p role="status">Checking working files…</p>
        : result.ok ? <Preview key={result.value.token} plan={result.value} disabled={disabled} start={start} />
        : <p role="alert">{reasons[result.error]}</p>}
    </> : restore ? (
      !points ? <p role="status">Reading discard points…</p>
      : !points.ok ? <p role="alert">{reasons[points.error]}</p>
      : !points.value.length ? <p>No saved discard points for this working directory.</p>
      : points.value.map(point => <button key={point.id} type="button" className="kdg-stash-entry"
        disabled={disabled} onClick={() => review({ kind: "restore", id: point.id })}>
        <strong>Point {label(point.id)}</strong>
        <small>{commitDate(point.timestamp)} · {point.count} {point.count === 1 ? "file" : "files"}</small>
      </button>)
    ) : <>
      <p>Choose whole files. Tracked files return to the staged version. Untracked files are deleted.</p>
      <div className="kdg-stash-list">
        {rows.slice(0, limit).map(row => row.kind === "file" && <label key={row.key}>
          <input type="checkbox" disabled={disabled} checked={indices.has(row.index)} onChange={event => {
            const next = new Set(indices);
            if (event.currentTarget.checked) next.add(row.index);
            else next.delete(row.index);
            choose(next);
          }} />
          <span><bdi>{gitName(row.change.path)}</bdi>
            {row.change.detail.kind === "untracked" && <small> · Untracked</small>}</span>
        </label>)}
        {rows.length > limit && <Button size="sm" onClick={() => setLimit(limit + 50)}>Show more files</Button>}
      </div>
      <Button size="sm" disabled={disabled || !indices.size} onClick={() =>
        review({ kind: "discard", paths: [...indices].map(index => changes[index].path) })}>
        Review selected ({indices.size})
      </Button>
    </>}
  </section>;
}

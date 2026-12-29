import type { GitOperations, GitResetAction, GitResetMode, GitResetPlan, GitResetPoint, GitResult, GitSnapshot, GitStage } from "@keepdeck/plugin-api";
import { Button, Segmented } from "@keepdeck/ui-kit";
import { useLayoutEffect, useRef, useState } from "react";
import { reasons } from "./GitActivity";
import { commitDate } from "./Graph";
import { gitName, submoduleNotice } from "./names";
import { ConfirmPlan } from "./NavigationForm";

const modes = [
  { value: "soft", label: "Soft" },
  { value: "mixed", label: "Mixed" },
  { value: "hard", label: "Hard" },
] as const;
const effect = {
  soft: "Move HEAD. Keep the index and working files.",
  mixed: "Move HEAD and replace the index. Keep working files.",
  hard: "Move HEAD and replace the index and tracked working files.",
};

function pointLabeler(points: GitResetPoint[]) {
  const counts = new Map<string, number>();
  for (const { id } of points) {
    const prefix = id.slice(0, 8);
    counts.set(prefix, (counts.get(prefix) ?? 0) + 1);
  }
  return (id: string) => {
    const prefix = id.slice(0, 8);
    return counts.get(prefix) === 1 ? prefix : id;
  };
}

function image(stage: GitStage | null) {
  return stage ? <code title={stage.oid}>{stage.mode.toString(8)} {stage.oid.slice(0, 9)}</code> : "absent";
}

function layer(name: string, from: GitStage | null, to: GitStage | null) {
  return <span>{name} {image(from)}
    {from?.oid !== to?.oid || from?.mode !== to?.mode ? <> → {image(to)}</> : " · kept"}</span>;
}

type Props = {
  git: Pick<GitOperations, "planReset" | "resetPoints">;
  snapshot: GitSnapshot;
  oid: string | null;
  busy: boolean;
  leaving: boolean;
  close(): void;
  start(plan: GitResetPlan, event: MouseEvent): void;
};

function Preview({ plan, disabled, start }: Pick<Props, "start"> & { plan: GitResetPlan; disabled: boolean }) {
  const [confirmed, confirm] = useState(false);
  const restoring = plan.operation === "restoreReset";
  const label = restoring ? "Restore saved state" : "Reset " + plan.mode;
  const destructive = restoring || plan.mode === "hard";
  return <>
    <div className="kdg-plan-source kd-selectable">
      <strong><bdi>{plan.branch === null ? "Detached HEAD" : gitName(plan.branch)}</bdi></strong>
      <code>{plan.before} → {plan.after}</code>
    </div>
    <strong>Files ({plan.files.length})</strong>
    <div className="kdg-stash-list kd-selectable">
      {plan.files.map((file, i) => <div className="kdg-plan-source" key={i}>
        <bdi>{gitName(file.path)}</bdi>
        {layer("HEAD", file.head, file.nextHead)}
        {layer("Index", file.index, file.nextIndex)}
        {layer("Working", file.working, file.nextWorking)}
      </div>)}
    </div>
    {!plan.changes ? <p role="status">Already in this state.</p> : <>
      {!restoring && <p>To recover, right-click a commit and choose Restore a reset point. Later changes can prevent recovery.</p>}
      {destructive && <label role="alert">
        <input type="checkbox" checked={confirmed} disabled={disabled}
          onChange={event => confirm(event.currentTarget.checked)} />
        {restoring ? "Replace the current state with the saved versions shown above."
          : "I understand that staged and unstaged changes can be lost."}
      </label>}
      <ConfirmPlan plan={plan} disabled={disabled || (destructive && !confirmed)} start={start} label={label} />
    </>}
  </>;
}

export function ResetForm({ git, snapshot, oid, busy, leaving, close, start }: Props) {
  const { scope, version, head } = snapshot;
  const [points, setPoints] = useState<GitResult<GitResetPoint[]>>();
  const [point, select] = useState<GitResetPoint>();
  const [mode, change] = useState<GitResetMode>("soft");
  const [result, receive] = useState<GitResult<GitResetPlan>>();
  const cancel = useRef<HTMLButtonElement>(null);
  const disabled = busy || leaving;
  const label = pointLabeler(points?.ok ? points.value : []);
  const title = oid === null ? "Restore a reset point" : "Reset to commit";
  useLayoutEffect(() => { cancel.current?.focus({ preventScroll: true }); }, []);
  useLayoutEffect(() => {
    if (leaving || oid !== null) return;
    let active = true;
    void git.resetPoints(scope, version).then(response => {
      if (active) setPoints(response);
    }, () => { if (active) setPoints({ ok: false, error: "unavailable" }); });
    return () => { active = false; };
  }, [scope, version, git, leaving, oid]);
  useLayoutEffect(() => {
    receive(undefined);
    if (leaving || head.kind === "unborn") return;
    const action: GitResetAction | undefined = oid !== null ? { kind: "reset", oid, mode }
      : point && { kind: "restore", id: point.id };
    if (!action) return;
    let active = true;
    void git.planReset(scope, version, action).then(response => {
      if (!active) return;
      if (!response.ok) return receive(response);
      const plan = response.value;
      const matches = action.kind === "reset"
        ? plan.operation === "reset" && plan.after === action.oid && plan.mode === action.mode
        : plan.operation === "restoreReset" && plan.after === point?.before && plan.mode === point.mode;
      receive(matches && plan.before === head.oid && plan.scope === scope && plan.version === version
        ? response : { ok: false, error: "stale" });
    }, () => { if (active) receive({ ok: false, error: "unavailable" }); });
    return () => { active = false; };
  }, [scope, version, git, leaving, head, oid, mode, point]);
  return <section className="kdg-plan-form kdg-stash" aria-label={title}>
    <header><strong>{title}</strong><Button ref={cancel} size="sm" onClick={close}>Close</Button></header>
    {snapshot.submodulesUnchecked && <p role="status">{submoduleNotice}</p>}
    {oid !== null ? <>
      <Segmented<GitResetMode> ariaLabel="Reset mode" size="sm" value={mode} disabled={disabled}
        options={modes} onChange={change} />
      <p>{effect[mode]}</p>
    </> : point ? <>
      <Button size="sm" disabled={disabled} onClick={() => select(undefined)}>All reset points</Button>
      <small>Point {label(point.id)}</small>
    </>
      : !points ? <p role="status">Reading reset points…</p>
      : !points.ok ? <p role="alert">{reasons[points.error]}</p>
      : !points.value.length ? <p>No saved reset points for this working directory.</p>
      : points.value.map(item => <button key={item.id} type="button" className="kdg-stash-entry"
        disabled={disabled} onClick={() => select(item)}>
        <bdi>{item.branch === null ? "Detached HEAD" : gitName(item.branch)}</bdi>
        <code>{item.before.slice(0, 10)} → {item.after.slice(0, 10)}</code>
        <small>Point {label(item.id)} · {item.mode} · {commitDate(item.timestamp)}</small>
      </button>)}
    {(oid !== null || point) && (!result ? <p role="status">Checking versions…</p>
      : result.ok ? <Preview key={result.value.token} plan={result.value} disabled={disabled} start={start} />
      : <p role="alert">{reasons[result.error]}</p>)}
  </section>;
}

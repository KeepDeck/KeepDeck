import { useEffect, useMemo, useState } from "react";
import type { UsageRepairFeed, UsageRepairSnapshot } from "../../app/usageRepairFeed";
import { picksOf, REPAIR, repairView, tickedOffers, type DecidedView, type OfferedView } from "../../presentation/stats/repairView";

/** The usage that was counted twice: what can be taken out of the statistics,
 * and what was decided before. What it says is settled in
 * presentation/stats/repairView.ts. */
export function RepairPanel({
  snapshot,
  feed,
  backups,
  onClose,
}: {
  snapshot: UsageRepairSnapshot;
  feed: Pick<UsageRepairFeed, "apply" | "keep" | "undo" | "forget">;
  /** Whether copies of the history are listed in the dialog. */
  backups: boolean;
  onClose(): void;
}) {
  const [unticked, setUnticked] = useState<ReadonlySet<string>>(new Set());
  const { repairs, busy, last } = snapshot;
  const view = useMemo(() => repairView(repairs, last, unticked, backups), [repairs, last, unticked, backups]);
  // What became of a decision is said until the view is left.
  useEffect(() => () => feed.forget(), [feed]);
  const toggle = (key: string) =>
    setUnticked((held) => {
      const next = new Set(held);
      if (!next.delete(key)) next.add(key);
      return next;
    });
  const ticked = () => tickedOffers(repairs, unticked);

  return (
    <section id="stats-tabpanel" role="tabpanel" aria-labelledby="stats-repair-title" aria-busy={busy} className="stats__tabpanel stats__repair">
      <h3 id="stats-repair-title">{REPAIR.title}</h3>
      <p>{REPAIR.intro}</p>
      {view.outcome && (
        <div role="status" className={view.outcome.failed ? "stats__warning" : ""}>
          <p className="kd-selectable">{view.outcome.text}</p>
          {view.outcome.left.map((text) => (
            <p key={text}>{text}</p>
          ))}
        </div>
      )}
      {view.note !== null && <p>{view.note}</p>}
      {view.offered.map((line) => (
        <Offered key={line.key} line={line} disabled={busy} onToggle={() => toggle(line.key)} />
      ))}
      {view.total !== null && <p className="stats__repair-total">{view.total}</p>}
      {view.totalNote !== null && <p>{view.totalNote}</p>}
      <div className="stats__repair-actions">
        {view.offered.length > 0 && (
          <>
            <button type="button" className="form__create" disabled={busy || view.total === null} onClick={() => void feed.apply(picksOf(ticked()))}>
              {REPAIR.apply}
            </button>
            <button type="button" className="form__cancel" disabled={busy || view.total === null} onClick={() => void feed.keep(ticked())}>
              {REPAIR.keep}
            </button>
          </>
        )}
        <button type="button" className="form__cancel" onClick={onClose}>
          {REPAIR.close}
        </button>
      </div>
      {view.decided.length > 0 && (
        <>
          <h3>{REPAIR.decided}</h3>
          {view.decided.map((line) => (
            <Decided
              key={line.id}
              line={line}
              disabled={busy}
              onAct={() => void (line.action.undoes ? feed.undo([line.id]) : feed.apply([{ kind: "decided", id: line.id }]))}
            />
          ))}
        </>
      )}
      {view.unchecked.length > 0 && (
        <>
          <h3>{REPAIR.unchecked}</h3>
          <ul>
            {view.unchecked.map((text) => (
              <li key={text}>{text}</li>
            ))}
          </ul>
        </>
      )}
    </section>
  );
}

function Offered({ line, disabled, onToggle }: { line: OfferedView; disabled: boolean; onToggle(): void }) {
  return (
    <div className="stats__repair-line">
      <label title={line.title}>
        <input type="checkbox" checked={line.ticked} disabled={disabled} onChange={onToggle} />
        <b>{line.name}</b>
        <span>{line.about}</span>
      </label>
      <table>
        <thead>
          <tr>
            {REPAIR.columns.map((column) => (
              <th key={column} scope="col">
                {column}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {line.classes.map((of) => (
            <tr key={of.label}>
              <th scope="row">{of.label}</th>
              <td>{of.now}</td>
              <td>{of.after}</td>
              <td>{of.less}</td>
            </tr>
          ))}
        </tbody>
      </table>
      <p>
        {line.why}
        {line.cost !== null && <b>{line.cost}</b>}
      </p>
    </div>
  );
}

function Decided({ line, disabled, onAct }: { line: DecidedView; disabled: boolean; onAct(): void }) {
  return (
    <div className="stats__repair-decided">
      <span title={line.title}>
        <b>{line.name}</b> {line.about}
      </span>
      <span>{line.amount}</span>
      <span>{line.state}</span>
      <button type="button" className="form__cancel" disabled={disabled} onClick={onAct}>
        {line.action.label}
      </button>
    </div>
  );
}

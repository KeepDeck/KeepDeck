import { useMemo, useState } from "react";
import { DisclosureChevron } from "@keepdeck/ui-kit/DisclosureChevron";
import { VirtualList } from "@keepdeck/ui-kit/VirtualList";
import type { UsageLedger } from "../../domain/usage/history/ledger";
import type { StatsSessions } from "../../app/useStatsView";
import type { SessionClaimKey } from "../../domain/deck";
import type { StatsDimension } from "../../domain/usage/stats/dimensions";
import type { StatsMeasure } from "../../domain/usage/stats/measure";
import type { TeamHistory } from "../../domain/usage/stats/teams";
import type { StatsPeriod } from "../../domain/usage/stats/period";
import type { WorkspaceIdentity } from "../../domain/usage/workspaceIdentity";
import {
  BREAKDOWN_ROW_ESTIMATE_PX,
  breakdownRowKey,
  breakdownView,
  isBreakdownGroup,
  openGroupOf,
  type BreakdownOrder,
  type BreakdownRowView,
  type ChoicesView,
} from "../../presentation/stats/breakdownView";

/** The Breakdown tab body: one table over any dimension. What it shows is
 * settled in presentation/stats/breakdownView.ts; the group the reader
 * opened is this table's own UI state, the dimension and order are the
 * app-level view's. The table lists every group, and an opened group
 * every session it holds — hundreds of rows — so the rows are windowed (VirtualList), as the tracker's
 * are: a group's sessions unroll under it in the list's own fold, and the
 * opened group stays pinned over them while they scroll. */
export function Breakdown({
  ledger,
  period,
  workspace,
  now,
  colors,
  perModelSince,
  teams,
  sessions,
  dimension,
  order,
  measure,
  onSelectDimension,
  onSelectOrder,
}: {
  /** The ledger view — derived values are keyed on it, not on its array. */
  ledger: UsageLedger;
  period: StatsPeriod;
  workspace: WorkspaceIdentity | null;
  now: number;
  colors: ReadonlyMap<string, string>;
  perModelSince: number | null;
  /** What the session journal says of past sessions' teams. */
  teams: TeamHistory;
  /** Whether a pane holds a session, and bringing it in front. */
  sessions: StatsSessions;
  dimension: StatsDimension;
  order: BreakdownOrder;
  /** What the table counts: money, or tokens less cache reads. */
  measure: StatsMeasure;
  onSelectDimension(dimension: StatsDimension): void;
  onSelectOrder(order: BreakdownOrder): void;
}) {
  const [open, setOpen] = useState<string | null>(null);
  const view = useMemo(
    () =>
      breakdownView(ledger.events, {
        period, now, dimension, order, open, colors, perModelSince, teams, workspace, held: sessions.held, measure,
      }),
    [ledger, period, now, dimension, order, open, colors, perModelSince, teams, workspace, sessions.held, measure],
  );
  return (
    <div className="stats__bd-panel">
      <div className="stats__bd-head">
        <Choices view={view.dimensions} onPick={onSelectDimension} />
        <Choices view={view.orders} onPick={onSelectOrder} />
      </div>
      <div className="stats__bd" role="table">
        <div className="stats__bd-row stats__bd-row--head" role="row">
          <span role="columnheader">{view.columns.name}</span>
          <span role="columnheader">{view.columns.share}</span>
          <span role="columnheader">{view.columns.amount}</span>
          <span role="columnheader">{view.columns.change}</span>
          <span role="columnheader">{view.columns.output}</span>
          <span role="columnheader">{view.columns.last}</span>
          <span role="columnheader" />
        </div>
        <VirtualList
          items={view.rows}
          itemKey={breakdownRowKey}
          estimate={BREAKDOWN_ROW_ESTIMATE_PX}
          className="stats__bd-list"
          role="rowgroup"
          // Only the reader's toggle moves it: a new period or grouping
          // lands still, an opened or closed group folds.
          easeKey={open}
          sticky={{
            className: "stats__bd-pinned",
            height: BREAKDOWN_ROW_ESTIMATE_PX,
            heads: isBreakdownGroup,
            render: (first) => {
              const group = openGroupOf(view.rows, first);
              return group && <Row row={group} pinned onToggle={() => setOpen(group.toggle)} onReveal={sessions.reveal} />;
            },
          }}
          render={(row) => (
            <Row row={row} onToggle={row.opens ? () => setOpen(row.toggle) : undefined} onReveal={sessions.reveal} />
          )}
        />
      </div>
      <div className="stats__bd-notes">
        {view.notes.map((note) => (
          <p key={note} className="stats__coverage">{note}</p>
        ))}
      </div>
    </div>
  );
}

function Choices<T extends string>({ view, onPick }: { view: ChoicesView<T>; onPick(id: T): void }) {
  return (
    <div className="stats__choices" role="group" aria-label={view.label}>
      {view.items.map((item) => (
        <button
          key={item.id}
          type="button"
          className={item.active ? "stats__choices--active" : ""}
          aria-pressed={item.active}
          onClick={() => onPick(item.id)}
        >
          {item.label}
        </button>
      ))}
    </div>
  );
}

/** A row of the table. Pinned, it is a copy over the list's top edge — the
 * pointer's alone: the real row is the one the keyboard and a reader
 * reach. */
function Row({
  row,
  pinned = false,
  onToggle,
  onReveal,
}: {
  row: BreakdownRowView;
  pinned?: boolean;
  onToggle?: () => void;
  onReveal(session: SessionClaimKey): void;
}) {
  const name = (
    <>
      <b>{row.name}</b>
      {row.source !== null && <small>{row.source}</small>}
    </>
  );
  return (
    <div
      className={`stats__bd-row${row.child ? " stats__bd-row--child" : ""}`}
      role="row"
      aria-hidden={pinned || undefined}
    >
      <span className="stats__bd-name" role="cell">
        {onToggle ? (
          <button
            type="button"
            className="stats__bd-toggle"
            aria-expanded={pinned ? undefined : row.open}
            tabIndex={pinned ? -1 : undefined}
            onClick={onToggle}
          >
            <DisclosureChevron open={row.open} />
            {name}
          </button>
        ) : (
          name
        )}
      </span>
      <span className="stats__bd-share" role="cell">
        <span className="stats__bd-track">
          <span className="stats__bd-bar" style={{ width: `${row.width * 100}%` }}>
            {row.split.map((part) => (
              <i key={part.agent} style={{ flexGrow: part.weight, background: part.color }} />
            ))}
          </span>
        </span>
        <em>{row.shareText}</em>
      </span>
      <span className="stats__bd-num" role="cell"><b>{row.amount}</b></span>
      <span className="stats__bd-num" role="cell">
        {row.change && <span className={`stats__change stats__change--${row.change.tone}`}>{row.change.text}</span>}
        {row.noChange}
      </span>
      <span className="stats__bd-num" role="cell">{row.output}</span>
      <span className="stats__bd-num stats__bd-last" role="cell">{row.last}</span>
      <span className="stats__bd-num" role="cell">
        {row.reveal !== null && (
          <button type="button" className="stats__link" onClick={() => row.reveal && onReveal(row.reveal.session)}>
            {row.reveal.label}
          </button>
        )}
      </span>
    </div>
  );
}

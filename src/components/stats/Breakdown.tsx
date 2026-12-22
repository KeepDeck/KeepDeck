import { useCallback, useMemo } from "react";
import { DisclosureChevron } from "@keepdeck/ui-kit/DisclosureChevron";
import { VirtualList } from "@keepdeck/ui-kit/VirtualList";
import type { StatsSessions, StatsView } from "../../app/useStatsView";
import type { SessionClaimKey, TitleAgent } from "../../domain/deck";
import type { UsageReply } from "../../ipc/generated/usage/UsageReply";
import {
  BREAKDOWN_ROW_ESTIMATE_PX,
  breakdownRowKey,
  breakdownView,
  isBreakdownGroup,
  openGroupOf,
  type BreakdownRowView,
  type ChoicesView,
} from "../../presentation/stats/breakdownView";
import { menuOf, openedOf, tableOf, totalsOf } from "../../presentation/stats/usageQuestions";
import type { DeckWorkspace } from "../../presentation/stats/workspaceNames";
import { useWallClock } from "../../ui/useWallClock";

/** The Breakdown tab body: one table over any grouping. What it shows is
 * settled in presentation/stats/breakdownView.ts; the grouping, the order and
 * the group the reader opened are the app-level view's. The table lists every
 * group, and an opened group every session it holds — hundreds of rows — so
 * the rows are windowed (VirtualList), as the tracker's are: a group's
 * sessions unroll under it in the list's own fold, and the opened group stays
 * pinned over them while they scroll. */
export function Breakdown({
  reply,
  view: picked,
  deck,
  agents,
  colors,
  sessions,
}: {
  /** What the core answered last. */
  reply: UsageReply;
  /** What the reader picked, and picking anew. */
  view: Pick<StatsView, "workspace" | "dimension" | "order" | "selectDimension" | "selectOrder" | "selectOpened">;
  /** The deck's workspaces, for their names now. */
  deck: readonly DeckWorkspace[];
  /** The agents, for what each puts in front of its terminal titles. */
  agents: readonly TitleAgent[];
  /** The dialog's series colours (presentation/usagePalette.ts). */
  colors: ReadonlyMap<string, string>;
  /** Whether a pane holds a session, and bringing it in front. */
  sessions: StatsSessions;
}) {
  const { dimension, order, selectOpened } = picked;
  const workspace = picked.workspace?.identity ?? null;
  // Ages go on by this clock while the answer stands.
  const now = useWallClock();
  // Keyed on the answers one by one: a reply that changes none of them keeps
  // them, and no row is drawn again.
  const [totals, table, opened, menu] = [totalsOf(reply), tableOf(reply), openedOf(reply), menuOf(reply)];
  const view = useMemo(
    () =>
      totals && table && menu
        ? breakdownView({ totals, table, opened, menu }, { dimension, order, workspace, deck, agents, colors, now })
        : null,
    [totals, table, opened, menu, dimension, order, workspace, deck, agents, colors, now],
  );
  const { held, reveal } = sessions;
  const row = useCallback(
    (shown: BreakdownRowView) => (
      <Row row={shown} onToggle={shown.opens ? () => selectOpened(shown.toggle) : undefined} held={held} onReveal={reveal} />
    ),
    [selectOpened, held, reveal],
  );
  if (view === null) return null;
  return (
    <div className="stats__bd-panel">
      <div className="stats__bd-head">
        <Choices view={view.dimensions} onPick={picked.selectDimension} />
        <Choices view={view.orders} onPick={picked.selectOrder} />
      </div>
      {view.empty !== null ? (
        <p className="stats__empty">{view.empty}</p>
      ) : (
        <div className="stats__bd" role="table">
          <div className="stats__bd-row stats__bd-row--head" role="row">
            <span role="columnheader">{view.columns.name}</span>
            <span role="columnheader">{view.columns.share}</span>
            <span role="columnheader">{view.columns.amount}</span>
            <span role="columnheader">{view.columns.cacheReads}</span>
            <span role="columnheader">{view.columns.change}</span>
            <span role="columnheader">{view.columns.output}</span>
            <span role="columnheader">{view.columns.last}</span>
            <span role="columnheader" />
          </div>
          <VirtualList
            key={view.grouping}
            items={view.rows}
            itemKey={breakdownRowKey}
            estimate={BREAKDOWN_ROW_ESTIMATE_PX}
            className="stats__bd-list"
            role="rowgroup"
            // The group whose sessions are here, not the one clicked: they
            // come with the next answer, and nothing folds before them.
            easeKey={view.opened}
            sticky={{
              className: "stats__bd-pinned",
              height: BREAKDOWN_ROW_ESTIMATE_PX,
              heads: isBreakdownGroup,
              render: (first) => {
                const group = openGroupOf(view.rows, first);
                return group && <Row row={group} pinned onToggle={() => selectOpened(group.toggle)} held={held} onReveal={reveal} />;
              },
            }}
            render={row}
          />
        </div>
      )}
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
          disabled={item.disabled}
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
  held,
  onReveal,
}: {
  row: BreakdownRowView;
  pinned?: boolean;
  onToggle?: () => void;
  /** Whether a pane holds the session: asked as the row is drawn. */
  held(session: SessionClaimKey): boolean;
  onReveal(session: SessionClaimKey): void;
}) {
  const door = row.reveal !== null && held(row.reveal.session) ? row.reveal : null;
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
      <span className="stats__bd-num" role="cell">{row.cacheReads}</span>
      <span className="stats__bd-num" role="cell">
        {row.change && <span className={`stats__change stats__change--${row.change.tone}`}>{row.change.text}</span>}
        {row.noChange}
      </span>
      <span className="stats__bd-num" role="cell">{row.output}</span>
      <span className="stats__bd-num stats__bd-last" role="cell">{row.last}</span>
      <span className="stats__bd-num" role="cell">
        {door !== null && (
          <button type="button" className="stats__link" onClick={() => onReveal(door.session)}>
            {door.label}
          </button>
        )}
      </span>
    </div>
  );
}

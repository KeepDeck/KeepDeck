import { headingAt } from "@keepdeck/ui-kit/listHeading";
import { formatAge, formatLocalDay } from "../format";
import { formatShare, formatTokens } from "../usage/format";
import type { UsageRow } from "../../domain/usage/history/event";
import { dimensionKey, type StatsDimension } from "../../domain/usage/stats/dimensions";
import { earliestOccurredAt } from "../../domain/usage/history/ledger";
import { breakdown, rowsIn, rowsOf, statsTotals, type BreakdownRow } from "../../domain/usage/stats/fold";
import type { StatsMeasure } from "../../domain/usage/stats/measure";
import { statsSpans, type StatsPeriod } from "../../domain/usage/stats/period";
import { seriesColorFor } from "../usagePalette";
import { changeView, displayAmount, measureNote, type ChangeView } from "./statsMeasures";
import type { SessionClaimKey } from "../../domain/deck";
import type { WorkspaceIdentity } from "../../domain/usage/workspaceIdentity";
import { teamProvenance, type TeamHistory, type TeamProvenance } from "../../domain/usage/stats/teams";
import { agentName, modelNames, sessionName, teamName, workspaceName, type GroupName } from "./statsNames";

/**
 * The Breakdown tab, settled: one table, any dimension, in the reader's
 * measure, each group against the same group in the days just before; a
 * group opens into its sessions, listed right under it in the table's one
 * list of rows.
 * The component renders the rows and emits the reader's picks.
 */

/** How the table is ordered: by its amount in the measure, or by how much
 * that moved. */
export type BreakdownOrder = "amount" | "change";

/** How Breakdown groups and orders until the reader picks otherwise: by
 * workspace, the biggest first. */
export const DEFAULT_BREAKDOWN_DIMENSION: StatsDimension = "workspace";
export const DEFAULT_BREAKDOWN_ORDER: BreakdownOrder = "amount";

/** Exhaustive: a new dimension names itself or fails to compile. */
export const DIMENSION_LABELS: Record<StatsDimension, string> = {
  workspace: "Workspace",
  team: "Team",
  agent: "Agent",
  model: "Model",
  session: "Session",
};
const DIMENSIONS: readonly StatsDimension[] = ["workspace", "team", "agent", "model", "session"];
/** Inside one picked workspace a group per workspace would only repeat the
 * scope: one row, to be opened for what it holds. */
const DIMENSIONS_IN_WORKSPACE = DIMENSIONS.filter((id) => id !== "workspace");

/** Said under team groups: history booked before teams were recorded has
 * its teams inferred, and the rows say so. */
const TEAM_NOTE =
  "Teams of usage booked before teams were recorded are inferred from the session journal or the worktree branch, and marked so.";
const ORDER_LABELS: Record<StatsMeasure, Record<BreakdownOrder, string>> = {
  spend: { amount: "By cost", change: "By change" },
  tokens: { amount: "By tokens", change: "By change" },
};
/** The amount column's heading, by measure. */
const AMOUNT_COLUMNS: Record<StatsMeasure, string> = { spend: "Cost", tokens: "Tokens" };

/** A row's height: 38px of content, 5px of padding above and below, a 1px
 * rule — the list's first-paint guess, and the room the pinned group
 * covers. */
export const BREAKDOWN_ROW_ESTIMATE_PX = 49;

export interface BreakdownRowView extends GroupName {
  /** The row's identity in the table: its group's key, or — for a session
   * under an opened group — the group's and the session's together. */
  key: string;
  /** A session listed under its opened group. */
  child: boolean;
  /** The bar's length, 0–1, relative to the widest share in its own list —
   * the groups', or an opened group's sessions', each share taken of that
   * list's total as its percentage is. */
  width: number;
  shareText: string;
  /** The bar, split by agent — weights, not widths. */
  split: { agent: string; color: string; weight: number }[];
  amount: string;
  /** Null under a session of an opened group. */
  change: ChangeView | null;
  /** Said when there is no change to show for a group that could have one. */
  noChange: string | null;
  output: string;
  last: string;
  /** A session a pane still holds: the door to that pane. */
  reveal: { session: SessionClaimKey; label: string } | null;
  /** Whether the row opens into its sessions, whether it is open, and
   * which group is open once it is clicked — none, if it was this one. */
  opens: boolean;
  open: boolean;
  toggle: string | null;
}

/** A row's identity, for the list that windows the table. */
export function breakdownRowKey(row: BreakdownRowView): string {
  return row.key;
}

/** Whether a row starts a group — the next one, reaching the top, pushes
 * the pinned group out. */
export function isBreakdownGroup(row: BreakdownRowView): boolean {
  return !row.child;
}

/** The opened group the row at `index` belongs to — what stays pinned over
 * the table while its sessions scroll under it. Null under a group that is
 * not open, or before any group. */
export function openGroupOf(rows: readonly BreakdownRowView[], index: number): BreakdownRowView | null {
  const group = headingAt(rows, index, isBreakdownGroup);
  return group?.open ? group : null;
}

/** One row of choices: what it picks, and each choice. */
export interface ChoicesView<T extends string> {
  label: string;
  items: { id: T; label: string; active: boolean }[];
}

export interface BreakdownView {
  dimensions: ChoicesView<StatsDimension>;
  orders: ChoicesView<BreakdownOrder>;
  columns: { name: string; share: string; amount: string; change: string; output: string; last: string };
  rows: BreakdownRowView[];
  notes: string[];
}

export function breakdownView(
  rows: readonly UsageRow[],
  input: {
    period: StatsPeriod;
    now: number;
    /** The reader's pick. By workspace inside one workspace shows that
     * workspace's sessions; the pick itself stands for when the scope goes. */
    dimension: StatsDimension;
    order: BreakdownOrder;
    /** The group the reader opened, if any. */
    open: string | null;
    colors: ReadonlyMap<string, string>;
    perModelSince: number | null;
    /** What the session journal says about teams. */
    teams: TeamHistory;
    /** The workspace the reader narrowed to, or null for every one. */
    workspace: WorkspaceIdentity | null;
    /** Whether a pane still holds a session. */
    held(session: SessionClaimKey): boolean;
    measure: StatsMeasure;
  },
): BreakdownView {
  const { period, now, order, open, colors, teams, measure } = input;
  const dimensions = input.workspace === null ? DIMENSIONS : DIMENSIONS_IN_WORKSPACE;
  const dimension = dimensions.includes(input.dimension) ? input.dimension : "session";
  const scoped = rowsOf(rows, input.workspace);
  const spans = statsSpans(period, now);
  const current = rowsIn(scoped, spans.current);
  const prior = spans.prior === null ? [] : rowsIn(scoped, spans.prior);
  const keyOf = (row: UsageRow) => dimensionKey(dimension, row, teams);
  // Every group and, under an opened one, every session: the table is where
  // the short lists elsewhere lead, so it folds nothing away.
  const groups = sortGroups(breakdown(current, prior, keyOf, Infinity, measure), order);
  const names = nameGroups(dimension, groups, teams, teamProvenance(current, teams));
  /** A list's rows, each bar measured against the list's own widest; a
   * session's row is keyed under its group's. */
  const listView = (list: readonly BreakdownRow[], nameOf: (group: BreakdownRow) => GroupName, parent: string | null) => {
    const widest = widestShare(list);
    return list.map((group) => rowView(group, nameOf, parent, widest));
  };
  const sessionsOf = (groupKey: string) =>
    listView(
      breakdown(current.filter((row) => keyOf(row) === groupKey), [], (row) => dimensionKey("session", row), Infinity, measure),
      sessionName,
      groupKey,
    );
  const rowView = (
    group: BreakdownRow,
    nameOf: (group: BreakdownRow) => GroupName,
    parent: string | null,
    widest: number,
  ): BreakdownRowView => {
    const child = parent !== null;
    const opens = !child && dimension !== "session";
    const isOpen = opens && group.key === open;
    const comparable = !child && spans.prior !== null;
    // A session row — of the session dimension or under an opened group —
    // opens its pane while a pane still holds it.
    const session = child || dimension === "session"
      ? { agent: group.latest.agent, sessionId: group.latest.sessionId }
      : null;
    return {
      key: parent === null ? group.key : `${parent}\0${group.key}`,
      child,
      ...nameOf(group),
      width: group.share / widest,
      shareText: formatShare(group.share),
      split: Object.keys(group.byAgent)
        .sort()
        .map((agent) => ({ agent, color: seriesColorFor(colors, agent), weight: group.byAgent[agent] ?? 0 })),
      amount: displayAmount(group, measure),
      change: comparable && group.change !== null ? changeView(group.change, measure) : null,
      noChange: comparable && group.change === null ? "—" : null,
      output: formatTokens(group.outputTokens),
      last: formatAge(group.latest.occurredAt, now),
      reveal: session !== null && input.held(session) ? { session, label: "Open ↗" } : null,
      opens,
      open: isOpen,
      toggle: isOpen ? null : group.key,
    };
  };
  const totals = statsTotals(current);
  const modelNote = dimension === "model" ? perModelNote(input.perModelSince, earliestOccurredAt(current), measure) : null;
  return {
    dimensions: {
      label: "Group by",
      items: dimensions.map((id) => ({ id, label: DIMENSION_LABELS[id], active: id === dimension })),
    },
    orders: {
      label: "Order",
      items: (["amount", "change"] as const).map((id) => ({ id, label: ORDER_LABELS[measure][id], active: id === order })),
    },
    columns: {
      name: dimension === "session" ? "Session" : `${DIMENSION_LABELS[dimension]} ▸ Session`,
      share: "Share",
      amount: AMOUNT_COLUMNS[measure],
      change: "vs before",
      output: "Output",
      last: "Last",
    },
    // An opened group's sessions follow it: one list, which the table windows.
    rows: listView(groups, (row) => names.get(row.key) ?? { name: row.key, source: null }, null)
      .flatMap((row) => (row.open ? [row, ...sessionsOf(row.key)] : [row])),
    notes: [
      measureNote(totals, measure),
      ...(modelNote === null ? [] : [modelNote]),
      ...(dimension === "team" && [...teamProvenance(current, teams).values()].some((p) => p !== "recorded") ? [TEAM_NOTE] : []),
    ],
  };
}

/** What a session books under the model it ran on, by measure. */
const BOOKED: Record<StatsMeasure, string> = { spend: "cost", tokens: "tokens" };

/** The note under the model groups when the period reaches back past the
 * ledger's switch to booking per model, or null when it does not: rows on
 * either side of it name models differently, so one model can be listed
 * twice. It names what the table counts — cost, or tokens. */
export function perModelNote(
  perModelSince: number | null,
  firstOccurredAt: number | null,
  measure: StatsMeasure,
): string | null {
  if (perModelSince === null || firstOccurredAt === null) return null;
  if (firstOccurredAt >= perModelSince) return null;
  return (
    `Since ${formatLocalDay(perModelSince, true)}, an agent that reports each model's own ` +
    `tokens is listed by model id, and a session's ${BOOKED[measure]} under the model it ran on. ` +
    "Earlier usage keeps the model names shown at the time."
  );
}

/** The share a list's bars are measured against: its widest own group's.
 * No share in the list exceeds it, so no bar outruns its track. */
function widestShare(list: readonly BreakdownRow[]): number {
  return list.reduce((widest, group) => Math.max(widest, group.share), 1e-9);
}

/** By amount is the fold's own order; by change ranks the biggest rise
 * first, groups with no change after them. */
function sortGroups(groups: BreakdownRow[], order: BreakdownOrder): BreakdownRow[] {
  if (order === "amount") return groups;
  const rank = (group: BreakdownRow) => group.change ?? -Infinity;
  return [...groups].sort((left, right) => rank(right) - rank(left));
}

function nameGroups(
  dimension: StatsDimension,
  groups: readonly BreakdownRow[],
  teams: TeamHistory,
  provenance: ReadonlyMap<string, TeamProvenance>,
): Map<string, GroupName> {
  if (dimension === "model") return modelNames(groups);
  const nameOf = {
    workspace: workspaceName,
    team: (group: BreakdownRow) => teamName(group, teams, provenance.get(group.key)),
    agent: agentName,
    session: sessionName,
  }[dimension];
  return new Map(groups.map((group) => [group.key, nameOf(group)]));
}

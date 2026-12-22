import { headingAt } from "@keepdeck/ui-kit/listHeading";
import type { SessionClaimKey, TitleAgent } from "../../domain/deck";
import type { UsageGroup } from "../../ipc/generated/usage/UsageGroup";
import type { UsageGroupKey } from "../../ipc/generated/usage/UsageGroupKey";
import type { UsageGrouping } from "../../ipc/generated/usage/UsageGrouping";
import type { UsageMeasure } from "../../ipc/generated/usage/UsageMeasure";
import type { UsageSum } from "../../ipc/generated/usage/UsageSum";
import type { WorkspaceIdentity } from "../../ipc/generated/usage/WorkspaceIdentity";
import { formatAge, formatDays } from "../format";
import { formatShare, formatTokens } from "../usage/format";
import { seriesColorFor } from "../usagePalette";
import { noUsageLine } from "./comparisonWords";
import { groupNames } from "./groupNames";
import { partCost } from "./statsCost";
import { changeView, measureNote, sumAmount, type ChangeView } from "./statsMeasures";
import type { GroupName } from "./statsNames";
import { groupId, groupKey, groupKeyId } from "./usageGroups";
import { groupingIn, groupingsIn, type Answered } from "./usageQuestions";
import { workspaceNames, type DeckWorkspace } from "./workspaceNames";

/**
 * The Breakdown tab, settled: one table, any grouping, in the reader's
 * measure, each group against itself in the time before; a group opens into
 * its sessions, listed right under it in the table's one list of rows. It
 * says what the core answered and adds nothing up.
 * The component renders the rows and emits the reader's picks.
 */

/** How the table is ordered: by its amount in the measure, or by how much
 * that moved. */
export type BreakdownOrder = "amount" | "change";

/** How Breakdown groups and orders until the reader picks otherwise: by
 * workspace, the biggest first. */
export const DEFAULT_BREAKDOWN_DIMENSION: UsageGrouping = "workspace";
export const DEFAULT_BREAKDOWN_ORDER: BreakdownOrder = "amount";

/** Exhaustive: a new grouping names itself or fails to compile. */
const DIMENSION_LABELS: Record<UsageGrouping, string> = {
  workspace: "Workspace",
  team: "Team",
  agent: "Agent",
  model: "Model",
  session: "Session",
};

/** Said under team groups: history booked before teams were recorded has
 * its teams inferred, and the rows say so. */
const TEAM_NOTE =
  "Teams of usage booked before teams were recorded are inferred from the session journal or the worktree branch, and marked so.";
const ORDER_LABELS: Record<UsageMeasure, Record<BreakdownOrder, string>> = {
  spend: { amount: "By cost", change: "By change" },
  tokens: { amount: "By tokens", change: "By change" },
};
/** The amount column's heading, by measure. */
const AMOUNT_COLUMNS: Record<UsageMeasure, string> = { spend: "Cost", tokens: "Tokens" };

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
  /** What was read back from the cache: its tokens, or their cost. */
  cacheReads: string;
  /** Null under a session of an opened group. */
  change: ChangeView | null;
  /** Said when there is no change to show for a group that could have one. */
  noChange: string | null;
  output: string;
  last: string;
  /** The door to a session's pane, for as long as one holds it. */
  reveal: { session: SessionClaimKey; label: string } | null;
  /** Whether the row opens into its sessions, whether it is open, and
   * which group is open once it is clicked — none, if it was this one. */
  opens: boolean;
  open: boolean;
  toggle: UsageGroupKey | null;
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
  items: { id: T; label: string; active: boolean; disabled: boolean }[];
}

export interface BreakdownView {
  dimensions: ChoicesView<UsageGrouping>;
  orders: ChoicesView<BreakdownOrder>;
  columns: { name: string; share: string; amount: string; cacheReads: string; change: string; output: string; last: string };
  /** Said in place of the table when the period holds no usage. */
  empty: string | null;
  /** What the rows are groups by: a list of others is another list. */
  grouping: UsageGrouping;
  /** The opened group whose sessions are among the rows. */
  opened: string | null;
  rows: BreakdownRowView[];
  notes: string[];
}

/** What the core answered of the table, all of one reply. */
export interface BreakdownAnswers {
  totals: Answered<"totals">;
  table: Answered<"groups">;
  /** The sessions of the opened group; null while none is open. */
  opened: Answered<"groups"> | null;
  menu: Answered<"menu">;
}

/** The table says what the answers were asked, for the reader may have
 * picked something else since; the choices above it say the pick. */
export function breakdownView(
  { totals, table, opened, menu }: BreakdownAnswers,
  input: {
    /** The reader's picks. By workspace inside one workspace shows that
     * workspace's sessions; the pick itself stands for when the scope goes. */
    dimension: UsageGrouping;
    order: BreakdownOrder;
    workspace: WorkspaceIdentity | null;
    deck: readonly DeckWorkspace[];
    agents: readonly TitleAgent[];
    colors: ReadonlyMap<string, string>;
    /** The reader's clock, by which "last" grows older. */
    now: number;
  },
): BreakdownView {
  const { workspace, deck, agents, colors, now } = input;
  const { measure, span, by } = table.question;
  const { comparable, perModelSince } = table.found;
  const today = totals.last;
  const naming = { workspaces: workspaceNames(menu.found.workspaces.map((line) => line.workspace), deck, today), agents, today };
  const order = comparable ? input.order : "amount";
  const within = opened?.question.within ?? null;
  const openedId = within === null ? null : groupKeyId(within);

  /** A list's rows, each bar measured against the list's own widest; a
   * session's row is keyed under its group's. */
  const listView = (groups: readonly UsageGroup[], parent: string | null): BreakdownRowView[] => {
    const nameOf = groupNames(groups, naming);
    const widest = widestShare(groups);
    return groups.map((group) => {
      const id = groupId(group.of);
      const key = groupKey(group.of);
      const open = key !== null && id === openedId;
      const change = group.comparison?.kind === "changed" ? changeView(group.comparison.by, measure) : null;
      return {
        key: parent === null ? id : `${parent}\0${id}`,
        child: parent !== null,
        ...nameOf(group),
        width: (group.share ?? 0) / widest,
        shareText: group.share === null ? "—" : formatShare(group.share),
        split: group.agents.map(({ agent, amount }) => ({ agent, color: seriesColorFor(colors, agent), weight: amount ?? 0 })),
        amount: sumAmount(group.sum, measure),
        cacheReads: readsAmount(group.sum, measure),
        change,
        noChange: parent === null && comparable && change === null ? "—" : null,
        output: formatTokens(group.sum.classes.output.tokens),
        last: formatAge(group.lastAt, now),
        reveal: group.of.kind === "session" ? { session: { agent: group.of.agent, sessionId: group.of.id }, label: "Open ↗" } : null,
        opens: key !== null,
        open,
        toggle: open ? null : key,
      };
    });
  };

  const active = groupingIn(workspace, input.dimension);
  return {
    dimensions: {
      label: "Group by",
      items: groupingsIn(workspace).map((id) => ({ id, label: DIMENSION_LABELS[id], active: id === active, disabled: false })),
    },
    orders: {
      label: "Order",
      items: (["amount", "change"] as const).map((id) => ({
        id,
        label: ORDER_LABELS[measure][id],
        active: id === order,
        disabled: id === "change" && !comparable,
      })),
    },
    columns: {
      name: by === "session" ? "Session" : `${DIMENSION_LABELS[by]} ▸ Session`,
      share: "Share",
      amount: AMOUNT_COLUMNS[measure],
      cacheReads: "Cache reads",
      change: "vs before",
      output: "Output",
      last: "Last",
    },
    empty: table.used ? null : noUsageLine(span),
    grouping: by,
    opened: openedId,
    // An opened group's sessions follow it: one list, which the table windows.
    rows: listView(inOrder(table.found.groups, order), null)
      .flatMap((row) => (row.open && opened !== null ? [row, ...listView(opened.found.groups, row.key)] : [row])),
    notes: [
      measureNote(totals.found.sum, measure, { cacheReads: true, cacheWrites: totals.found.sum.classes.cacheWrites }),
      ...(perModelSince === null ? [] : [perModelNote(formatDays(perModelSince, perModelSince, "–", today), measure)]),
      ...(table.found.groups.some(({ of }) => of.kind === "team" && of.provenance !== "recorded") ? [TEAM_NOTE] : []),
    ],
  };
}

/** Cache reads in the measure. Where nothing of the group has a known price,
 * not even none of them is free. */
function readsAmount({ all, classes }: UsageSum, measure: UsageMeasure): string {
  if (measure === "tokens") return formatTokens(classes.cacheReads.tokens);
  return all.costUsd === null ? "—" : partCost(classes.cacheReads);
}

/** What a session books under one model, by measure. */
const BOOKED: Record<UsageMeasure, string> = { spend: "cost", tokens: "token count" };

/** Said under the model groups when some of the usage is older than booking
 * per model. */
function perModelNote(day: string, measure: UsageMeasure): string {
  return `Before ${day}, a session's whole ${BOOKED[measure]} is listed under one model, by the name shown at the time.`;
}

/** The share a list's bars are measured against: its widest own group's.
 * No share in the list exceeds it, so no bar outruns its track. */
function widestShare(groups: readonly UsageGroup[]): number {
  return groups.reduce((widest, { share }) => Math.max(widest, share ?? 0), 1e-9);
}

/** The core tells the groups by amount; by change ranks the biggest rise
 * first, groups with no change after them, still by amount. */
function inOrder(groups: readonly UsageGroup[], order: BreakdownOrder): readonly UsageGroup[] {
  if (order === "amount") return groups;
  const rank = ({ comparison }: UsageGroup) => (comparison?.kind === "changed" ? comparison.by : -Infinity);
  return [...groups].sort((left, right) => (rank(left) === rank(right) ? 0 : rank(right) - rank(left)));
}

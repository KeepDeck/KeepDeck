/**
 * What the tray shows, decided apart from the markup that draws it: who is
 * on the shelf, in what order, for what reason — and what the grid says when
 * it is empty.
 *
 * These were an inline cluster in the stage's render: three sources of
 * restore callbacks, a priority between them, a four-step label ladder and a
 * five-branch title, all spelled in JSX and checkable only by rendering. Pure
 * and alone, each is a table. The ACTION is described, not performed — a
 * reason, which the stage turns into the callback it owns (the updateAction
 * precedent): a projection that called the deck would carry the store into
 * every test that wanted to know what the label says.
 *
 * Reasons come from the deck's one reading of the view's hidden lists,
 * `hiddenBy`, never from the lists themselves — so a reason the layout learns
 * to honour reaches the shelf through the same word, and an exhaustive switch
 * in the stage fails to compile until the shelf knows what to do with it.
 * `"maximized"` is added here and here only: the spotlight is not a reason a
 * pane is off the grid (it covers, it does not hide), but the shelf still
 * offers the covered panes back, and their restore is a spotlight switch.
 */
import {
  hiddenBy,
  paneIsSuspended,
  type HideReason,
  type Pane,
  type PaneVisibilityView,
} from "../domain/deck";
import { byCount } from "./countWords";
import {
  needsPerson,
  paneFrame,
  type PaneActivity,
  type StatusFrame,
} from "../domain/status";

export type ShelfReason = HideReason | "maximized";

export interface ShelfEntry {
  paneId: string;
  reason: ShelfReason;
}

export type TrayStateLabel = "Hidden" | "Suspended" | "Minimized";

export interface TrayView {
  /** Pane order, one entry per shelved pane. */
  entries: readonly ShelfEntry[];
  stateLabel: TrayStateLabel;
}

/**
 * The shelf for one workspace.
 *
 * A pane carrying two reasons (minimized by hand, then suspended from the
 * grid) is shelved for the LAST one `hiddenBy` reports — the tray restore —
 * so the suspended pane comes back through the transition that knows how to
 * wake it, not through an unminimize that would leave it stopped.
 */
export function trayView(
  panes: readonly Pane[],
  view: PaneVisibilityView | undefined,
  focusedHere: string | null,
): TrayView {
  const panesShelved = shelved(panes, view, focusedHere);
  return {
    entries: panesShelved.map(({ pane, reason }) => ({ paneId: pane.id, reason })),
    stateLabel: stateLabelOf(panesShelved),
  };
}

/** A shelved pane itself, with its reason — what an entry names by id. */
interface Shelved {
  pane: Pane;
  reason: ShelfReason;
}

/** A chip's reason as the shelf of before named it. */
const SHELF_REASON: Record<TrayReason["kind"], ShelfReason> = {
  behind: "maximized",
  minimized: "minimized",
  suspended: "suspendedTray",
};

/** The shelved panes, in pane order — the chips' one reading of who is on
 * the shelf and why (`onShelf`). */
function shelved(
  panes: readonly Pane[],
  view: PaneVisibilityView | undefined,
  focusedHere: string | null,
): Shelved[] {
  return onShelf(panes, view, focusedHere).map(({ pane, reason }) => ({ pane, reason: SHELF_REASON[reason.kind] }));
}

/** Why an agent is on its team's shelf: behind the member the stage shows
 * alone, by its id — or minimized, or asleep in the tray. */
export type TrayReason = { kind: "behind"; pane: string } | { kind: "minimized" } | { kind: "suspended" };

/** A chip of the shelf: its agent, and why it is there. */
export interface TrayChip {
  paneId: string;
  reason: TrayReason;
}

/** A reason the deck keeps a pane off the grid, as the shelf says it —
 * every one `hiddenBy` reports, so a reason the layout learns to honour does
 * not compile until the shelf has a word for it. */
function hiddenReason(reason: HideReason): TrayReason {
  switch (reason) {
    case "minimized":
      return { kind: "minimized" };
    case "suspendedTray":
      return { kind: "suspended" };
  }
}

/** The members on the shelf with their reasons, in the deck's order. */
function onShelf(
  panes: readonly Pane[],
  view: PaneVisibilityView | undefined,
  maximized: string | null,
): { pane: Pane; reason: TrayReason }[] {
  const out: { pane: Pane; reason: TrayReason }[] = [];
  for (const pane of panes) {
    // On the stage, alone: whatever reason it carries, it is not shelved.
    if (pane.id === maximized) continue;
    const reasons = hiddenBy(view, pane.id);
    if (reasons.length > 0) {
      out.push({ pane, reason: hiddenReason(reasons[reasons.length - 1]) });
    } else if (maximized !== null) {
      out.push({ pane, reason: { kind: "behind", pane: maximized } });
    }
  }
  return out;
}

/**
 * The chips of the open team's shelf, in the order of its places.
 *
 * The member the stage shows alone (`maximized`, the frame's) is never one:
 * it is on the stage. A member off the grid is shelved for the LAST reason
 * `hiddenBy` reports — the tray restore — so a suspended member comes back
 * through the transition that knows how to wake it, not through an
 * unminimize that would leave it stopped. One with no reason, while a
 * maximize is up, is behind it.
 *
 * The order is the team's places (`TeamShape.places`); a member they do not
 * hold comes after the rest, in the deck's order — the deck's order alone
 * while no shape is read (`null`). Nothing of an agent's state moves its
 * chip.
 */
export function trayChips(
  panes: readonly Pane[],
  view: PaneVisibilityView | undefined,
  maximized: string | null,
  places: readonly string[] | null,
): TrayChip[] {
  const chips = onShelf(panes, view, maximized).map(({ pane, reason }) => ({ paneId: pane.id, reason }));
  if (places === null) return chips;
  const at = new Map(places.map((paneId, index) => [paneId, index]));
  const rank = (chip: TrayChip) => at.get(chip.paneId) ?? places.length;
  // A stable sort: the members the places do not hold keep the deck's order.
  return chips.sort((a, b) => rank(a) - rank(b));
}

/** A chip's reason in words, and whether it begins a run. */
export interface TrayRun {
  label: string;
  starts: boolean;
}

/** Whether two chips are on the shelf for one reason: the same kind — and,
 * behind, the same member. */
function sameReason(a: TrayReason, b: TrayReason): boolean {
  return a.kind === "behind" && b.kind === "behind" ? a.pane === b.pane : a.kind === b.kind;
}

/** A reason in words, a member named as its header names it (`nameOf`). */
function reasonWords(reason: TrayReason, nameOf: (paneId: string) => string): string {
  switch (reason.kind) {
    case "behind":
      return `Behind ${nameOf(reason.pane)}:`;
    case "minimized":
      return "Minimized:";
    case "suspended":
      return "Suspended:";
  }
}

/** Each chip's reason in words, and whether it begins a run of chips with
 * the same reason (`sameReason`). The runs follow the places as they stand:
 * where the reasons alternate, each run says its own. */
export function trayRuns(chips: readonly TrayChip[], nameOf: (paneId: string) => string): TrayRun[] {
  return chips.map((chip, i) => ({
    label: reasonWords(chip.reason, nameOf),
    starts: i === 0 || !sameReason(chips[i - 1].reason, chip.reason),
  }));
}

/** The words drawn before chip `i` when the drawing begins at chip `from`:
 * its run's on the run's first chip, and on the first chip drawn — the
 * overflow's first repeats the reason of a run the row began. */
export function trayLabel(runs: readonly TrayRun[], i: number, from: number): string | null {
  return i === from || runs[i].starts ? runs[i].label : null;
}

/** The shelf's words that are not a reason: a chip's act, the overflow's
 * name, and what its trigger says it holds. */
export const TRAY_LABELS = {
  show: "Show",
  overflow: "Hidden agents",
  more: (n: number) => `${n} more ${byCount(n, "agent", "agents")}`,
} as const;

/** The shelf's one word for what it holds. Minimized and suspended agents
 * share one physical shelf, and a mixed shelf is named Hidden rather than
 * mislabeling stopped agents as merely minimized — as is a shelf holding a
 * tray pane that is not actually stopped. */
function stateLabelOf(entries: readonly Shelved[]): TrayStateLabel {
  const suspended = entries.filter((entry) => entry.reason === "suspendedTray");
  const others = entries.length - suspended.length;
  if (suspended.length > 0 && others > 0) return "Hidden";
  if (suspended.some((entry) => !paneIsSuspended(entry.pane))) return "Hidden";
  return suspended.length > 0 ? "Suspended" : "Minimized";
}

/**
 * What the grid says when every pane of the open team is off it — or when
 * the team has nobody on it at all. Meaningful only inside an open team with
 * an empty grid: the stage gates the render on that, and so should any other
 * caller. "They keep running" is only true while none of them is stopped: a
 * team of suspended agents would otherwise be told the opposite of what it
 * is.
 */
export function emptyGridMessage(
  panes: readonly Pane[],
  view: PaneVisibilityView | undefined,
): { title: string; sub: string } {
  // Nobody on the team: not "every agent is…" over an empty set. The team
  // and its directory stay; the person adds someone or lets the card go.
  if (panes.length === 0) {
    return {
      title: "No agents on this team",
      sub: "Add one with “+ Member”, or disband the team from its card",
    };
  }
  // No spotlight on an empty grid: nothing is live to be covered.
  const entries = shelved(panes, view, null);
  const inTray = entries.filter((entry) => entry.reason === "suspendedTray");
  const minimized = entries.length - inTray.length;
  const title =
    inTray.length === panes.length
      ? inTray.every((entry) => paneIsSuspended(entry.pane))
        ? "Every agent on this team is suspended"
        : "Every agent on this team is in the tray"
      : inTray.length > 0 && minimized > 0
        ? "Every agent on this team is hidden"
        : inTray.length > 0
          ? "Every agent on this team is in the tray"
          : "Every agent on this team is minimized";
  const sub =
    inTray.length > 0
      ? "Restore one below to inspect it"
      : "They keep running — restore one below to bring it back";
  return { title, sub };
}

/** What a tray chip says about its agent in words — only when the agent
 * needs a person or has failed: those are the minimized panes nobody is
 * watching. Its state's hue is the chip's frame (`trayChipFrame`). */
export interface TrayChipStatus {
  tone: PaneActivity["state"];
  word: string | null;
}

/** The word for each state that needs a person (`needsPerson` decides
 * which do; a state added above the floor must be given one here). */
const TRAY_WORDS: Partial<Record<PaneActivity["state"], string>> = {
  waiting: "needs you",
  failed: "failed",
};

export function trayChipStatus(
  activity: Pick<PaneActivity, "state"> | undefined,
): TrayChipStatus | null {
  if (!activity) return null;
  return {
    tone: activity.state,
    word: needsPerson(activity.state)
      ? (TRAY_WORDS[activity.state] ?? null)
      : null,
  };
}

/** What a tray entry is called to a screen reader: the act its click does,
 * the agent's title, and where it stands — every agent is on a team. */
export function trayEntryLabel(action: string, title: string, team: { role: string; name: string }): string {
  return `${action} ${title}, ${team.role} on team ${team.name}`;
}

/** The frame a tray chip wears — the ONE mark of its agent's state: the
 * pane's own frame, as an unselected pane that never fills the stage
 * wears it (`paneFrame`), and a dashed, muted one for a stopped agent,
 * which has no activity to frame. */
export function trayChipFrame(
  activity: Pick<PaneActivity, "state"> | undefined,
  stopped: boolean,
): StatusFrame | "stopped" {
  const frame = paneFrame({ activity, selected: false, fullBleed: false });
  return frame === "none" && !activity && stopped ? "stopped" : frame;
}

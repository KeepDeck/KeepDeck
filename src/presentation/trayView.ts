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

/** The shelved panes, in pane order. */
function shelved(
  panes: readonly Pane[],
  view: PaneVisibilityView | undefined,
  focusedHere: string | null,
): Shelved[] {
  const out: Shelved[] = [];
  for (const pane of panes) {
    const reasons = hiddenBy(view, pane.id);
    if (reasons.length > 0) {
      out.push({ pane, reason: reasons[reasons.length - 1] });
    } else if (focusedHere !== null && pane.id !== focusedHere) {
      out.push({ pane, reason: "maximized" });
    }
  }
  return out;
}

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

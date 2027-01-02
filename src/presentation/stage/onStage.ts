/**
 * Who stands on the stage: the members of a team its grid lays out, the one
 * the person's keys go to, and whether a pane is in front of the person.
 *
 * The deck keeps why a pane is off its grid (`hiddenBy`) and which team is
 * open (`stagePanes`); what the stage makes of them is decided here, once.
 * Every reader that asks "who is on the stage" — the frame (`teamAsk`), the
 * shelf, the selection, the keyboard, the dock, the notification probe, the
 * chords, a pointer drag — asks here, so a rule the stage learns is never
 * one a reader forgets.
 *
 * A member hidden by a reason stands on the stage while its grid's
 * spotlight names it — on loan to the maximize: the person's show brought
 * it into the maximize and kept why it was hidden (`showOn`), so the
 * maximize ending puts it back on the shelf for that reason
 * (`flipSpotlightOn`), and Keep on the stage takes the reasons off
 * (`keepOn`). It stands whatever its reasons and however many others
 * stand beside it: the others leaving the grid — minimized, asleep in the
 * tray — never empty the stage around it, and it is then the last, which a
 * minimize refuses (`minimizeRefusal`). Standing so alone (`loneLoan`), its
 * maximize is masked — a grid of one shows none — and the person sees a
 * plain tile: a show, a reveal, a newcomer or an item of the team's shape
 * that stands another member beside it keeps it on the stage first
 * (`settleLoneLoanOn`), so a maximize the person never saw does not spring
 * up only for its end to send the member back to the shelf. One way still
 * empties the stage around it, as today around the last member on a grid:
 * an agent closing the last other member of its team. The deck drops a
 * team of one's spotlight (`closeAgent`), the loan with it, and the member
 * goes back to the shelf for its reasons — its chip under an empty stage,
 * as when an agent closes the last member on the grid while the others
 * are minimized. Its waking takes its tray reason off: asleep only, it is
 * kept; minimized too, it stays on loan. The reasons are the session's —
 * the deck file keeps none — so a loan read back from it is a plain
 * maximize.
 */
import {
  hiddenBy,
  listsPane,
  membersOf,
  resolveFocus,
  stagePanes,
  type Pane,
  type PaneVisibilityView,
  type StageLevelView,
  type Project,
} from "../../domain/deck";

/** Whether its grid's spotlight names `paneId`: one per team, so the
 * maximize of the grid it stands on. */
function spotlit(view: PaneVisibilityView | undefined, paneId: string): boolean {
  return listsPane(view?.focus, paneId);
}

/** Whether `paneId` is on loan to its grid's maximize: hidden by a reason
 * (`hiddenBy`), yet the one its grid's spotlight names — on the stage with
 * why it was hidden kept. */
export function onLoan(view: PaneVisibilityView | undefined, paneId: string): boolean {
  return spotlit(view, paneId) && hiddenBy(view, paneId).length > 0;
}

/** Whether `paneId` is on loan (`onLoan`) to the maximize the stage shows
 * — `maximized`, as its frame says — which Keep on the stage keeps it
 * past. A lone loan's maximize is masked (`loneLoan`): the person sees a
 * plain tile, and no maximize to end. */
export function onShownLoan(view: PaneVisibilityView | undefined, maximized: string | null, paneId: string): boolean {
  return maximized === paneId && onLoan(view, paneId);
}

/** Whether `paneId` stands on its grid: it has no reason to be off it, or
 * it is the one on loan to its maximize (`onLoan`). */
export function standsOnGrid(view: PaneVisibilityView | undefined, paneId: string): boolean {
  return spotlit(view, paneId) || hiddenBy(view, paneId).length === 0;
}

/** The panes on the grid: each that stands on it (`standsOnGrid`). The same
 * array back when nothing is hidden, so a render keyed on it stays put. */
export function visiblePanes(
  panes: Pane[],
  view: PaneVisibilityView | undefined,
): Pane[] {
  const live = panes.filter((pane) => standsOnGrid(view, pane.id));
  return live.length === panes.length ? panes : live;
}

/** The member on loan to `teamId`'s grid's maximize (`onLoan`) while that
 * grid shows no maximize, as the frame reads it (`resolveFocus`) — a grid
 * of one shows none, so the person sees the member as a plain tile — or
 * null. */
export function loneLoan(
  project: Pick<Project, "panes">,
  view: PaneVisibilityView | undefined,
  teamId: string,
): string | null {
  const standing = visiblePanes(membersOf(project, teamId), view);
  const held = standing.find((pane) => onLoan(view, pane.id));
  return held !== undefined && resolveFocus(standing, view?.focus) === null ? held.id : null;
}

/** The panes whose BODY the stage renders: the grid (`visiblePanes`), or
 * the one its maximize shows alone. */
function shownPanes(panes: Pane[], view: PaneVisibilityView | undefined): Pane[] {
  const live = visiblePanes(panes, view);
  const focused = resolveFocus(live, view?.focus);
  return focused === null ? live : live.filter((pane) => pane.id === focused);
}

/** The selection the deck keeps once a transition may have moved who the
 * stage shows (`shownPanes` of `panes`, the open team's): the stored one
 * while it is shown, else the first shown — or none, when none is. A
 * project or a team the person lands on (`landing`) is given the first
 * shown when it had none; anywhere else none stays none. A pane behind a
 * maximize is not shown, so it never keeps the selection over it. */
export function shownSelection(
  panes: Pane[],
  view: PaneVisibilityView | undefined,
  landing: boolean,
): string | undefined {
  const selected = view?.select;
  const shown = shownPanes(panes, view);
  if (shown.some((pane) => pane.id === selected)) return selected;
  return selected === undefined && !landing ? undefined : shown[0]?.id;
}

/** Resolve the pane the UI is actually presenting as selected, among the
 * panes on screen (`shownPanes`): the stored selection while it is one of
 * them, else the first — but only when a suspended-tray transition hid the
 * stored selection, or one unambiguous pane is on screen, as a maximize
 * leaves it: a pane behind the maximize is never the one the keys go to,
 * whatever selection the deck stored. Any other stale selection resolves to
 * none. */
export function resolveSelectedPaneId(
  panes: Pane[],
  view: PaneVisibilityView | undefined,
): string | undefined {
  const shown = shownPanes(panes, view);
  if (shown.some((pane) => pane.id === view?.select)) return view?.select;
  if (view?.suspendedTray?.includes(view.select ?? "") || shown.length === 1) {
    return shown[0]?.id;
  }
  return undefined;
}

/**
 * Whether a pane BODY is rendered (`shownPanes`). Callers own the
 * project/modal/overlay half of visibility; this keeps DeckStage,
 * notifications and dock context on the same pane-placement decision.
 */
export function paneOnScreen(
  panes: Pane[],
  view: PaneVisibilityView | undefined,
  paneId: string,
): boolean {
  return shownPanes(panes, view).some((pane) => pane.id === paneId);
}

/** Whether a pane's BODY is in front of the person on this project's
 * stage: its team is the open one, and it is on that team's grid
 * (`paneOnScreen` over the slice). False at the cards level and for every
 * pane of a team that is not open — the notification probe's half of "on
 * screen"; the project/modal/overlay half is the caller's. */
export function paneInFront(
  project: Pick<Project, "panes" | "teams">,
  view: (StageLevelView & PaneVisibilityView) | undefined,
  paneId: string,
): boolean {
  return paneOnScreen(stagePanes(project, view), view, paneId);
}

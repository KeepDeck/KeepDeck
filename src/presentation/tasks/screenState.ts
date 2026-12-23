/**
 * The dialog's screen as a state machine with no React in it: which
 * team, whether the form or the wide view is up, what is open over the
 * open task, which status group a drag hovers — and every transition
 * between them, with the effects a transition owes the outside (the open
 * task to set, the dialog to close). The hook holds one state and applies
 * what this answers; it decides nothing.
 */
import type { TasksBy } from "../../domain/deck";
import type { BoundSessionRow } from "../../domain/journal";
import type { PlannedAct } from "../../ipc/generated/tasks/PlannedAct";
import type { BoardFacts } from "../../ipc/generated/tasks/BoardFacts";
import type { TaskHead } from "../../ipc/generated/tasks/TaskHead";
import type { TaskStatus } from "../../ipc/generated/tasks/TaskStatus";
import { escapeTarget, selectionAfterClick, type BoardPlace, type TaskFocus } from "./dialogState";
import type { FocusTarget } from "./focusTarget";
import { NO_QUERY, isQuery, queryShowing, sameQuery, withLabel, type Filtered, type FilterChange, type TaskQuery } from "./queryView";
import { LINK_PICK, type LinkAs } from "./linkView";
import type { CardPalette, FilterKind, FormPick } from "./picks";
import type { TaskDetailView, TaskPick } from "./taskDetailView";
import { choiceKey, type ShownTeam, type TeamChoice } from "./teamOnScreen";
import { NOTHING_CHOSEN, showing, type CardShown, type LinkKind, type LinksChoice } from "./linksView";
import { opened, walked, type ReturnPlace, type Trail } from "./trail";
import type { TreeTop } from "./treeView";
import type { RestoreView } from "./words";

/** What opens over the open task, one at a time: a palette to pick from, the
 * window that links it with another, on the kind chosen there now, the copy's confirm (a stray click must not make a task), the transfer:
 * the pick of a team, then its confirm on the team picked, or the transcript
 * of a session the task is named in. */
export type CardLayer =
  | { kind: "palette"; palette: CardPalette }
  | { kind: "link"; as: LinkAs }
  | { kind: "duplicate" }
  | { kind: "transfer"; team: string | null }
  | { kind: "session"; row: BoundSessionRow };

/** What is open on the task `id`, found and not opened: a window of its
 * card, or with null the choice of what to do with it. */
export interface FoundLayer {
  kind: "found";
  id: string;
  layer: CardLayer | null;
  /** The row of the choice that its window was opened by, to go back to. */
  row?: string;
}

/** Where the spotlight was left for a window opened from it: the text that
 * stood in it, and the row. */
export interface SpotlightPlace {
  text: string;
  row: string;
}

/** What a new task was begun as before its form is up: the task it goes
 * under, and the title typed for it in the spotlight, or "". */
export interface NewTaskBegun {
  parent: string | null;
  title: string;
}

/** A new task with nothing said of it yet. */
export const NOTHING_BEGUN: NewTaskBegun = { parent: null, title: "" };

/** What opens over the dialog with no task of its own: a pick of the
 * new-task form, the pick of what the list is narrowed to, of the team
 * whose board is shown, or of the one a new task goes to, the spotlight, with
 * the text it opens on and the row, when it is come back to, or what is
 * done there with a task it found. */
export type BoardLayer = { kind: "form-pick"; pick: FormPick } | { kind: "filter"; only?: FilterKind } | { kind: "team" } | { kind: "new-task-team"; begun: NewTaskBegun } | ({ kind: "spotlight"; text: string } & Partial<Pick<SpotlightPlace, "row">>) | FoundLayer;

/** What is open, and over which task: null for one that is over none. `back`
 * is on one opened from the spotlight: where that was left, to go back to. */
export type OpenLayer = ({ task: string; layer: CardLayer } | { task: null; layer: BoardLayer }) & { back?: SpotlightPlace };

/** The layer as the card draws it: the transfer's team with its name, null
 * while it is being picked. */
export type ShownLayer =
  | Exclude<CardLayer, { kind: "transfer" }>
  | { kind: "transfer"; team: TaskDetailView["transfer"]["options"][number] | null };

export interface ScreenState {
  /** What they picked, a team or all; what is on screen is `teamOnScreen`'s
   * call. */
  chosenTeam: TeamChoice | null;
  /** The new-task form is up. */
  composing: boolean;
  /** The team the form was opened for — read through [`formTeamOf`]. */
  composeTeam: string | null;
  /** The task the form was opened over, given back when it is left; null
   * for none, or once another came on screen by itself. */
  composeOver: string | null;
  /** The task just made, whose card says what to do next, until another
   * opens — read through [`toHandOver`]. */
  made: { id: string; assignee: string | null } | null;
  /** The open task fills the stage. Meaningful only with a task open —
   * read it through [`wideView`]. */
  wide: boolean;
  /** The one thing open over the dialog, and the task it was opened over —
   * read through [`layerOn`], over another task it is not open,
   * [`formPickOn`], [`filterOpen`], [`teamPickOpen`], [`newTaskBegunOn`],
   * [`spotlightText`] and [`foundOn`]. */
  layer: OpenLayer | null;
  /** The status group a task in flight is over. */
  hover: TaskStatus | null;
  /** The open task's activity (its changes) opened under its heading —
   * a reading posture for the dialog's life, kept from task to task. */
  activityOpen: boolean;
  /** What the person chose of a card's links, and that task's uid — read
   * through [`linksOn`]: another card opens as it does by itself. */
  links: { task: string; choice: LinksChoice } | null;
  /** What a card was opened to show, and its task's uid, until it did — read
   * through [`askedOf`]. The card that is open already is asked too. */
  asked: { task: string; show: CardShown } | null;
  /** What the views narrow to, and the list it was set on, a team's or that
   * of all (`choiceKey`) —
   * read through [`queryOn`]: another team's board shows unnarrowed, its
   * labels being its own, however it came on screen (a pick, or a link to
   * one of its tasks). */
  query: TaskQuery;
  queryTeam: string | null;
  /** The status groups shut while the list is narrowed. All start open at each change of the query, and the person's kept
   * folds are not touched. */
  queryFolds: ReadonlySet<string>;
  /** How many times one of these was shut or opened by hand. */
  queryFoldTurns: number;
  /** The task the list by parent starts at, and the list it was chosen in — read
   * through `topOn`: another team's shows all of its own. */
  treeTop: TreeTop | null;
  /** The lines of closed tasks opened in the list by parent, by their keys,
   * of each list (`choiceKey`) — read through [`openedClosedOn`]. */
  openedClosed: ReadonlyMap<string, ReadonlySet<string>>;
  /** The tasks opened, for Back and Forward — read through [`trailWith`]. */
  trail: Trail | null;
  /** The task a step of the walk through the list leads to, until one is on
   * screen: such a stop takes the last step's place. */
  stepTo: string | null;
  /** The open task when it was opened by its name in the list, not by its
   * row: the list stays where the person pressed — read through
   * [`listStays`]. */
  named: string | null;
  /** The task Back or Forward led to, by its uid, and where it was left:
   * until another is on screen, or none. */
  returned: { uid: string; place: ReturnPlace } | null;
  /** The restore's confirm is up: a stray click never replaces the
   * database — only a confirmed one does. */
  restoring: boolean;
}

const NOTHING_SHUT: ReadonlySet<string> = new Set();
const NOTHING_OPENED: ReadonlySet<string> = new Set();

export const INITIAL_SCREEN: ScreenState = {
  chosenTeam: null,
  composing: false,
  composeTeam: null,
  composeOver: null,
  made: null,
  wide: false,
  layer: null,
  hover: null,
  query: NO_QUERY,
  queryTeam: null,
  queryFolds: NOTHING_SHUT,
  queryFoldTurns: 0,
  activityOpen: false,
  links: null,
  asked: null,
  treeTop: null,
  openedClosed: new Map(),
  trail: null,
  stepTo: null,
  named: null,
  returned: null,
  restoring: false,
};

/** The screen a dialog opens on: its choice is what the board starts on
 * (`startingTeam`); null, and the board falls back to the first team. `place`
 * is the one gone back to there (`placeToOpen`): its open task is not the
 * screen's to hold. `kept`: the way through the tasks opened here before, and
 * the task the list by parent started at. */
export function initialScreen(startsOn: TeamChoice | null, place: BoardPlace | null = null, kept: Pick<ScreenState, "trail" | "treeTop"> = { trail: null, treeTop: null }): ScreenState {
  if (place === null) return { ...INITIAL_SCREEN, ...kept, chosenTeam: startsOn };
  return { ...INITIAL_SCREEN, ...kept, chosenTeam: place.shown, wide: place.wide, query: place.query, queryTeam: choiceKey(place.shown) };
}

export type ScreenAction =
  /** A row was clicked, or walked to by a key, a `step`; `open` is the task
   * open now, if any. `from` the card when it was there that the person asked. */
  | { type: "row"; id: string; open: string | null; from?: "card"; step?: true }
  /** A task named in the list, by a sign on a row or in the sign's box, was
   * pressed: it opens, and one that is open stays. `show`: what of its card
   * the press was about. */
  | { type: "open"; task: { id: string; uid: string }; show?: CardShown }
  /** A link on the card of the task `from` was pressed: its task opens, at
   * what the link says to `show` of it. */
  | { type: "follow"; from: string; to: { id: string; uid: string }; show?: CardShown }
  /** The card brought into view what it was opened to show: drawn anew, it
   * does not again. */
  | { type: "cardShows" }
  /** Back or forward along the trail, to its stop `at` (`trailTarget`), left
   * at `place`. */
  | { type: "walk"; at: number; to: { id: string; uid: string }; place: ReturnPlace }
  /** The list stands where Back or Forward led it, or where the person took it
   * on the way: drawn anew it shows the open row, as it does for any other. */
  | { type: "listStands" }
  /** Put the open task away. */
  | { type: "close"; open: string | null }
  /** The form comes up over the task `open`, or over none, for `team`. */
  | { type: "compose"; open: string | null; team: string }
  /** The form is put away; what becomes of its draft is not the screen's. */
  | { type: "leaveCompose" }
  | { type: "toggleWide"; detailOpen: boolean }
  | { type: "narrow" }
  /** Something opens over the dialog, in place of what was. */
  | ({ type: "openLayer" } & OpenLayer)
  | { type: "closeLayer" }
  /** From a window opened there, back to the spotlight; from one of a found
   * task's, first to the choice of what to do with it. */
  | { type: "back" }
  /** The task the dialog shows now, or null, and the teams there are
   * to choose from: what a link, the board or the deck may change, with no
   * act of the person's in the dialog. */
  | { type: "shown"; task: { id: string; uid: string } | null; teams: readonly string[] }
  /** The task `id` is on screen, just asked for: from outside the board, by a
   * system banner, a pane's chip, a number in a terminal, or by an act here,
   * which left nothing over it. `expanded` when its door asked for it so. */
  | { type: "named"; id: string; expanded?: true }
  | { type: "escape"; open: string | null; layerOpen: boolean }
  | { type: "team"; to: TeamChoice }
  | { type: "hover"; status: TaskStatus | null; dragging: boolean }
  /** The activity's heading: shut ⇄ open. */
  | { type: "toggleActivity" }
  /** A line of the links on the card of `task` was pressed: what is chosen
   * now. */
  | { type: "links"; task: string; choice: LinksChoice }
  /** Another kind of link chosen in the window that is open for it. */
  | { type: "linkAs"; as: LinkAs }
  /** The task `task` was linked with `id`, which is in its list `of` from now
   * on. `open` is the task open by then. */
  | { type: "linked"; task: { id: string; uid: string }; open: string | null; of: LinkKind; id: string }
  /** A row's label to narrow to; the one already narrowing widens. */
  | { type: "label"; label: string }
  /** A filter set or taken off by its own control, or from the spotlight:
   * the list is to be seen. */
  | { type: "filter"; by: FilterChange }
  /** What is typed in the search field, or put there from the spotlight to
   * be seen in the list. */
  | { type: "text"; text: string; from?: "spotlight" }
  /** The label and the text both go. */
  | { type: "clearQuery" }
  /** A group (its status), a parent (its uid) or a line of closed tasks (its
   * key) of the narrowed list, shut or opened. */
  | { type: "queryFold"; key: string }
  /** The list by parent is to start at the task `to`, by its uid, or with null
   * to show all. The keyboard goes to the row of `row`, or to the first of its
   * `hosts` that is drawn. */
  | { type: "top"; to: string | null; row: string; hosts: readonly string[] }
  /** A line of closed tasks in the list by parent, opened or shut. */
  | { type: "closedLine"; key: string }
  /** The search field is to have the keyboard, or lets it go. */
  | { type: "find" }
  | { type: "leaveSearch" }
  /** The task sent from the form was made, `assignee`'s or nobody's, under
   * `parent` or none; `typedOn`: the form holds more, typed since. */
  | { type: "created"; id: string; assignee: string | null; parent: string | null; typedOn: boolean }
  /** The task `id` was handed over, asked `from` its card or the window of
   * one found. `open` is the task open by then. */
  | { type: "transferred"; id: string; from: "card" | "found"; open: string | null }
  /** A task made on the board of `team` is to be seen in its list: whatever
   * of the query hides it goes (`queryShowing`). */
  | { type: "show"; team: string; task: Filtered; searched: { text: string; found: boolean | null } }
  /** The restore's button: its confirm comes up. */
  | { type: "askRestore" }
  | { type: "cancelRestore" }
  /** The confirm said yes: the restore runs, the confirm goes. */
  | { type: "confirmRestore" };

export interface ScreenOutcome {
  state: ScreenState;
  /** The task to make the open one — null to open none. Absent: unchanged. */
  focus?: string | null;
  /** Where the keyboard goes. Absent: it is left where it is. */
  focusOn?: FocusTarget;
  /** The whole dialog closes. */
  closeDialog?: true;
  /** The person confirmed the restore: run it. */
  restore?: true;
}

/**
 * The one way in. `onScreen` is what the board shows as the person acts, a
 * team or all of them, null when it shows none: whatever that is becomes
 * their choice
 * from then on, so putting a task away or opening the form never moves
 * the board — a board opened on another team's task by a link used to
 * fall back to the first team the moment the task was put away, and the
 * form on it created into that team. Pinned once, here, before `step`
 * and every transition it delegates to. Only `shown`, `named`, `listStands` and
 * `cardShows` pin nothing: they are no act of the person's on the board.
 */
export function screenReducer(state: ScreenState, action: ScreenAction, onScreen: TeamChoice | null): ScreenOutcome {
  if (action.type === "shown" || action.type === "named" || action.type === "listStands" || action.type === "cardShows") return step(state, action);
  return step(onScreen === null || choiceKey(onScreen) === choiceKey(state.chosenTeam) ? state : { ...state, chosenTeam: onScreen }, action);
}

function step(state: ScreenState, action: ScreenAction): ScreenOutcome {
  switch (action.type) {
    case "row": {
      const focus = selectionAfterClick(action.open, action.id);
      // Put away by its row: the keyboard is the row's.
      if (focus === null) return { ...step({ ...state, named: null }, { type: "close", open: action.open }), focusOn: { at: "row", key: action.id } };
      const focusOn: FocusTarget = action.from === "card" ? { at: "card", id: action.id } : { at: "row", key: action.id };
      return { state: { ...state, composing: false, composeOver: null, layer: null, stepTo: action.step ? action.id : null, named: null }, focus, focusOn };
    }
    case "open": {
      const { task, show } = action;
      return { state: { ...state, ...askedToShow(state, task.uid, show), composing: false, composeOver: null, layer: null, stepTo: null, named: task.id }, focus: task.id, focusOn: { at: "card", id: task.id } };
    }
    case "follow":
      // The open task's own number leads nowhere.
      if (action.to.id === action.from) return { state };
      return { state: { ...state, ...askedToShow(state, action.to.uid, action.show), layer: null, named: null }, focus: action.to.id, focusOn: { at: "card", id: action.to.id } };
    case "walk":
      if (state.trail === null) return { state };
      return {
        state: {
          ...state,
          layer: null,
          named: null,
          trail: walked(state.trail, action.at),
          returned: { uid: action.to.uid, place: action.place },
          asked: null,
          links: action.place.card && { task: action.to.uid, choice: action.place.card.links },
        },
        focus: action.to.id,
        focusOn: { at: "card", id: action.to.id },
      };
    case "cardShows":
      return { state: { ...state, asked: null } };
    case "listStands":
      if (!state.returned?.place.list) return { state };
      return { state: { ...state, returned: { ...state.returned, place: { ...state.returned.place, list: null } } } };
    case "close":
      return {
        // Opened again it opens by itself, as any other: only Back and
        // Forward bring its place.
        state: { ...state, layer: null, links: null, asked: null, wide: false, named: null },
        focus: null,
        focusOn: action.open === null ? { at: "list" } : listStays(state, action.open) ? { at: "pressed" } : { at: "row", key: action.open, staysPut: true },
      };
    case "compose":
      // The form takes the keyboard to its title.
      // Up already, it is still over what it was opened over.
      return { state: { ...state, composing: true, composeTeam: action.team, composeOver: state.composing ? state.composeOver : action.open, layer: null, wide: false }, focus: null, focusOn: { at: "form" } };
    case "leaveCompose": {
      // A pick of the form goes with it.
      const left = { ...state, composing: false, composeOver: null, layer: null };
      const over = state.composeOver;
      return over === null ? { state: left, focusOn: { at: "list" } } : { state: left, focus: over, focusOn: { at: "card", id: over } };
    }
    case "toggleWide":
      // Wide only with a task to fill the stage.
      return { state: { ...state, wide: action.detailOpen ? !state.wide : false } };
    case "narrow":
      return { state: { ...state, wide: false } };
    case "openLayer":
      return { state: { ...state, layer: openedBy(action) } };
    case "back":
      return { state: { ...state, layer: backFrom(state) } };
    case "closeLayer":
      return { state: { ...state, layer: null }, focusOn: { at: "opener" } };
    case "shown": {
      // What was open over another task is gone for good: it does not wait
      // there for the person to come back.
      // Whatever opened the task, it is a stop of the trail from here on, and
      // the one come back to is that no more once another is on screen.
      // The choice of a team goes when there is none left to make, and the
      // form with the team it is for, what is typed in it being kept. And
      // what the form was opened over is not given back in another's place.
      const choiceGoes = (teamPickOpen(state) || newTaskBegunOn(state) !== null) && action.teams.length < 2;
      const formGoes = state.composing && state.chosenTeam?.kind === "all" && state.composeTeam !== null && !action.teams.includes(state.composeTeam);
      if (formGoes) return { state: { ...state, composing: false, composeOver: null, layer: null } };
      const layerGoes = choiceGoes || (state.layer !== null && state.layer.task !== null && state.layer.task !== (action.task?.id ?? null));
      const trail = trailWith(state, action.task);
      const stepped = state.stepTo !== null && action.task !== null;
      const returnGoes = state.returned !== null && state.returned.uid !== action.task?.uid;
      const overGoes = state.composeOver !== null && action.task !== null;
      const madeGoes = state.made !== null && action.task !== null && action.task.id !== state.made.id;
      const namedGoes = state.named !== null && action.task !== null && action.task.id !== state.named;
      const askGoes = state.asked !== null && action.task !== null && action.task.uid !== state.asked.task;
      const linksGo = state.links !== null && action.task !== null && action.task.uid !== state.links.task;
      if (!layerGoes && trail === state.trail && !stepped && !returnGoes && !overGoes && !madeGoes && !namedGoes && !linksGo && !askGoes) return { state };
      return { state: { ...state, links: linksGo ? null : state.links, asked: askGoes ? null : state.asked, made: madeGoes ? null : state.made, named: namedGoes ? null : state.named, layer: layerGoes ? null : state.layer, trail, stepTo: stepped ? null : state.stepTo, returned: returnGoes ? null : state.returned, composeOver: overGoes ? null : state.composeOver } };
    }
    case "named": {
      // The form, or a window of the board, would hide the task they asked
      // for: it gives way, and what is typed in the form is kept. A window of
      // another task's card goes by `shown`.
      const covered = state.composing || state.layer?.task === null;
      const seen: ScreenState = covered ? { ...state, composing: false, composeOver: null, layer: null } : state;
      // The list goes, and the keyboard with it. The task is made the open one
      // anew: how its door asked for it is said no more.
      if (action.expanded) return { state: { ...seen, wide: true }, focus: action.id, focusOn: { at: "card", id: action.id, staysIn: true } };
      return covered ? { state: seen, focusOn: { at: "card", id: action.id } } : { state };
    }
    case "escape":
      switch (escapeTarget({ composing: state.composing, layerOpen: action.layerOpen, wide: state.wide, detailOpen: action.open !== null, narrowed: isQuery(queryOn(state, choiceKey(state.chosenTeam))) })) {
        case "form":
          return step(state, { type: "leaveCompose" });
        case "layer":
          return step(state, { type: "closeLayer" });
        case "wide":
          return step(state, { type: "narrow" });
        case "detail":
          return step(state, { type: "close", open: action.open });
        case "query":
          return step(state, { type: "clearQuery" });
        case "dialog":
          return { state, closeDialog: true };
      }
      break;
    case "team":
      // Another team's board: whatever was open belongs to the old one.
      // The form that is up goes with the person to a team, and stays for it
      // when all are shown next.
      return { state: { ...state, chosenTeam: action.to, composeTeam: action.to.kind === "team" ? action.to.id : state.composeTeam, composeOver: null, layer: null, links: null, asked: null, wide: false, named: null }, focus: null };
    case "hover":
      // Only a task in flight has a group under it.
      return { state: { ...state, hover: action.dragging ? action.status : null } };
    case "created": {
      // An answer that comes late moves nobody: they left the form, or type
      // the next task in it.
      if (!state.composing || action.typedOn) return { state };
      // Made under the task whose card the form was opened over, they are
      // still at that one; any other task opens.
      const opens = action.parent !== null && action.parent === state.composeOver ? action.parent : action.id;
      // The parent's card has its own to say; the task's says what comes next.
      return { state: { ...state, composing: false, composeOver: null, made: opens === action.id ? { id: action.id, assignee: action.assignee } : null, layer: null, wide: false }, focus: opens, focusOn: { at: "card", id: opens } };
    }
    case "transferred": {
      // Late, it closes only what it was asked from: the person may be in
      // another by then.
      if (action.from === "card") return action.open === action.id ? step(state, { type: "close", open: action.id }) : { state };
      const found = foundOn(state);
      return found?.id === action.id && found.layer?.kind === "transfer" ? step(state, { type: "closeLayer" }) : { state };
    }
    case "show": {
      // Only the list on screen, and only when the task is one of its: a
      // filter set on another is not touched unseen.
      const listsIt = state.chosenTeam?.kind === "all" || state.chosenTeam?.id === action.team;
      if (!listsIt || state.queryTeam !== choiceKey(state.chosenTeam)) return { state };
      const query = queryShowing(state.query, action.task, action.searched);
      return { state: sameQuery(query, state.query) ? state : { ...state, query, queryFolds: NOTHING_SHUT } };
    }
    case "toggleActivity":
      return { state: { ...state, activityOpen: !state.activityOpen } };
    case "links":
      return { state: { ...state, links: { task: action.task, choice: action.choice } } };
    case "linkAs":
      return { state: { ...state, layer: linkingAs(state.layer, action.as) } };
    case "linked":
      // Late, it leaves the card they are at by then as it is.
      if (action.open !== action.task.id) return { state };
      return { state: { ...state, ...askedToShow(state, action.task.uid, { kind: "links", of: action.of, id: action.id }) } };
    case "label":
      return { state: asking(state, withLabel(queryOn(state, choiceKey(state.chosenTeam)), action.label)) };
    case "filter":
      return { state: { ...asking(state, { ...queryOn(state, choiceKey(state.chosenTeam)), ...action.by }), ...LIST_IN_SIGHT }, focusOn: { at: "filter" } };
    case "text": {
      const narrowed = asking(state, { ...queryOn(state, choiceKey(state.chosenTeam)), text: action.text });
      return action.from === "spotlight" ? { state: { ...narrowed, ...LIST_IN_SIGHT }, focusOn: { at: "list" } } : { state: narrowed };
    }
    case "clearQuery":
      return { state: asking(state, NO_QUERY), focusOn: { at: "list" } };
    case "queryFold":
      return { state: { ...state, queryFolds: toggled(state.queryFolds, action.key), queryFoldTurns: state.queryFoldTurns + 1 } };
    case "top": {
      const list = choiceKey(state.chosenTeam);
      return { state: { ...state, treeTop: action.to === null || list === null ? null : { list, uid: action.to } }, focusOn: { at: "row", key: action.row, hosts: action.hosts } };
    }
    case "closedLine": {
      const list = choiceKey(state.chosenTeam);
      if (list === null) return { state };
      return { state: { ...state, openedClosed: new Map(state.openedClosed).set(list, toggled(openedClosedOn(state, list), action.key)) } };
    }
    case "find":
      // The form has the head under it. A wide card has too, and narrows.
      return state.composing ? { state } : { state: { ...state, wide: false }, focusOn: { at: "search" } };
    case "leaveSearch":
      // Another object, though nothing in it changed: the keyboard is given
      // as the dialog is drawn again.
      return { state: { ...state }, focusOn: { at: "list" } };
    case "askRestore":
      return { state: { ...state, restoring: true } };
    case "cancelRestore":
      return { state: { ...state, restoring: false }, focusOn: { at: "opener" } };
    case "confirmRestore":
      // Only a confirm that is up says yes.
      // The button that asked goes with the need for it.
      return state.restoring ? { state: { ...state, restoring: false }, restore: true, focusOn: { at: "list" } } : { state };
  }
  return { state };
}

function toggled(keys: ReadonlySet<string>, key: string): ReadonlySet<string> {
  const next = new Set(keys);
  if (!next.delete(key)) next.add(key);
  return next;
}

function openedBy({ back, ...opened }: Extract<ScreenAction, { type: "openLayer" }>): OpenLayer {
  const layer: OpenLayer = opened.task === null ? { task: null, layer: opened.layer } : { task: opened.task, layer: opened.layer };
  return back === undefined ? layer : { ...layer, back };
}

/** `open` on another kind of link, wherever its window was opened from; as it
 * is when it is another window. */
function linkingAs(open: OpenLayer | null, as: LinkAs): OpenLayer | null {
  if (open === null) return null;
  if (open.task !== null) return open.layer.kind === "link" ? { ...open, layer: { kind: "link", as } } : open;
  return open.layer.kind === "found" && open.layer.layer?.kind === "link" ? { ...open, layer: { ...open.layer, layer: { kind: "link", as } } } : open;
}

/** Nothing over the list: no form, no window, no wide card. */
const LIST_IN_SIGHT = { composing: false, composeOver: null, layer: null, wide: false } as const;

/** What a step leads back to; what is open stays when it is none. */
function backFrom(state: ScreenState): OpenLayer | null {
  const back = state.layer?.back;
  if (back === undefined) return state.layer;
  const found = foundOn(state);
  if (found !== null && found.layer !== null) return { task: null, layer: { ...found, layer: null }, back };
  return { task: null, layer: { kind: "spotlight", ...back } };
}

/** The board on screen narrowed by `query`, with nothing shut in it. */
function asking(state: ScreenState, query: TaskQuery): ScreenState {
  return { ...state, query, queryTeam: choiceKey(state.chosenTeam), queryFolds: NOTHING_SHUT };
}

/** Whether the open task was just made and nobody was told of it: not once it
 * is past the statuses a task is made in, nor once it went to another than
 * it was made for — whoever did that knows of it. */
export function toHandOver(state: Pick<ScreenState, "made">, open: Pick<TaskHead, "id" | "assignee" | "status"> | null, facts: Pick<BoardFacts, "createStatuses">): boolean {
  return open !== null && state.made?.id === open.id && open.assignee === state.made.assignee && facts.createStatuses.includes(open.status);
}

/** The query the list `key` (`choiceKey`) shows: the one set on it, or none
 * — a filter set on another team's board does not follow to this one, nor
 * from a team's to all of them. */
export function queryOn(state: Pick<ScreenState, "query" | "queryTeam">, key: string | null): TaskQuery {
  return state.queryTeam === key ? state.query : NO_QUERY;
}

/** The lines of closed tasks opened in the list `key` (`choiceKey`): the one
 * of the tasks under nothing has the same key in every list. */
export function openedClosedOn({ openedClosed }: Pick<ScreenState, "openedClosed">, key: string | null): ReadonlySet<string> {
  return (key === null ? undefined : openedClosed.get(key)) ?? NOTHING_OPENED;
}

/** What the list drawn is known by where one is told from another: whose tasks
 * it has (`key`, a `choiceKey`), by what they are grouped, and the task it
 * starts at. By status there is no such task. */
export function listName(key: string, by: TasksBy, top: string | null): string {
  return by === "status" ? `${key} status` : `${key} parent ${top ?? ""}`;
}

/** The team the form's task is put on, of those `shown`: the one on screen,
 * and among all the one the form was opened for. */
export function formTeamOf(state: Pick<ScreenState, "composeTeam">, shown: readonly ShownTeam[]): ShownTeam | null {
  if (shown.length === 1) return shown[0];
  return shown.find((team) => team.id === state.composeTeam) ?? null;
}

/** What is chosen of the links on the card of the task `uid`. */
export function linksOn(state: Pick<ScreenState, "links">, uid: string | null): LinksChoice {
  return state.links !== null && state.links.task === uid ? state.links.choice : NOTHING_CHOSEN;
}

/** What the card of the task `uid` was opened to show and has not yet. */
export function askedOf(state: Pick<ScreenState, "asked">, uid: string | null): CardShown | null {
  return state.asked !== null && state.asked.task === uid ? state.asked.show : null;
}

/** The card of the task `uid` opened to `show` something, or nothing of its
 * own. A list of its links is chosen by that, what else is unfolded staying
 * so. */
function askedToShow(state: ScreenState, uid: string, show: CardShown | undefined): Partial<ScreenState> {
  if (show === undefined) return { asked: null };
  const asked = { task: uid, show };
  return show.kind === "links" ? { asked, links: { task: uid, choice: showing(linksOn(state, uid), show.of, show.id) } } : { asked };
}

/** The trail with the task on screen in it: known as the task is drawn, a
 * moment before the state holds it. */
export function trailWith(state: Pick<ScreenState, "trail" | "stepTo">, task: { id: string; uid: string } | null): Trail | null {
  return opened(state.trail, task?.uid ?? null, task !== null && task.id === state.stepTo);
}

/** Whether the list stays where it is with the task `open` on screen, in
 * place of going to its row: the person pressed its name there. */
export function listStays(state: Pick<ScreenState, "named">, open: string | null): boolean {
  return open !== null && state.named === open;
}

/** Where the task `uid` on screen is come back to; null when it is not. */
export function returnedTo(state: Pick<ScreenState, "returned">, uid: string | null): ReturnPlace | null {
  return state.returned !== null && state.returned.uid === uid ? state.returned.place : null;
}

/** What is open over the task on screen, as its card draws it: what was
 * opened over this very task, and a transfer only while the team picked is
 * one the task may still go to. */
export function layerOn(state: Pick<ScreenState, "layer">, detail: Pick<TaskDetailView, "id" | "transfer" | "linkKinds"> | null): ShownLayer | null {
  if (state.layer === null || state.layer.task === null || state.layer.task !== detail?.id) return null;
  return shownLayer(state.layer.layer, detail);
}

/** `layer` as it is drawn over the task `detail`. A kind of link the task
 * cannot have gives way to the one it can. */
export function shownLayer(layer: CardLayer, detail: Pick<TaskDetailView, "transfer" | "linkKinds">): ShownLayer | null {
  if (layer.kind === "link") {
    const can = detail.linkKinds.filter((kind) => kind.refusal === null);
    return can.length === 0 || can.some((kind) => kind.value === layer.as) ? layer : { kind: "link", as: can[0].value };
  }
  if (layer.kind !== "transfer") return layer;
  if (layer.team === null) return detail.transfer.options.length === 0 ? null : { kind: "transfer", team: null };
  const team = detail.transfer.options.find((option) => option.value === layer.team);
  return team ? { kind: "transfer", team } : null;
}

/** The act a confirm that is up asks about: what its plan is read for. */
export function plannedAct(layer: ShownLayer | null): PlannedAct | null {
  if (layer?.kind === "duplicate") return "copy";
  return layer?.kind === "transfer" && layer.team !== null ? "transfer" : null;
}

/** The pickers `layer` shows: what their rows are read for. The same list for
 * the same layer. */
export function wantedPicks(layer: ShownLayer | null): readonly TaskPick[] {
  if (layer?.kind === "link") return ONE_PICK[LINK_PICK[layer.as]];
  return layer?.kind === "palette" && layer.palette === "blocks" ? ONE_PICK.blocks : NO_PICKS;
}

const NO_PICKS: readonly TaskPick[] = [];
const ONE_PICK: Record<TaskPick, readonly TaskPick[]> = { parent: ["parent"], subtask: ["subtask"], "blocked-by": ["blocked-by"], blocks: ["blocks"] };

/** The pick open over the new-task form, while the form is up. */
export function formPickOn(state: Pick<ScreenState, "layer" | "composing">): FormPick | null {
  const open = state.layer?.task === null ? state.layer.layer : null;
  return state.composing && open?.kind === "form-pick" ? open.pick : null;
}

/** The filters the pick that is open offers: one kind, or with null those
 * not set yet. Undefined while it is not open. */
export function filterOpen(state: Pick<ScreenState, "layer">): FilterKind | null | undefined {
  return state.layer?.task === null && state.layer.layer.kind === "filter" ? (state.layer.layer.only ?? null) : undefined;
}

/** Whether the choice of a team is open. */
export function teamPickOpen(state: Pick<ScreenState, "layer">): boolean {
  return state.layer?.task === null && state.layer.layer.kind === "team";
}

/** What the new task was begun as, while its team is being chosen; else
 * null. */
export function newTaskBegunOn(state: Pick<ScreenState, "layer">): NewTaskBegun | null {
  return state.layer?.task === null && state.layer.layer.kind === "new-task-team" ? state.layer.layer.begun : null;
}

/** The text the spotlight opens on, while it is open; else null. */
export function spotlightText(state: Pick<ScreenState, "layer">): string | null {
  return state.layer?.task === null && state.layer.layer.kind === "spotlight" ? state.layer.layer.text : null;
}

/** The row the spotlight is come back to on; null when it opened anew. */
export function spotlightRow(state: Pick<ScreenState, "layer">): string | null {
  return (state.layer?.task === null && state.layer.layer.kind === "spotlight" && state.layer.layer.row) || null;
}

/** What is open on a task found and not opened, or null. */
export function foundOn(state: Pick<ScreenState, "layer">): FoundLayer | null {
  return state.layer?.task === null && state.layer.layer.kind === "found" ? state.layer.layer : null;
}

/** Whether what is open was opened from the spotlight. */
export function isStep(state: Pick<ScreenState, "layer">): boolean {
  return state.layer?.back !== undefined;
}

/** Whether a window stands over the dialog, over `detail`, the task on
 * screen, or over `found`, one not opened: Escape is its own then. */
export function layerOpen(
  state: Pick<ScreenState, "layer" | "composing">,
  detail: Pick<TaskDetailView, "id" | "transfer" | "linkKinds"> | null,
  found: Pick<TaskDetailView, "transfer" | "linkKinds"> | null,
): boolean {
  if (state.layer?.task !== null) return layerOn(state, detail) !== null;
  const { layer } = state.layer;
  if (layer.kind === "found") return found !== null && (layer.layer === null || shownLayer(layer.layer, found) !== null);
  return layer.kind !== "form-pick" || formPickOn(state) !== null;
}

/** The restore's confirm to show: the offer, while it is asked about —
 * and none once the database needs no restore, asked or not. */
export function restoreConfirm(state: Pick<ScreenState, "restoring">, offer: RestoreView | null): RestoreView | null {
  return state.restoring ? offer : null;
}

/** Whether J / K and the arrows walk the list: never while the new-task form is up —
 * its controls have the keys, a field or not. */
export function walksRows(state: Pick<ScreenState, "composing">): boolean {
  return !state.composing;
}

/** Whether the stage shows the open task wide: the flag, or the door that
 * asks for the task so (`asked`), and a task. The door is heard before `named`
 * is, so no frame shows the list first. */
export function wideView(state: ScreenState, detailOpen: boolean, asked: TaskFocus | null): boolean {
  return (state.wide || asked?.expanded === true) && detailOpen;
}

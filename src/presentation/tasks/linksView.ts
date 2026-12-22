/**
 * What the open card says of the tasks it is linked to, over its brief: a line
 * of the kinds there are, each with its count, and the list of the one that is
 * open. Which that is, what of it is folded, its order and its words are here.
 */
import type { Links } from "../../ipc/generated/tasks/Links";
import type { TaskStatus } from "../../ipc/generated/tasks/TaskStatus";
import type { TaskView } from "../../ipc/generated/tasks/TaskView";
import type { StatusRingProps } from "@keepdeck/ui-kit/StatusRing";
import { headsOf, viewsOf, type HeldBoard } from "./boardView";
import type { PaletteKind } from "./picks";
import { byGroupThenQueue } from "./queryView";
import { EPIC_ORDER, epicMarkOf, statusRing, type EpicMarkView } from "./taskRowView";
import { BOARD_ORDER, holderOf, type HolderView } from "./words";

export type LinkKind = "subtasks" | "waits" | "unblocks";

/** What of a card it is opened to show: a list of its links, its brief, or a
 * comment. */
export type CardShown = { kind: "links"; of: LinkKind } | { kind: "brief" } | { kind: "comment"; n: number };

/** What the person chose of the open card's links: which list is open, and
 * what of the lists is unfolded. One value, so a card is left and come back to
 * with it whole. */
export interface LinksChoice {
  /** `none`: the open list was folded by hand. Null: nothing chosen, and the
   * card opens the one that matters most by itself. */
  tab: LinkKind | "none" | null;
  /** The lists whose every open task is shown, not the first few. */
  whole: ReadonlySet<LinkKind>;
  /** The lists whose closed tasks are shown. */
  closed: ReadonlySet<LinkKind>;
}

export const NOTHING_CHOSEN: LinksChoice = { tab: null, whole: new Set(), closed: new Set() };

/** `choice` with the list of `kind` open; what else is unfolded stays so. */
export function showing(choice: LinksChoice, kind: LinkKind): LinksChoice {
  return { ...choice, tab: kind };
}

/** One kind of link, as the line names it. */
export interface LinkTabView {
  kind: LinkKind;
  label: string;
  count: string;
  open: boolean;
  className: string;
  /** What a press makes of the choice. */
  press: LinksChoice;
}

/** A link the card can make: the pick that makes it, or null for a new task
 * under this one. */
export interface LinkAdd {
  id: string;
  label: string;
  opens: PaletteKind | null;
}

export interface LinksLineView {
  /** Said once every subtask is closed and the task is not. */
  closable: string | null;
  tabs: LinkTabView[];
  /** Said of a task that waits on nothing and is not begun. */
  ready: string | null;
  add: { label: string; items: LinkAdd[] };
}

/** A line of the open list. `key` is the row's in the card. */
export type LinkRowView =
  /** How far the subtasks have come, over them. */
  | { kind: "progress"; key: string; className: string; progress: Pick<EpicMarkView, "summary" | "composition" | "parts" | "label"> }
  | {
      kind: "task";
      key: string;
      className: string;
      id: string;
      title: string;
      ring: StatusRingProps;
      /** How far its own subtasks have come, `2/5`; null for one with none. */
      count: { text: string; label: string } | null;
      holder: HolderView;
      /** Its ×: takes the link off, and the pick that holds it. */
      remove: { label: string; from: PaletteKind } | null;
    }
  /** What is folded, in one line; the one of the open tasks goes once they
   * are all shown. */
  | { kind: "fold"; key: string; className: string; words: string; open: boolean; press: LinksChoice }
  | { kind: "chain"; key: string; className: string; words: string; tasks: { id: string; title: string }[] };

export interface LinksView {
  /** Null when there is nothing to say and nothing to add. */
  line: LinksLineView | null;
  rows: LinkRowView[];
  /** How many tasks it has of each kind. */
  counts: Record<LinkKind, number>;
  choice: LinksChoice;
  /** The choice that keeps this list open whatever becomes of the links: what
   * the card is left with, to be come back to. */
  asShown: LinksChoice;
}

/** Up to this many open ones are all shown. Of more, the first few: a line
 * that hides one or two would take the room it saves. */
const SHOWN_WHOLE = 8;
const SHOWN_FIRST = 6;

const TAB_LABEL: Record<LinkKind, string> = { subtasks: "Subtasks", waits: "Waits on", unblocks: "Unblocks" };

const WORDS = {
  add: "Add a link",
  newSubtask: "New task in the epic",
  existingSubtask: "Add an existing task",
  blocker: "Add a blocker",
  dependant: "Add a task that waits on this one",
  takeOut: (id: string) => `Take ${id} out of the epic`,
  letGo: (id: string) => `Stop waiting on ${id}`,
  ready: "Can start now",
  closable: (subtasks: number) => `${subtasks === 1 ? "Its one subtask is" : `All ${subtasks} subtasks are`} closed. This one can be closed.`,
  moreOpen: (tasks: number) => `${tasks} more open`,
  closed: (tasks: number) => `${tasks} closed`,
  noneHolds: (blockers: number) => `0 of ${blockers}`,
  chain: "The chain starts with",
};

/** Linked tasks in the order the card lists them. */
export interface InLinkOrder {
  open: readonly TaskView[];
  closed: readonly TaskView[];
}

/** `tasks` as the card lists them: the open ones first, in the order the line
 * over an epic's counts them, then the closed as the list groups them. */
export function inLinkOrder(board: HeldBoard, tasks: readonly TaskView[]): InLinkOrder {
  const { open } = board.facts;
  const part = (isOpen: boolean, order: readonly TaskStatus[]) =>
    tasks.filter((task) => open.includes(task.head.status) === isOpen).sort(byGroupThenQueue(order, open, board.queue));
  return { open: part(true, EPIC_ORDER), closed: part(false, BOARD_ORDER) };
}

const NO_TASKS: InLinkOrder = { open: [], closed: [] };

/** Each held board's tasks by the key of the one they are under, made once
 * per board, as `taskByKey` has its own. */
const byParent = new WeakMap<HeldBoard, ReadonlyMap<string, InLinkOrder>>();

function childrenOn(board: HeldBoard): ReadonlyMap<string, InLinkOrder> {
  const made = byParent.get(board);
  if (made !== undefined) return made;
  const children = new Map<string, { open: TaskView[]; closed: TaskView[] }>();
  const all = inLinkOrder(board, Object.values(board.tasks).filter((task) => task.facts.epic !== null));
  for (const part of ["open", "closed"] as const) {
    for (const task of all[part]) {
      if (task.facts.epic === null) continue;
      const under = children.get(task.facts.epic) ?? { open: [], closed: [] };
      under[part].push(task);
      children.set(task.facts.epic, under);
    }
  }
  byParent.set(board, children);
  return children;
}

/** The tasks right under the task `id`. */
export function subtasksOf(board: HeldBoard, id: string): InLinkOrder {
  return childrenOn(board).get(id) ?? NO_TASKS;
}

/** The links of `task`. `links`: what the board answered for the open one,
 * null while it has not. */
export function linksViewOf(task: TaskView, links: Links | null, board: HeldBoard, choice: LinksChoice): LinksView {
  const { head, facts } = task;
  const linked: Record<LinkKind, InLinkOrder> = {
    subtasks: facts.epicTasks === null ? NO_TASKS : subtasksOf(board, head.id),
    waits: inLinkOrder(board, viewsOf(board, facts.blockedBy)),
    unblocks: inLinkOrder(board, viewsOf(board, facts.unblocks)),
  };
  const total = (kind: LinkKind) => linked[kind].open.length + linked[kind].closed.length;
  const counts = { subtasks: total("subtasks"), waits: total("waits"), unblocks: total("unblocks") };
  const isOpen = board.facts.open.includes(head.status);
  // A closed task is held by nothing, whatever became of its blockers.
  const holding = isOpen ? linked.waits.open.length : 0;
  const progress = facts.epicTasks === null ? null : epicMarkOf(facts.epicTasks);

  const kinds = (["subtasks", "waits", "unblocks"] as const).filter((kind) => counts[kind] > 0);
  const byItself = holding > 0 ? "waits" : counts.subtasks > 0 ? "subtasks" : null;
  // A list whose last link went is chosen no more.
  const chosen = choice.tab === "none" || (choice.tab !== null && counts[choice.tab] > 0) ? choice.tab : byItself;
  const open = chosen === "none" ? null : chosen;

  const countOf = (kind: LinkKind) => {
    if (kind === "subtasks" && progress !== null) return progress.count;
    if (kind === "waits") return holding > 0 ? `${holding}` : WORDS.noneHolds(counts.waits);
    return `${counts[kind]}`;
  };
  const tabs = kinds.map(
    (kind): LinkTabView => ({
      kind,
      label: TAB_LABEL[kind],
      count: countOf(kind),
      open: kind === open,
      className: kind === "waits" && holding > 0 ? "tasks__link-tab tasks__link-tab--holds" : "tasks__link-tab",
      press: { ...choice, tab: kind === open ? "none" : kind },
    }),
  );
  const items: LinkAdd[] = [
    ...(facts.epicTasks?.admitsWork ? [{ id: "new", label: WORDS.newSubtask, opens: null }] : []),
    ...(links?.admitsTask ? [{ id: "existing", label: WORDS.existingSubtask, opens: "epic-task" as const }] : []),
    ...(links?.canAddBlocker ? [{ id: "blocker", label: WORDS.blocker, opens: "blocked-by" as const }] : []),
    ...(links?.canAddDependant ? [{ id: "dependant", label: WORDS.dependant, opens: "blocks" as const }] : []),
  ];
  const closable = isOpen && counts.subtasks > 0 && linked.subtasks.open.length === 0 ? WORDS.closable(counts.subtasks) : null;
  // With all under it closed there is nothing to start.
  const ready = facts.issuable && closable === null ? WORDS.ready : null;

  return {
    line: tabs.length === 0 && items.length === 0 && ready === null ? null : { closable, tabs, ready, add: { label: WORDS.add, items } },
    rows:
      open === null
        ? []
        : [
            ...(open === "subtasks" && progress !== null ? [progressRow(progress)] : []),
            ...boxed([
              ...listRows(open, linked[open], choice, board),
              ...(open === "waits" && holding > 0 ? chainRows(facts.openBlockers, links?.chainStarts ?? [], board) : []),
            ]),
          ],
    counts,
    choice,
    asShown: { ...choice, tab: chosen },
  };
}

function progressRow({ summary, composition, parts, label }: EpicMarkView): LinkRowView {
  return { kind: "progress", key: "links:progress", className: "tasks__links-progress", progress: { summary, composition, parts, label } };
}

/** The list `kind` with what is folded in it. To unfold it is to read it: a
 * list open by itself is chosen by that, and stays when what holds the task
 * comes or goes. */
function listRows(kind: LinkKind, { open, closed }: InLinkOrder, choice: LinksChoice, board: HeldBoard): LinkRowView[] {
  const whole = open.length <= SHOWN_WHOLE || choice.whole.has(kind);
  const shown = whole ? open : open.slice(0, SHOWN_FIRST);
  const closedShown = choice.closed.has(kind);
  const row = (task: TaskView) => taskRow(kind, task, board);
  const fold = (of: "open" | "closed", words: string, unfolded: boolean, press: LinksChoice): LinkRowView => ({
    kind: "fold",
    key: `links:${kind}:${of}`,
    className: "",
    words,
    open: unfolded,
    press,
  });
  return [
    ...shown.map(row),
    ...(whole ? [] : [fold("open", WORDS.moreOpen(open.length - shown.length), false, { ...choice, tab: kind, whole: toggled(choice.whole, kind) })]),
    ...(closed.length === 0 ? [] : [fold("closed", WORDS.closed(closed.length), closedShown, { ...choice, tab: kind, closed: toggled(choice.closed, kind) })]),
    ...(closedShown ? closed.map(row) : []),
  ];
}

function toggled(kinds: ReadonlySet<LinkKind>, kind: LinkKind): ReadonlySet<LinkKind> {
  const next = new Set(kinds);
  if (!next.delete(kind)) next.add(kind);
  return next;
}

function taskRow(kind: LinkKind, { head, facts }: TaskView, board: HeldBoard): LinkRowView {
  const mark = facts.epicTasks === null ? null : epicMarkOf(facts.epicTasks);
  // A blocker resolved holds nothing: its key is struck.
  const letGo = kind === "waits" && !board.facts.open.includes(head.status);
  return {
    kind: "task",
    key: `links:${kind}:${head.id}`,
    className: `tasks__link-row--${head.status}${letGo ? " tasks__link-row--resolved" : ""}`,
    id: head.id,
    title: head.title,
    // Alone here, with no word beside it: the ring says the status.
    ring: statusRing(head.status),
    count: mark && { text: mark.count, label: mark.label },
    holder: holderOf(head.assignee, board.facts.person),
    remove: removeOf(kind, head.id),
  };
}

/** What waits on this task is let go from its own card. */
function removeOf(kind: LinkKind, id: string): Extract<LinkRowView, { kind: "task" }>["remove"] {
  switch (kind) {
    case "subtasks":
      return { label: WORDS.takeOut(id), from: "epic-task" };
    case "waits":
      return { label: WORDS.letGo(id), from: "blocked-by" };
    case "unblocks":
      return null;
  }
}

/** Where the wait starts, when that is not what the list says already. */
function chainRows(blockers: readonly string[], starts: readonly string[], board: HeldBoard): LinkRowView[] {
  const direct = new Set(blockers);
  const tasks = headsOf(board, starts).map(({ id, title }) => ({ id, title }));
  if (tasks.length === 0 || (tasks.length === direct.size && tasks.every(({ id }) => direct.has(id)))) return [];
  return [{ kind: "chain", key: "links:chain", className: "", words: WORDS.chain, tasks }];
}

/** The lines as one box: each is a row of the card, drawn on its own. */
function boxed(rows: LinkRowView[]): LinkRowView[] {
  return rows.map((row, at) => ({
    ...row,
    className: ["tasks__link-row", row.className, at === 0 && "tasks__link-row--first", at === rows.length - 1 && "tasks__link-row--last"].filter(Boolean).join(" "),
  }));
}

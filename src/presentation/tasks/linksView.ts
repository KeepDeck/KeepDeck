/**
 * What the open card says of the tasks it is linked to, over its brief: a line
 * of the kinds there are, each with its count, and the list of the one that is
 * open. Which that is, what of it is folded, its order and its words are here.
 */
import type { Links } from "../../ipc/generated/tasks/Links";
import type { Mention } from "../../ipc/generated/tasks/Mention";
import type { NotRead } from "../../ipc/generated/tasks/NotRead";
import type { TaskStatus } from "../../ipc/generated/tasks/TaskStatus";
import type { TaskView } from "../../ipc/generated/tasks/TaskView";
import type { StatusRingProps } from "@keepdeck/ui-kit/StatusRing";
import { headsOf, viewsOf, type HeldBoard } from "./boardView";
import { FOUND_WORDS } from "./foundView";
import { holdOf, waitsWithPieces, type HoldPiece } from "./holdView";
import type { PaletteKind } from "./picks";
import { byGroupThenQueue } from "./queryView";
import { PERSON, notReadWords } from "./refusalWords";
import type { CardLayer } from "./screenState";
import { SUBTASKS_ORDER, progressOf, statusRing, type SubtasksProgress } from "./taskRowView";
import { BOARD_ORDER, commentWords, holderOf, type HolderView } from "./words";

export type LinkKind = "subtasks" | "waits" | "unblocks" | "mentions";

/** What of a card it is opened to show: a list of its links, or the task `id`
 * just linked in one; that it waits with its parent; its brief, or a comment. */
export type CardShown = { kind: "links"; of: LinkKind; id?: string } | { kind: "hold" } | { kind: "brief" } | { kind: "comment"; n: number };

/** The tasks that name the open one, newest first, as the board last answered
 * — or why it did not: null for no code. */
export type MentionsRead = MentionsAnswer | { kind: "failed"; why: NotRead | null };

/** The board's answer to it: what is kept, as a failure is not. */
export type MentionsAnswer = { kind: "read"; mentions: readonly Mention[] };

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
  /** The task just linked, marked in the open list till the next press. */
  fresh: string | null;
}

export const NOTHING_CHOSEN: LinksChoice = { tab: null, whole: new Set(), closed: new Set(), fresh: null };

/** `choice` with the list of `kind` open; what else is unfolded stays so. The
 * task `linked` in it is not to be among those folded. */
export function showing(choice: LinksChoice, kind: LinkKind, linked: string | null = null): LinksChoice {
  return { ...choice, tab: kind, fresh: linked, whole: linked === null ? choice.whole : new Set(choice.whole).add(kind) };
}

/** The row of the task `id` in the list of `kind`, as the card names it. */
export function linkRowKey(kind: LinkKind, id: string): string {
  return `links:${kind}:${id}`;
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

export interface LinksLineView {
  /** Said once every subtask is closed and the task is not. */
  closable: string | null;
  /** That it waits with its parent, the tasks it names apart; null when it
   * does not. */
  held: readonly HoldPiece[] | null;
  tabs: LinkTabView[];
  /** Said of a task that waits on nothing and is not begun. */
  ready: string | null;
  /** The +, and the window it opens. */
  add: { label: string; opens: CardLayer };
}

/** A line of the open list. `key` is the row's in the card. */
export type LinkRowView =
  /** How far the subtasks have come, over them. */
  | { kind: "progress"; key: string; className: string; progress: Pick<SubtasksProgress, "summary" | "composition" | "parts" | "label"> }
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
      /** Where it names the open task; null for a link. */
      where: string | null;
      /** What a press shows of it; null for its top. */
      show: CardShown | null;
    }
  /** Why the list could not be read. */
  | { kind: "failed"; key: string; className: string; words: string }
  /** What is folded, in one line; the one of the open tasks goes once they
   * are all shown. */
  | { kind: "fold"; key: string; className: string; words: string; open: boolean; press: LinksChoice }
  | { kind: "chain"; key: string; className: string; words: string; tasks: { id: string; title: string }[] };

type TaskLinkRow = Extract<LinkRowView, { kind: "task" }>;

export interface LinksView {
  line: LinksLineView;
  rows: LinkRowView[];
  /** How many tasks it has of each kind; of the mentions none while they are
   * not read. */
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

const TAB_LABEL: Record<LinkKind, string> = { subtasks: "Subtasks", waits: "Waits on", unblocks: "Unblocks", mentions: "Mentions" };

const WORDS = {
  add: "Add a link",
  takeOut: (id: string) => `Take ${id} out of the subtasks`,
  letGo: (id: string) => `Stop waiting on ${id}`,
  ready: "Can start now",
  closable: (subtasks: number) => `${subtasks === 1 ? "Its one subtask is" : `All ${subtasks} subtasks are`} closed. This one can be closed.`,
  moreOpen: (tasks: number) => `${tasks} more open`,
  closed: (tasks: number) => `${tasks} closed`,
  noneHolds: (blockers: number) => `0 of ${blockers}`,
  chain: "The chain starts with",
  unread: "?",
  mentionsUnread: "The mentions were not read",
  more: (tasks: number) => `${tasks} more`,
  inTitle: "in the title",
  morePlaces: (places: number) => ` and ${places} more ${places === 1 ? "place" : "places"}`,
};

/** Linked tasks in the order the card lists them. */
export interface InLinkOrder {
  open: readonly TaskView[];
  closed: readonly TaskView[];
}

/** `tasks` as the card lists them: the open ones first, in the order the line
 * over the subtasks counts them, then the closed as the list groups them. */
export function inLinkOrder(board: HeldBoard, tasks: readonly TaskView[]): InLinkOrder {
  const { open } = board.facts;
  const part = (isOpen: boolean, order: readonly TaskStatus[]) =>
    tasks.filter((task) => open.includes(task.head.status) === isOpen).sort(byGroupThenQueue(order, open, board.queue));
  return { open: part(true, SUBTASKS_ORDER), closed: part(false, BOARD_ORDER) };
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

/** The links of `task`. `links` and `mentions`: what the board answered for the
 * open one, null while it has not. */
export function linksViewOf(task: TaskView, links: Links | null, mentions: MentionsRead | null, board: HeldBoard, chosenNow: LinksChoice): LinksView {
  const { head, facts } = task;
  const { fresh } = chosenNow;
  /** What a press goes on from, and what the card is left with. */
  const choice: LinksChoice = { ...chosenNow, fresh: null };
  const linked: Record<Exclude<LinkKind, "mentions">, InLinkOrder> = {
    subtasks: facts.epicTasks === null ? NO_TASKS : subtasksOf(board, head.id),
    waits: inLinkOrder(board, viewsOf(board, facts.blockedBy)),
    unblocks: inLinkOrder(board, viewsOf(board, facts.unblocks)),
  };
  const naming = mentions?.kind === "read" ? namingTasks(mentions.mentions, board) : [];
  const total = (kind: keyof typeof linked) => linked[kind].open.length + linked[kind].closed.length;
  const counts = { subtasks: total("subtasks"), waits: total("waits"), unblocks: total("unblocks"), mentions: naming.length };
  const isOpen = board.facts.open.includes(head.status);
  const { waits, parent } = holdOf(board, task);
  const holding = waits.length;
  const progress = progressOf(facts);

  const mentionsFailed = mentions?.kind === "failed";
  const kinds = (["subtasks", "waits", "unblocks", "mentions"] as const).filter((kind) => counts[kind] > 0 || (kind === "mentions" && mentionsFailed));
  const byItself = holding > 0 ? "waits" : counts.subtasks > 0 ? "subtasks" : null;
  // A list whose last link went is chosen no more. One not read yet still is:
  // another in its place would go again as it comes.
  const awaited = choice.tab === "mentions" && mentions === null;
  const chosen = choice.tab === "none" || awaited || (choice.tab !== null && kinds.includes(choice.tab)) ? choice.tab : byItself;
  const open = chosen === "none" ? null : chosen;

  const countOf = (kind: LinkKind) => {
    if (kind === "mentions" && mentionsFailed) return WORDS.unread;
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
  const closable = isOpen && counts.subtasks > 0 && linked.subtasks.open.length === 0 ? WORDS.closable(counts.subtasks) : null;
  // With all under it closed there is nothing to start.
  const ready = facts.issuable && closable === null ? WORDS.ready : null;

  return {
    line: { closable, held: parent && waitsWithPieces(parent), tabs, ready, add: { label: WORDS.add, opens: { kind: "link", as: "subtask" } } },
    rows:
      open === null
        ? []
        : [
            ...(open === "subtasks" && progress !== null ? [progressRow(progress)] : []),
            ...boxed([
              ...(open === "mentions" ? mentionRows(naming, mentions, choice, board) : listRows(open, linked[open], choice, board)).map((row) => markedFresh(row, fresh)),
              ...(open === "waits" && holding > 0 ? chainRows(waits, links?.chainStarts ?? [], board) : []),
            ]),
          ],
    counts,
    choice: chosenNow,
    asShown: { ...choice, tab: chosen },
  };
}

/** The row of the task just linked is marked. */
function markedFresh(row: LinkRowView, fresh: string | null): LinkRowView {
  return row.kind === "task" && row.id === fresh ? { ...row, className: `${row.className} tasks__link-row--fresh` } : row;
}

function progressRow({ summary, composition, parts, label }: SubtasksProgress): LinkRowView {
  return { kind: "progress", key: "links:progress", className: "tasks__links-progress", progress: { summary, composition, parts, label } };
}

/** What the list `kind` shows of `all` until it is asked for whole. */
function shownOf<T>(kind: LinkKind, all: readonly T[], choice: LinksChoice): readonly T[] {
  return all.length <= SHOWN_WHOLE || choice.whole.has(kind) ? all : all.slice(0, SHOWN_FIRST);
}

/** The list `kind` with what is folded in it. To unfold it is to read it: a
 * list open by itself is chosen by that, and stays when what holds the task
 * comes or goes. */
function listRows(kind: Exclude<LinkKind, "mentions">, { open, closed }: InLinkOrder, choice: LinksChoice, board: HeldBoard): LinkRowView[] {
  const shown = shownOf(kind, open, choice);
  const closedShown = choice.closed.has(kind);
  const row = (task: TaskView) => taskRow(kind, task, board);
  const fold = (of: "open" | "closed", words: string, unfolded: boolean, press: LinksChoice) => foldRow(kind, of, words, unfolded, press);
  return [
    ...shown.map(row),
    ...(shown.length === open.length ? [] : [fold("open", WORDS.moreOpen(open.length - shown.length), false, { ...choice, tab: kind, whole: toggled(choice.whole, kind) })]),
    ...(closed.length === 0 ? [] : [fold("closed", WORDS.closed(closed.length), closedShown, { ...choice, tab: kind, closed: toggled(choice.closed, kind) })]),
    ...(closedShown ? closed.map(row) : []),
  ];
}

function foldRow(kind: LinkKind, of: string, words: string, open: boolean, press: LinksChoice): LinkRowView {
  return { kind: "fold", key: `links:${kind}:${of}`, className: "", words, open, press };
}

/** A task that names the open one, and where. */
interface NamingTask {
  task: TaskView;
  mention: Mention;
}

/** The tasks of `mentions` the board still holds: they are not read again at
 * each change of it. */
function namingTasks(mentions: readonly Mention[], board: HeldBoard): NamingTask[] {
  return mentions.flatMap((mention) => {
    const task = board.tasks[mention.uid];
    return task === undefined ? [] : [{ task, mention }];
  });
}

/** The tasks that name the open one, the open and the closed as they come: the
 * newest first. */
function mentionRows(naming: readonly NamingTask[], read: MentionsRead | null, choice: LinksChoice, board: HeldBoard): LinkRowView[] {
  if (read?.kind === "failed") {
    return [{ kind: "failed", key: "links:mentions:failed", className: "", words: read.why === null ? WORDS.mentionsUnread : notReadWords(read.why, PERSON) }];
  }
  const shown = shownOf("mentions", naming, choice);
  return [
    ...shown.map(({ task, mention }) => ({ ...taskRow("mentions", task, board), ...placeIn(mention) })),
    ...(shown.length === naming.length ? [] : [foldRow("mentions", "more", WORDS.more(naming.length - shown.length), false, { ...choice, tab: "mentions", whole: toggled(choice.whole, "mentions") })]),
  ];
}

/** Where a task names the open one: its newest place, which a press shows, and
 * how many more there are. The title is named only when it is the one. */
function placeIn({ title, places }: Mention): Pick<TaskLinkRow, "where" | "show"> {
  if (places.length === 0) return { where: WORDS.inTitle, show: null };
  const [newest] = places;
  const more = places.length - 1 + (title ? 1 : 0);
  return {
    where: `${newest.kind === "brief" ? FOUND_WORDS.brief : commentWords(newest.n)}${more === 0 ? "" : WORDS.morePlaces(more)}`,
    show: newest,
  };
}

function toggled(kinds: ReadonlySet<LinkKind>, kind: LinkKind): ReadonlySet<LinkKind> {
  const next = new Set(kinds);
  if (!next.delete(kind)) next.add(kind);
  return next;
}

function taskRow(kind: LinkKind, { head, facts }: TaskView, board: HeldBoard): TaskLinkRow {
  const mark = progressOf(facts);
  // A blocker resolved holds nothing: its key is struck.
  const letGo = kind === "waits" && !board.facts.open.includes(head.status);
  return {
    kind: "task",
    key: linkRowKey(kind, head.id),
    className: `tasks__link-row--${head.status}${letGo ? " tasks__link-row--resolved" : ""}`,
    id: head.id,
    title: head.title,
    // Alone here, with no word beside it: the ring says the status.
    ring: statusRing(head.status),
    count: mark && { text: mark.count, label: mark.label },
    holder: holderOf(head.assignee, board.facts.person),
    remove: removeOf(kind, head.id),
    where: null,
    show: null,
  };
}

/** What waits on this task is let go from its own card; a mention is text. */
function removeOf(kind: LinkKind, id: string): TaskLinkRow["remove"] {
  switch (kind) {
    case "subtasks":
      return { label: WORDS.takeOut(id), from: "subtask" };
    case "waits":
      return { label: WORDS.letGo(id), from: "blocked-by" };
    case "unblocks":
    case "mentions":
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

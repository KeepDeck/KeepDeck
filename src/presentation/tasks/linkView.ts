/**
 * The window that links a task with another: as its subtask, as what it waits
 * on, or as its parent. What it offers for a text — a task already there, or
 * one made of the text — in what order and with what words. What may be linked,
 * and why not, is the board's answer.
 */
import type { Candidates } from "../../ipc/generated/tasks/Candidates";
import type { TaskRefusal } from "../../ipc/generated/tasks/TaskRefusal";
import type { TaskView } from "../../ipc/generated/tasks/TaskView";
import type { NotDone, Written } from "./actRefusal";
import { parentsOf, taskByKey, viewsOf, type HeldBoard } from "./boardView";
import { subtasksOf, type LinkKind } from "./linksView";
import { matching } from "../rowSearch";
import type { PaletteRowView } from "./palette";
import { PERSON, notAppliedWords, refusalWords } from "./refusalWords";
import type { TaskPick } from "./taskDetailView";
import { keyIn } from "./taskKeys";
import { statusRing } from "./taskRowView";
import { LOADING, NOT_READ, NO_PARENT_CHOICE, STATUS_LABEL, teamNameIn } from "./words";

/** What the other task becomes to this one. */
export type LinkAs = "subtask" | "blocker" | "parent";
/** What a new task may be made as: a parent is one there is already. */
export type MadeAs = Exclude<LinkAs, "parent">;

/** The pick that holds each link: what the board is asked for its rows, what a
 * press on one asks for, and where a refusal of it is said. */
export const LINK_PICK = { subtask: "subtask", blocker: "blocked-by", parent: "parent" } as const satisfies Record<LinkAs, TaskPick>;

/** The list of the card a link made so is in; a parent is over the title. */
export const LINK_LIST: Record<LinkAs, LinkKind | null> = { subtask: "subtasks", blocker: "waits", parent: null };

const WORDS = {
  label: (id: string) => `Link to ${id}`,
  heading: (id: string) => `Link to ${id} as`,
  kinds: { subtask: "Subtask", blocker: "Blocker", parent: "Parent" } satisfies Record<LinkAs, string>,
  closed: "This task is closed",
  means: {
    subtask: (id: string) => `Part of ${id}`,
    blocker: (id: string) => `${id} waits until it is done`,
    parent: (id: string) => `${id} becomes part of it`,
  } satisfies Record<LinkAs, (id: string) => string>,
  linked: { subtask: "Already a subtask", blocker: "Already a blocker", parent: "Already its parent" } satisfies Record<LinkAs, string>,
  find: "Find a task",
  findOrMake: "Find a task, or type a new title",
  nowUnder: (id: string) => `now under ${id}`,
  loop: "Their links would go in a circle",
  within: "One is under the other",
  make: (title: string) => `Create “${title}”`,
  makes: "new task",
  mayBeMade: "It may have been made already",
  made: (id: string, title: string) => `Added ${id} · ${title}. Type the next one, or Esc.`,
  nothing: "Nothing found",
  nothingToLink: "No task to choose",
  itself: (id: string) => `${id} is this task`,
  isClosed: (id: string) => `${id} is closed`,
};

/** A kind of link, as its button says it. */
export interface LinkKindView {
  value: LinkAs;
  label: string;
  /** Why a task cannot be linked so now; null for one it can. */
  refusal: string | null;
}

/** The kinds a task has: a closed one holds nothing and waits on nothing, but
 * may still be put under another. */
export function linkKindsOf(isOpen: boolean): LinkKindView[] {
  const kind = (value: LinkAs): LinkKindView => ({ value, label: WORDS.kinds[value], refusal: isOpen || value === "parent" ? null : WORDS.closed });
  return [kind("subtask"), kind("blocker"), kind("parent")];
}

/** What a press on a row asks for: a link with the task `to`, or with none, or
 * a new task linked so. */
export type LinkPick = { kind: "link"; as: LinkAs; to: string | null } | { kind: "make"; as: MadeAs; title: string };

export interface LinkRow extends PaletteRowView {
  pick: LinkPick;
  /** Its task is on its way. */
  busy?: boolean;
  /** The window stays after a press on it. */
  stays?: boolean;
}

export interface LinkView {
  /** What the window is, for a reader. */
  label: string;
  /** The words before the kinds. */
  heading: string;
  kinds: { value: LinkAs; label: string; title?: string; disabled: boolean }[];
  as: LinkAs;
  placeholder: string;
  /** The board has not answered yet. */
  pending: boolean;
  sections: { title: string; items: LinkRow[] }[];
  /** No row is highlighted to start with: Enter takes none before the person
   * moves to one. */
  rests: boolean;
  /** What it says when no row is left. */
  empty: string;
  note: string | null;
  /** The task made last here, once the board has it, and the text it was made
   * of. */
  done: { uid: string; title: string } | null;
}

/** The task made last from the window's text: on its way, made, or `unknown`,
 * when nobody answered whether it was. */
interface Made {
  uid: string;
  as: MadeAs;
  title: string;
  stands: "sent" | "made" | "unknown";
}

/** What was made in the window, and why the last was not. */
export interface LinkMaking {
  last: Made | null;
  refused: NotDone | null;
}

export const NOTHING_MADE: LinkMaking = { last: null, refused: null };

/** A task sent to be made: what was refused before is said no more. */
export function makingSent(made: Omit<Made, "stands">): LinkMaking {
  return { last: { ...made, stands: "sent" }, refused: null };
}

/** The making once its answer came. One nobody answered may have been done. */
export function makingAnswered({ last }: LinkMaking, written: Written): LinkMaking {
  if (last === null) return NOTHING_MADE;
  if (written.ok) return { last: { ...last, stands: "made" }, refused: null };
  return { last: written.why.kind === "unanswered" ? { ...last, stands: "unknown" } : null, refused: written.why };
}

/** The text once the task made of `title` is there: gone, unless the person
 * types another by then. */
export function textAfterMaking(text: string, title: string): string {
  return text.trim() === title ? "" : text;
}

/** What the window is drawn from. */
export interface LinkAsked {
  task: TaskView;
  as: LinkAs;
  text: string;
  board: HeldBoard;
  teams?: readonly { id: string; name: string }[];
  /** The board's answer for this kind; null until it came, or it was not
   * given. */
  answered: Candidates | "failed" | null;
  /** The tasks opened last, by uid, the latest first. */
  recent: readonly string[];
  making: LinkMaking;
}

/** The window for a text. The rows stand by what is likely meant: a task
 * opened lately, then one of the same whole piece of work, then the rest. What
 * cannot be linked is there once it is looked for, with why. */
export function linkViewOf({ task, as, text, board, teams = [], answered, recent, making }: LinkAsked): LinkView {
  const { head } = task;
  const typed = text.trim();
  const isOpen = board.facts.open.includes(head.status);
  const linked = linkedAs(as, task, board);
  const failed = answered === "failed";
  const given = failed ? null : answered;
  const nearest = byNearness(task, recent, board);
  const row = (one: TaskView, refusal?: string): LinkRow => ({
    value: one.head.id,
    key: one.head.id,
    name: one.head.title,
    ring: statusRing(one.head.status),
    aside: [
      as === "subtask" && refusal === undefined && one.facts.epic !== null ? WORDS.nowUnder(one.facts.epic) : STATUS_LABEL[one.head.status],
      ...(one.head.teamId === head.teamId ? [] : [teamNameIn(teams, one.head.teamId)]),
    ].join(" · "),
    refusal,
    pick: { kind: "link", as, to: one.head.id },
  });
  // The answer may be older than the board: what was linked since is linked.
  const unlinked = (key: string) => !linked.has(key);
  const offered = viewsOf(board, (given?.offered ?? []).filter(unlinked)).sort(nearest).map((one) => row(one));
  const refusals = new Map((given?.refused ?? []).filter(({ id }) => unlinked(id)).map(({ id, refusal }) => [id, reasonOf(refusal)] as const));
  const refused = viewsOf(board, [...linked, ...refusals.keys()]).sort(nearest).map((one) => row(one, refusals.get(one.head.id) ?? WORDS.linked[as]));

  const found = leftBy(offered, typed);
  const kept = typed === "" ? [] : leftBy(refused, typed);
  const none: LinkRow[] = as === "parent" && linked.size > 0 && typed === "" ? [{ value: NO_PARENT_CHOICE.value, name: NO_PARENT_CHOICE.label, pick: { kind: "link", as, to: null } }] : [];
  const landed = making.last === null ? undefined : board.tasks[making.last.uid];
  // The number of a task there is asks for that task: none is made of it.
  const key = keyIn(typed);
  const asked = key === null ? undefined : taskByKey(board, key);
  const make = as === "parent" || !isOpen || typed === "" || asked !== undefined ? [] : [makeRow(as, typed, making, landed !== undefined)];
  // Enter takes no task out of its parent unasked, nor links one after another
  // was made: that Enter may have been meant for the one made. It makes a new
  // one only when the text finds none to link, nor names one that cannot be.
  const [first] = found;
  const rests = failed || (typed === "" && (making.last !== null || (none.length > 0 && first === undefined)));
  const named = kept.some((one) => one.name.toLowerCase() === typed.toLowerCase());
  const start = none.length > 0 ? first : given !== null && first === undefined && !named ? make[0] : undefined;
  const items = [...none, ...found, ...kept, ...make].map((one): LinkRow => (one === start ? { ...one, sure: true } : one));
  const isThere = asked !== undefined && items.some((one) => one.value === asked.head.id);
  const missed = failed ? NOT_READ : given === null || asked === undefined || isThere ? null : missedAs(asked, task, board);

  return {
    label: WORDS.label(head.id),
    heading: WORDS.heading(head.id),
    kinds: linkKindsOf(isOpen).map(({ value, label, refusal }) => ({ value, label, title: refusal ?? undefined, disabled: refusal !== null })),
    as,
    placeholder: as === "parent" ? WORDS.find : WORDS.findOrMake,
    pending: answered === null,
    sections: items.length === 0 ? [] : [{ title: WORDS.means[as](head.id), items }],
    rests,
    empty: missed ?? (answered === null ? LOADING : typed === "" ? WORDS.nothingToLink : WORDS.nothing),
    note: noteOf(making, landed, typed) ?? (items.length > 0 ? missed : null),
    done: making.last !== null && (making.last.stands === "made" || landed !== undefined) ? { uid: making.last.uid, title: making.last.title } : null,
  };
}

/** Why the task a number names is not among the rows, or null for one that may
 * be. */
function missedAs({ head }: TaskView, { head: open }: TaskView, board: HeldBoard): string | null {
  if (head.uid === open.uid) return WORDS.itself(head.id);
  return board.facts.open.includes(head.status) ? null : WORDS.isClosed(head.id);
}

/** What is linked so already: the board has no refusal for it, since asked
 * again it would change nothing. */
function linkedAs(as: LinkAs, { head, facts }: TaskView, board: HeldBoard): ReadonlySet<string> {
  switch (as) {
    case "subtask": {
      const { open, closed } = subtasksOf(board, head.id);
      return new Set([...open, ...closed].map((one) => one.head.id));
    }
    case "blocker":
      return new Set(facts.blockedBy);
    case "parent":
      return new Set(facts.epic === null ? [] : [facts.epic]);
  }
}

/** The tasks opened last first, then those under the same topmost parent as
 * `task`, then the rest, each part in the order it came in. */
function byNearness(task: TaskView, recent: readonly string[], board: HeldBoard): (a: TaskView, b: TaskView) => number {
  const topOf = (one: TaskView) => parentsOf(board, one)[0]?.head.id ?? one.head.id;
  const work = topOf(task);
  const ranks = new Map<string, number>();
  const rankOf = (one: TaskView) => {
    const known = ranks.get(one.head.uid);
    if (known !== undefined) return known;
    const opened = recent.indexOf(one.head.uid);
    const rank = opened >= 0 ? opened : recent.length + (topOf(one) === work ? 0 : 1);
    ranks.set(one.head.uid, rank);
    return rank;
  };
  return (a, b) => rankOf(a) - rankOf(b);
}

/** The rows `text` leaves. */
function leftBy(rows: readonly LinkRow[], text: string): LinkRow[] {
  const left = new Set(matching([{ title: "", items: rows }], text).flatMap((section) => section.items));
  return rows.filter((row) => left.has(row));
}

/** Why the board would not link it, in this window's few words. */
function reasonOf(refusal: TaskRefusal): string {
  switch (refusal.kind) {
    case "cyclic-epic":
    case "cyclic-blocker":
    case "epic-waits-on-task":
      return WORDS.loop;
    case "epic-within-task":
    case "subtask-blocker":
      return WORDS.within;
    default:
      return refusalWords(refusal, PERSON);
  }
}

/** The row that makes a task of `title`. One at a time; and one that may be
 * there already is not made again before the board tells. */
function makeRow(as: MadeAs, title: string, { last }: LinkMaking, landed: boolean): LinkRow {
  const unsure = last?.stands === "unknown" && !landed && last.as === as && last.title === title;
  return { value: "make", name: WORDS.make(title), aside: WORDS.makes, makes: true, stays: true, busy: last?.stands === "sent", refusal: unsure ? WORDS.mayBeMade : undefined, pick: { kind: "make", as, title } };
}

/** The foot: why the last task was not made, or that it was, while nothing
 * else is typed. */
function noteOf({ refused }: LinkMaking, landed: TaskView | undefined, typed: string): string | null {
  if (landed !== undefined) return typed === "" ? WORDS.made(landed.head.id, landed.head.title) : null;
  return refused === null ? null : notAppliedWords(refused, PERSON);
}

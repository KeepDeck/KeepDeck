import type { BoardFacts } from "../../ipc/generated/tasks/BoardFacts";
import type { EpicTasks } from "../../ipc/generated/tasks/EpicTasks";
import type { Match } from "../../ipc/generated/tasks/Match";
import type { MatchPiece } from "../../ipc/generated/tasks/MatchPiece";
import type { TaskHead } from "../../ipc/generated/tasks/TaskHead";
import type { TaskStatus } from "../../ipc/generated/tasks/TaskStatus";
import type { TaskFacts } from "../../ipc/generated/tasks/TaskFacts";
import type { TaskView } from "../../ipc/generated/tasks/TaskView";
import { headsOf, taskByKey, type HeldBoard } from "./boardView";
import { agentOn } from "./holderView";
import type { LinksShown } from "./linksView";
import { placeWords } from "./foundView";
import { QUERY_WORDS, labelsUnder, type Narrowing } from "./queryView";
import { taskAgeWords, type LastMoves, type TaskAge } from "./taskAgeWords";
import { isShown, teamSaidIn, type ShownTeam } from "./teamOnScreen";
import type { StatusBarPart } from "@keepdeck/ui-kit/StatusBar";
import type { StatusRingProps } from "@keepdeck/ui-kit/StatusRing";
import { BLOCKER_SIGN_WORDS, EPIC_CHIP, STATUS_LABEL, holderOf, priorityMark, statusInSentence, statusTone, type HolderView, type PriorityMarkView } from "./words";

/** Where a search found the task. A title renamed since the search answered is shown as it is now. */
export function rowFoundOf(hit: Match | undefined, title: string): RowFound | null {
  if (hit === undefined) return null;
  const inTitle = hit.title.length > 0;
  const marked = hit.title.map((piece) => piece.text).join("") === title;
  return {
    title: inTitle && marked ? hit.title : null,
    text: inTitle || hit.snippet === null ? null : { place: placeWords(hit.snippet.from), pieces: hit.snippet.pieces },
  };
}

/** One task as a list row says it, in columns: priority, status, id,
 * title, labels, what holds it, who has it, how long it has stood there. */
export interface TaskRowView {
  id: string;
  /** Its team: the one its holder's role is of. */
  teamId: string;
  /** That team's name, where the list has several; null in a team's own
   * list, and for a task under an epic, whose row says it. */
  team: string | null;
  title: string;
  /** What the search found of it, while the list is narrowed by a text. */
  found: RowFound | null;
  priority: PriorityMarkView | null;
  /** The row's classes by the task alone — closed, cancelled — worn in the
   * list and in flight. */
  className: string;
  /** The task's labels, as words — no colour: colour is state. */
  labels: readonly RowLabel[];
  /** All of them but the first, behind their count where the row is narrow;
   * null with one label or none. */
  moreLabels: MoreLabels | null;
  holder: HolderView;
  /** The role whose agent's dot stands before that name, or null. */
  agent: string | null;
  age: TaskAge;
  /** The status as a small ring, filled as far as the ladder has come. */
  ring: StatusRingProps;
  /** What it waits on, in two signs at most however many the blockers:
   * those that hold it, then those resolved. A closed task is held by
   * nothing, whatever became of its blockers. */
  blockerSigns: BlockerSign[];
  /** An epic's mark and how far it has come; null for work. */
  epic: EpicMarkView | null;
  /** The classes of the epic's bar in the row. */
  barClassName: string;
}

export interface RowFound {
  /** The title in pieces, the found words apart; null for none in it. */
  title: readonly MatchPiece[] | null;
  /** For a task its title does not say why it is here: where the words are,
   * and what stands around them. */
  text: { place: string; pieces: readonly MatchPiece[] } | null;
}

export interface RowLabel {
  name: string;
  /** All but the first leave a narrow row (tasks.css): a fixed number, so
   * the count in their place is true. */
  className: string;
}

export interface MoreLabels {
  /** `+2`. */
  text: string;
  /** `2 more labels: codex, usage`. */
  label: string;
  names: readonly string[];
}

/** What a list says to its rows beyond the task and its board. */
export interface RowContext {
  query: Narrowing;
  lastMoves: LastMoves;
  /** The teams whose tasks it lists. */
  shown: readonly ShownTeam[];
}

/** What says a row is an epic: its chip, and its progress as a count and
 * a bar — done of the work it counts (cancelled work is not counted). */
export interface EpicMarkView {
  chip: string;
  /** `2/5`. */
  count: string;
  /** The bar: what is done, its share of the counted work, as the count
   * says it; nothing done, no part. */
  parts: StatusBarPart[];
  /** `2 of 5 tasks done — 1 review, 1 to do`, for a reader. */
  label: string;
  /** `2 of 5 done`, the card's line. */
  summary: string;
  /** `1 review, 1 to do`: where the rest stands, under the card's bar;
   * null with nothing left. */
  composition: string | null;
}

/** The order the open tasks under one are told in, counted over its bar and
 * listed on its card: what is under way first, the closest to done at the
 * head of it, and what is stuck before what is not begun. */
export const EPIC_ORDER: readonly TaskStatus[] = ["review", "in-progress", "blocked", "todo", "backlog"];

/** An epic's mark from how its tasks stand, as the board publishes it: the
 * one place that adds up the work it counts, done and open. The bar paints
 * what is done and nothing else; where the rest stands is said in words. */
export function epicMarkOf(tasks: Pick<EpicTasks, "counts" | "progress">): EpicMarkView {
  const { counts } = tasks;
  const { done, open } = tasks.progress;
  const counted = done + open;
  const rest = EPIC_ORDER.filter((status) => counts[status] > 0).map((status) => `${counts[status]} ${statusInSentence(status)}`);
  const composition = rest.length === 0 ? null : rest.join(", ");
  const head = `${done} of ${counted} tasks done`;
  return {
    chip: EPIC_CHIP,
    count: `${done}/${counted}`,
    parts: done === 0 ? [] : [{ tone: "done", share: (done * 100) / counted }],
    label: composition === null ? head : `${head} — ${composition}`,
    summary: `${done} of ${counted} done`,
    composition,
  };
}

/** How far a task's own tasks have come, `2/5`, and that in words. */
export interface TaskCount {
  text: string;
  label: string;
}

/** The count of a task with tasks under it; null for one that has none. */
export function epicCountOf({ epicTasks }: Pick<TaskFacts, "epicTasks">): TaskCount | null {
  if (epicTasks === null) return null;
  const { count, label } = epicMarkOf(epicTasks);
  return { text: count, label };
}

/** One blocker as a chip: where it stands, and whether it still holds. */
export interface BlockerChip {
  id: string;
  /** `task-1 · in progress`. */
  text: string;
  resolved: boolean;
  className: string;
}

/** THE blocker chip — the open task's, and what a row's signs fold — for a blocker on this
 * board (one that is not has no key here to show; task-224). Resolved once
 * its status is none of the board's `open` ones: it holds nothing and is
 * struck through. */
export function blockerChipOf(blocker: Pick<TaskHead, "id" | "status">, open: readonly TaskStatus[]): BlockerChip {
  const resolved = !open.includes(blocker.status);
  return {
    id: blocker.id,
    text: `${blocker.id} · ${statusInSentence(blocker.status)}`,
    resolved,
    className: resolved ? "kd-tag kd-tag--outline tasks__tag--resolved" : "kd-tag kd-tag--outline tasks__tag--blocking",
  };
}

/** A blocker in the box of its sign: a press opens it. */
export interface BlockerRow {
  id: string;
  title: string;
  ring: StatusRingProps;
  holder: HolderView;
}

/** Blockers of a row folded into one sign: the first named, the rest
 * counted, every one listed in its box. */
export interface BlockerSign {
  kind: "open" | "resolved";
  /** What the card of the row's own task shows once a press opened it. */
  shows: LinksShown;
  /** `waits on task-1 +2`; `task-1 +2` once they are resolved. */
  text: string;
  /** Where the first stands, on a resolved sign: struck through beside a
   * done ring reads as a blocker closed, not as a task cancelled. */
  ring: StatusRingProps | null;
  className: string;
  /** Its words' own class, or null. */
  wordsClassName: string | null;
  /** The box's heading. */
  head: string;
  rows: BlockerRow[];
  /** The box whole, for a reader. */
  label: string;
}

/** A row's blockers as its signs: the open ones — what holds it — before
 * the resolved. A kind with no blocker has no sign. */
function blockerSignsOf(blockers: readonly TaskHead[], { open, person }: Pick<BoardFacts, "open" | "person">): BlockerSign[] {
  const chips = blockers.map((blocker) => ({ ...blockerChipOf(blocker, open), blocker }));
  return (["open", "resolved"] as const).flatMap((kind): BlockerSign[] => {
    const folded = chips.filter((chip) => chip.resolved === (kind === "resolved"));
    const [first] = folded;
    if (first === undefined) return [];
    const named = folded.length === 1 ? first.id : `${first.id} +${folded.length - 1}`;
    const head = BLOCKER_SIGN_WORDS[kind];
    return [
      {
        kind,
        shows: { kind: "waits", closed: kind === "resolved" },
        text: kind === "open" ? `waits on ${named}` : named,
        ring: kind === "open" ? null : statusMark(first.blocker.status),
        className: first.className,
        wordsClassName: null,
        head,
        rows: folded.map(({ blocker }) => ({ id: blocker.id, title: blocker.title, ring: statusRing(blocker.status), holder: holderOf(blocker.assignee, person) })),
        label: `${head}: ${folded.map((chip) => chip.text).join(", ")}`,
      },
    ];
  });
}

/** How far along each status stands on the ladder, as a ring's fill. */
const LADDER_FILL: Record<TaskStatus, number> = {
  backlog: 0,
  todo: 0,
  blocked: 0,
  "in-progress": 50,
  review: 75,
  done: 100,
  cancelled: 100,
};

/** A status as the tracker's ring (ui-kit StatusRing): filled by its place
 * on the ladder, in the status hue `statusTone` names — cancelled a grey
 * disc, blocked barred. */
export function statusRing(status: TaskStatus): StatusRingProps {
  return {
    fill: LADDER_FILL[status],
    tone: statusTone(status),
    barred: status === "blocked",
    dashed: status === "backlog",
    label: STATUS_LABEL[status],
  };
}

/** A status's ring beside its own word — a heading, a picker's option:
 * the word names it, the ring only pictures. */
export function statusMark(status: TaskStatus): StatusRingProps {
  return { ...statusRing(status), decorative: true };
}

/** What a row carrying all it can — an epic with both signs — leaves out
 * where the list is narrow, so its title is still read (tasks.css): only
 * what it says another way. The bar beside its count, and the words of the
 * resolved sign beside its ring, told whole by its box. */
const ROW_SPARE = "tasks__row-spare";

/** One task as a list row says it, over what the board publishes: its
 * blockers named by its facts, each found on `board` (one that is not is
 * neither named nor counted), and an epic's mark
 * from how its tasks stand. */
export function taskRowViewOf(view: TaskView, board: HeldBoard, now: number, { query, lastMoves, shown }: RowContext): TaskRowView {
  const task = view.head;
  const epic = task.kind === "epic" && view.facts.epicTasks !== null ? epicMarkOf(view.facts.epicTasks) : null;
  const closed = !board.facts.open.includes(task.status);
  const signs = blockerSignsOf(headsOf(board, view.facts.blockedBy), board.facts).filter((sign) => !closed || sign.kind === "resolved");
  const full = epic !== null && signs.length === 2;
  const labels = labelsUnder(task.labels, query);
  const more = labels.slice(1);
  const over = view.facts.epic === null ? undefined : taskByKey(board, view.facts.epic);
  return {
    id: task.id,
    teamId: task.teamId,
    team: over && isShown(over, shown) ? null : teamSaidIn(shown, task.teamId),
    title: task.title,
    found: rowFoundOf(query.found?.get(task.id), task.title),
    priority: priorityMark(task.priority),
    className: ["tasks__row", closed && "tasks__row--closed", task.status === "cancelled" && "tasks__row--cancelled"].filter(Boolean).join(" "),
    labels: labels.map((name, at) => ({ name, className: at === 0 ? "kd-tag tasks__row-label" : "kd-tag tasks__row-label tasks__row-label--more" })),
    moreLabels: more.length === 0 ? null : { text: `+${more.length}`, label: QUERY_WORDS.moreLabels(more), names: more },
    holder: holderOf(task.assignee, board.facts.person),
    agent: agentOn(task, board.facts),
    age: taskAgeWords(task, lastMoves, now),
    ring: statusRing(task.status),
    blockerSigns: full ? signs.map((sign) => (sign.kind === "resolved" ? { ...sign, wordsClassName: ROW_SPARE } : sign)) : signs,
    epic,
    barClassName: full ? `tasks__epic-bar ${ROW_SPARE}` : "tasks__epic-bar",
  };
}

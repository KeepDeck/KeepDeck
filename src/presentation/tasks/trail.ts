/**
 * The way through the tasks opened, for Back and Forward: by a row, a link,
 * the spotlight, a notification, an agent's pane. A stop is a task, by its
 * uid; a walk through the list, row after row, is one. Where a task was left
 * is kept by the task (`TaskPlace`), not by the stop.
 */
import type { ListPlace } from "@keepdeck/ui-kit/useListPlace";
import type { HeldBoard } from "./boardView";
import type { LinksChoice, MentionsAnswer } from "./linksView";
import { sameQuery, type TaskQuery } from "./queryView";

interface TrailStop {
  uid: string;
  /** The walk goes on from it: the next step takes its place. */
  step: boolean;
}

export interface Trail {
  stops: readonly TrailStop[];
  /** The stop on screen, or the one left last with no task open. */
  at: number;
}

export type TrailStep = "back" | "forward";

/** The trail once the task `uid` is on screen, come to by a `step` of the
 * walk or not; null: none is. The same trail while it stands there already.
 * What was ahead is dropped for another task. */
export function opened(trail: Trail | null, uid: string | null, step: boolean): Trail | null {
  if (trail === null) return uid === null ? null : { stops: [{ uid, step }], at: 0 };
  const now = trail.stops[trail.at];
  if (uid === null) return settled(trail);
  if (now.uid === uid) return trail;
  const behind = trail.stops.slice(0, step && now.step ? trail.at : trail.at + 1);
  // The walk came back to where it began.
  if (behind.length > 0 && behind[behind.length - 1].uid === uid) return { stops: behind, at: behind.length - 1 };
  return { stops: [...behind, { uid, step }], at: behind.length };
}

/** The trail once it is walked to the stop `at`. */
export function walked(trail: Trail, at: number): Trail {
  return settled({ ...trail, at });
}

/** The walk is over where the trail stands: the next step is another stop. */
function settled(trail: Trail): Trail {
  if (!trail.stops[trail.at].step) return trail;
  return { ...trail, stops: trail.stops.map((stop, at) => (at === trail.at ? { ...stop, step: false } : stop)) };
}

/** The stop a step leads to: the nearest one whose task the board still
 * holds and that is not the one on screen already. Null when there is none. */
export function trailTarget(trail: Trail, step: TrailStep, board: Pick<HeldBoard, "tasks">): { at: number; id: string; uid: string; title: string } | null {
  const by = step === "back" ? -1 : 1;
  for (let at = trail.at + by; at >= 0 && at < trail.stops.length; at += by) {
    const { uid } = trail.stops[at];
    const task = board.tasks[uid];
    if (task !== undefined && uid !== trail.stops[trail.at].uid) return { at, id: task.head.id, uid, title: task.head.title };
  }
  return null;
}

export interface TrailView {
  back: { tip: string; disabled: boolean };
  forward: { tip: string; disabled: boolean };
}

/** The card's two arrows, always there; the tip names the task. */
export function trailViewOf(trail: Trail | null, board: Pick<HeldBoard, "tasks">): TrailView {
  const arrow = (step: TrailStep, word: string) => {
    const to = trail && trailTarget(trail, step, board);
    return { tip: to ? `${word} to ${to.id} · ${to.title}` : word, disabled: !to };
  };
  return { back: arrow("back", "Back"), forward: arrow("forward", "Forward") };
}

/** Where on a card a link to another task was pressed. */
export interface LinkPlace {
  /** The card's row it stands in (`cardRowKey`). */
  row: string;
  /** The task it leads to, and which of the row's links to it this was. */
  link: string;
  nth: number;
}

/** Where a card was left. */
export interface CardPlace {
  /** Null while it was not read: only its first rows were there. */
  at: ListPlace | null;
  /** The lines of the activity that were open. */
  openLines: ReadonlySet<string>;
  /** Every parent was shown over the title, not the two ends alone. */
  wholePath: boolean;
  links: LinksChoice;
  /** The link pressed last. */
  pressed: LinkPlace | null;
}

/** Where a task was left, by its card and by the list beside it: each told
 * while that task is open, null until it was. */
export interface TaskPlace {
  card: CardPlace | null;
  list: { at: ListPlace; key: string; query: TaskQuery } | null;
  /** The tasks that named it, as last read: they stand there at once, until
   * they are read again. */
  mentions: MentionsAnswer | null;
}

/** Where a task is come back to. */
export interface ReturnPlace {
  card: CardPlace | null;
  /** Null, and the task's row is brought into view as for any other. */
  list: ListPlace | null;
}

/** The place `left` as it is come back to under the list `key` (`listName`), narrowed by
 * `query`: another list, or one narrowed otherwise, has no such place. */
export function returnPlace(left: TaskPlace | null, key: string | null, query: TaskQuery): ReturnPlace {
  const list = left?.list ?? null;
  return { card: left?.card ?? null, list: list !== null && list.key === key && sameQuery(list.query, query) ? list.at : null };
}

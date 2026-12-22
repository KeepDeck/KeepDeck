/**
 * The way through tasks opened from one another's cards, for Back and
 * Forward. A stop holds its task's uid and the link that was pressed on its
 * card; the trail's rules are here, and when it ends is `screenState`'s.
 */
import type { HeldBoard } from "./boardView";
import type { LinksChoice } from "./linksView";

/** Where on a card a link to another task was pressed. */
export interface TrailPlace {
  /** The card's row it stands in (`cardRowKey`). */
  row: string;
  /** Which of that row's links to the same task it was. */
  nth: number;
  /** The lines of the activity that were open: the row may be under one. */
  openLines: ReadonlySet<string>;
}

interface TrailStop {
  uid: string;
  /** The link pressed there last; null while none was. */
  place: TrailPlace | null;
  /** What was chosen of its links then: the one pressed may be among them. */
  links: LinksChoice | null;
}

export interface Trail {
  stops: readonly TrailStop[];
  /** The stop on screen. */
  at: number;
  /** Whether it was come back to: only then is its link shown again. */
  returned: boolean;
}

export type TrailStep = "back" | "forward";

/** The trail as the open task has it: one that stands on another task is
 * not its. */
export function trailOn(trail: Trail | null, openUid: string | null): Trail | null {
  return trail !== null && trail.stops[trail.at].uid === openUid ? trail : null;
}

/** The trail once a link at `place` of `from`'s card opened `to`, `links`
 * being what was chosen of that card's. What was ahead is dropped. */
export function followed(trail: Trail | null, from: string, place: TrailPlace, links: LinksChoice, to: string): Trail {
  const behind = trailOn(trail, from)?.stops.slice(0, trail?.at) ?? [];
  return { stops: [...behind, { uid: from, place, links }, { uid: to, place: null, links: null }], at: behind.length + 1, returned: false };
}

/** The trail once it stands on the stop `at`. */
export function walked(trail: Trail, at: number): Trail {
  return { ...trail, at, returned: at < trail.at };
}

/** The stop a step leads to: the nearest one whose task the board still
 * holds and that is not the one on screen already. Null when there is none. */
export function trailTarget(trail: Trail, step: TrailStep, board: Pick<HeldBoard, "tasks">): { at: number; id: string; title: string } | null {
  const by = step === "back" ? -1 : 1;
  for (let at = trail.at + by; at >= 0 && at < trail.stops.length; at += by) {
    const { uid } = trail.stops[at];
    const task = board.tasks[uid];
    if (task !== undefined && uid !== trail.stops[trail.at].uid) return { at, id: task.head.id, title: task.head.title };
  }
  return null;
}

export interface TrailView {
  back: { tip: string; disabled: boolean };
  forward: { tip: string; disabled: boolean };
  /** "from task-1232 · its title"; null with nothing behind. */
  from: string | null;
}

/** The trail's line on the card; null when it leads nowhere. */
export function trailViewOf(trail: Trail | null, board: Pick<HeldBoard, "tasks">): TrailView | null {
  if (trail === null) return null;
  const back = trailTarget(trail, "back", board);
  const forward = trailTarget(trail, "forward", board);
  if (back === null && forward === null) return null;
  return {
    back: { tip: back ? `Back to ${back.id}` : "Back", disabled: back === null },
    forward: { tip: forward ? `Forward to ${forward.id}` : "Forward", disabled: forward === null },
    from: back ? `from ${back.id} · ${back.title}` : null,
  };
}

/** The link a card come back to shows again. */
export interface ReturnPlace extends TrailPlace {
  /** The task it leads to; null when that one is gone. */
  link: string | null;
}

/** Where the card on screen was left for the next stop, once it is come back
 * to; null on a card opened in any other way. */
export function returnPlace(trail: Trail | null, board: Pick<HeldBoard, "tasks">): ReturnPlace | null {
  const place = trail?.returned ? trail.stops[trail.at].place : null;
  if (!trail || !place) return null;
  return { ...place, link: board.tasks[trail.stops[trail.at + 1].uid]?.head.id ?? null };
}

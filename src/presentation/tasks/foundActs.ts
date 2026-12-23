/**
 * What may be done with a task the spotlight found, without opening it: what
 * the card changes, and the two links with the task that is open.
 */
import type { BlockerSide } from "../../ipc/generated/tasks/BlockerSide";
import type { PaletteView } from "./palette";
import type { CardLayer } from "./screenState";
import { taskActs } from "./taskActs";
import type { OpenRead, TaskDetailView, TaskPick } from "./taskDetailView";
import { STATUS_LABEL } from "./words";

const WORDS = {
  prompt: (id: string) => `What to do with ${id}…`,
  nothing: (text: string) => `Nothing to do with it matches “${text}”`,
  heading: (id: string, status: string, title: string) => `${id} · ${status} · ${title}`,
  open: "Open",
  withOpen: (id: string) => `With the open ${id}`,
  waitsOn: (id: string) => `It waits on ${id}`,
  waitedOnBy: (id: string) => `${id} waits on it`,
};

/** What the pick of a row does with the found task. */
export type FoundPick =
  | { kind: "open" }
  /** The card's own window, over it. */
  | { kind: "layer"; layer: CardLayer }
  /** It is linked with the open task, its side as named. */
  | { kind: "link"; side: BlockerSide };

const OPEN = "open";
const SIDES: readonly BlockerSide[] = ["blocked-by", "blocks"];
const NO_PICKS: readonly TaskPick[] = [];

/** What the board is asked for that window: with a task open, what it may be
 * linked with on either side. */
export function foundActsPicks(openId: string | null): readonly TaskPick[] {
  return openId === null ? NO_PICKS : SIDES;
}

/** The found task's window. A link with `openId` is offered while the board
 * offers that task to the found one's own picker of the side. */
export function foundActsPick(found: TaskDetailView, candidates: OpenRead["candidates"], openId: string | null): PaletteView {
  const linkable = SIDES.filter((side) => {
    const answered = candidates[side];
    return openId !== null && answered !== undefined && answered !== "failed" && answered.offered.includes(openId);
  });
  return {
    label: found.id,
    placeholder: WORDS.prompt(found.id),
    empty: WORDS.nothing,
    // The links come with the board's answer.
    read: openId === null || SIDES.every((side) => candidates[side] !== undefined),
    names: true,
    sections: [
      {
        id: "found",
        title: WORDS.heading(found.id, STATUS_LABEL[found.status], found.title),
        items: [
          { value: OPEN, name: WORDS.open },
          ...taskActs(found).map(({ id, label, now, refusal }) => ({ value: `act:${id}`, name: label, aside: now ?? undefined, refusal: refusal ?? undefined })),
        ],
      },
      ...(openId === null || linkable.length === 0
        ? []
        : [{ title: WORDS.withOpen(openId), items: linkable.map((side) => ({ value: side, name: side === "blocked-by" ? WORDS.waitsOn(openId) : WORDS.waitedOnBy(openId) })) }]),
    ],
    several: false,
  };
}

/** What the row `value` of that window does; null for none of it. */
export function foundPickOf(found: TaskDetailView, value: string): FoundPick | null {
  if (value === OPEN) return { kind: "open" };
  const side = SIDES.find((one) => one === value);
  if (side !== undefined) return { kind: "link", side };
  const act = taskActs(found).find(({ id }) => `act:${id}` === value);
  return act ? { kind: "layer", layer: act.opens } : null;
}

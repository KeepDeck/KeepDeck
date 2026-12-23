/**
 * The blocker links a transfer drops, as its confirm lists them: what the
 * task waits on, then what waits on it — of it, or of a task under it. Every
 * link is in the lists, a long one's rest behind its count: what the person
 * agrees to is what stands here.
 */
import type { AgreedLinks } from "../../ipc/generated/tasks/AgreedLinks";
import type { TeamTie } from "../../ipc/generated/tasks/TeamTie";
import type { StatusRingProps } from "@keepdeck/ui-kit/StatusRing";
import { taskByKey, type HeldBoard } from "./boardView";
import { TAB_LABEL } from "./linksView";
import { statusRing } from "./taskRowView";
import { FOLD_WORDS } from "./words";

/** A list this long is shown whole. Of a longer one, the first few. */
const SHOWN_WHOLE = 5;
const SHOWN_FIRST = 4;

export interface DroppedLinksView {
  /** That the links go, and what that means. */
  words: string;
  groups: DroppedLinksGroup[];
}

export interface DroppedLinksGroup {
  kind: "waits" | "unblocks";
  heading: string;
  count: string;
  rows: DroppedLinkRow[];
  /** What a long list folds, and the words of its fold; null for none. */
  rest: { rows: DroppedLinkRow[]; more: string; less: string } | null;
}

/** A link by the task at its other end, which stays. */
export interface DroppedLinkRow {
  key: string;
  id: string;
  title: string;
  ring: StatusRingProps | null;
  /** The task under the one that moves whose link it is; null for its own. */
  through: string | null;
}

export function droppedLinksViewOf({ blockers, dependants }: AgreedLinks, board: HeldBoard): DroppedLinksView {
  return {
    words: goneWords(blockers, dependants),
    groups: [groupOf("waits", blockers, board), groupOf("unblocks", dependants, board)].filter(({ rows }) => rows.length > 0),
  };
}

function groupOf(kind: DroppedLinksGroup["kind"], ties: readonly TeamTie[], board: HeldBoard): DroppedLinksGroup {
  const rows = ties.map(({ member, other }): DroppedLinkRow => {
    // One the board does not hold is listed all the same: it is agreed to.
    const head = taskByKey(board, other)?.head;
    return {
      key: `${member ?? ""} ${other}`,
      id: other,
      title: head?.title ?? "",
      ring: head ? statusRing(head.status) : null,
      through: member === null ? null : `through its subtask ${member}`,
    };
  });
  const whole = rows.length <= SHOWN_WHOLE;
  return {
    kind,
    heading: TAB_LABEL[kind],
    count: `${rows.length}`,
    rows: whole ? rows : rows.slice(0, SHOWN_FIRST),
    rest: whole ? null : { rows: rows.slice(SHOWN_FIRST), more: FOLD_WORDS.more(rows.length - SHOWN_FIRST), less: FOLD_WORDS.less },
  };
}

function goneWords(blockers: readonly TeamTie[], dependants: readonly TeamTie[]): string {
  // Counted: a long list is not all in sight.
  const count = blockers.length + dependants.length;
  const links = count === 1 ? "This link is removed" : `These ${count} links are removed`;
  const left = new Set([...blockers, ...dependants].map(({ other }) => other)).size === 1 ? "the task left behind" : "the tasks left behind";
  if (dependants.length === 0) return `${links}: it no longer waits on ${left}.`;
  if (blockers.length === 0) return `${links}: ${left} no longer ${left === "the task left behind" ? "waits" : "wait"} on it.`;
  return `${links}: it and ${left} no longer wait on each other.`;
}

/**
 * The blocker links a transfer drops, as its confirm lists them: what the
 * task waits on, then what waits on it — of it, or of a task under it. Every
 * link is in the lists, a long one's rest behind its count: what the person
 * agrees to is what stands here. One that came since the confirm opened is
 * never behind it: it stands first, marked, and the words count it.
 */
import type { AgreedLinks } from "../../ipc/generated/tasks/AgreedLinks";
import type { TeamTie } from "../../ipc/generated/tasks/TeamTie";
import type { StatusRingProps } from "@keepdeck/ui-kit/StatusRing";
import { taskByKey, type HeldBoard } from "./boardView";
import { TAB_LABEL } from "./linksView";
import { statusRing } from "./taskRowView";
import { FOLD_WORDS } from "./words";

/** Of a long list, the first few are shown. */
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
  /** The mark of one that came since the confirm opened; null for the rest. */
  mark: string | null;
}

/** `opened`: the links there were as the confirm opened. */
export function droppedLinksViewOf({ blockers, dependants }: AgreedLinks, opened: AgreedLinks, board: HeldBoard): DroppedLinksView {
  const groups = [groupOf("waits", blockers, opened.blockers, board), groupOf("unblocks", dependants, opened.dependants, board)];
  const came = groups.flatMap(({ rows }) => rows).filter(({ mark }) => mark !== null).length;
  return {
    words: `${goneWords(blockers, dependants)}${cameWords(came, blockers.length + dependants.length)}`,
    groups: groups.filter(({ rows }) => rows.length > 0),
  };
}

const keyOf = ({ member, other }: TeamTie) => `${member ?? ""} ${other}`;

function groupOf(kind: DroppedLinksGroup["kind"], ties: readonly TeamTie[], opened: readonly TeamTie[], board: HeldBoard): DroppedLinksGroup {
  const known = new Set(opened.map(keyOf));
  const came = ties.filter((tie) => !known.has(keyOf(tie)));
  const rows = [...came, ...ties.filter((tie) => known.has(keyOf(tie)))].map((tie, at): DroppedLinkRow => {
    const { member, other } = tie;
    // One the board does not hold is listed all the same: it is agreed to.
    const head = taskByKey(board, other)?.head;
    return {
      key: keyOf(tie),
      id: other,
      title: head?.title ?? "",
      ring: head ? statusRing(head.status) : null,
      through: member === null ? null : `through its subtask ${member}`,
      mark: at < came.length ? "New" : null,
    };
  });
  const shown = Math.max(SHOWN_FIRST, came.length);
  // A fold that hides one would take the room it saves.
  const whole = rows.length <= shown + 1;
  return {
    kind,
    heading: TAB_LABEL[kind],
    count: `${rows.length}`,
    rows: whole ? rows : rows.slice(0, shown),
    rest: whole ? null : { rows: rows.slice(shown), more: FOLD_WORDS.more(rows.length - shown), less: FOLD_WORDS.less },
  };
}

/** How many of the `count` came since the confirm opened. Said above the
 * lists, as a mark may be scrolled out of sight. */
function cameWords(came: number, count: number): string {
  if (came === 0) return "";
  if (count === 1) return " It is new since you opened this.";
  if (came === count) return " All of them are new since you opened this.";
  return ` ${came} of them ${came === 1 ? "is" : "are"} new since you opened this.`;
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

/**
 * What the open card says of the task's last hand-in: who handed it in,
 * which time, at which comment, and what came of it. Facts of the log, said
 * once: a comment is named by its number, and is not called a report.
 */
import { formatAge, formatElapsed } from "../format";
import type { HandIn } from "../../ipc/generated/tasks/HandIn";
import type { MoveKind } from "../../ipc/generated/tasks/MoveKind";
import { momentOf, type Moment } from "./moment";
import { STATUS_LABEL, authorName, commentWords } from "./words";

export interface HandInWords {
  /** "Handed in", which its property is named by too. */
  label: string;
  /** "by impl-1, 2nd time". */
  by: string;
  /** "comment 6", with its number; null when none went with it. */
  comment: { words: string; n: number } | null;
  at: Moment;
  /** "accepted by lead 40s later"; null while the task is in review. */
  then: string | null;
}

const OUTCOME: Record<MoveKind, string> = {
  accept: "accepted",
  sendBack: "sent back",
  takeBack: "taken back",
  cancel: "cancelled",
  block: `moved to ${STATUS_LABEL.blocked}`,
  park: `moved to ${STATUS_LABEL.backlog}`,
  queue: `moved to ${STATUS_LABEL.todo}`,
  start: "started",
  unblock: "unblocked",
  handIn: "handed in again",
  reopen: "reopened",
  transfer: "transferred",
};

/** `closedAt` is when the task was closed, null while it is open: the card
 * says by whom under its heading, so the same move is not signed twice. */
export function handInWords({ by, at, round, comment, then }: HandIn, closedAt: number | null, now: number, teamName?: (id: string) => string): HandInWords {
  const sender = authorName(by, teamName);
  const outcome = () => {
    if (then === null) return null;
    const who = authorName(then.by, teamName);
    const signed = then.at !== closedAt && !(then.kind === "takeBack" && who === sender);
    return `${OUTCOME[then.kind]}${signed ? ` by ${who}` : ""} ${spanWords(at, then.at)} later`;
  };
  return {
    label: "Handed in",
    by: `by ${sender}${round > 1 ? `, ${ordinal(round)} time` : ""}`,
    comment: comment === null ? null : { words: commentWords(comment), n: comment },
    at: momentOf(at, now),
    then: outcome(),
  };
}

/** How long it took, in one unit: "40s", "20m", "2h". */
function spanWords(from: number, to: number): string {
  return to - from < 60_000 ? formatElapsed(to - from) : formatAge(from, to, "bare");
}

const ORDINALS = new Intl.PluralRules("en", { type: "ordinal" });
const SUFFIX: Partial<Record<Intl.LDMLPluralRule, string>> = { one: "st", two: "nd", few: "rd" };

/** "2nd", "3rd", "11th". */
function ordinal(n: number): string {
  return `${n}${SUFFIX[ORDINALS.select(n)] ?? "th"}`;
}

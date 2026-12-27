import type { Copied } from "../../ipc/generated/terminal/Copied";

/** Why a copy put nothing on the clipboard, where the person is told. */
export type CopyRefusal = Exclude<Copied["kind"], "text" | "nothing">;

/** How long a hole says what passes: a copy refused, a place not reached, a
 * history that lost lines. */
export const NOTICE_MS = 4000;

/** What a terminal's hole has to say. */
export interface HoleStatus {
  /** Its view's copy was refused just now, and why. */
  refused: CopyRefusal | null;
  /** Its view was not taken just now to the hit or the row the person sent it
   * to: the history there could not be read. */
  unreached: boolean;
  /** The person is being told that its terminal's history lost lines for
   * want of room. */
  lost: boolean;
  /** The frame its view is to show could not be read. */
  unreadable: boolean;
  /** The frame its view is to show is late: its history is being read. */
  late: boolean;
}

const REFUSED: Record<CopyRefusal, string> = {
  unreadable: "Couldn't copy — history unreadable",
  tooLarge: "Couldn't copy — text too large",
};

/** Whether the hole says that the history lost lines: neither a copy refused
 * nor a place not reached is said in its place. Its while is counted only
 * then. */
export function saysLost({ refused, unreached, lost }: Pick<HoleStatus, "refused" | "unreached" | "lost">): boolean {
  return refused === null && !unreached && lost;
}

/** How much longer a loss is to be said, in milliseconds: it had `left` when
 * it came to be said at `since`, and is said no more at `now`. */
export function lossLeft(left: number, since: number, now: number): number {
  return Math.max(0, left - (now - since));
}

/** The one thing a hole says, if any: what passes before what stays until
 * it is over, and of each the failure first. */
export function holeStatusWords({ refused, unreached, lost, unreadable, late }: HoleStatus): string | null {
  if (refused !== null) return REFUSED[refused];
  if (unreached) return "Couldn't load that part of history";
  if (saysLost({ refused, unreached, lost })) return "Oldest history dropped to free space";
  if (unreadable) return "Couldn't load history";
  return late ? "Loading history…" : null;
}

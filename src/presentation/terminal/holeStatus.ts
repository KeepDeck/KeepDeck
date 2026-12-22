import type { Copied } from "../../ipc/generated/terminal/Copied";

/** Why a copy put nothing on the clipboard, where the person is told. */
export type CopyRefusal = Exclude<Copied["kind"], "text" | "nothing">;

/** How long a hole says what passes: a copy refused, a history that lost
 * lines. */
export const NOTICE_MS = 4000;

/** What a terminal's hole has to say. */
export interface HoleStatus {
  /** Its view's copy was refused just now, and why. */
  refused: CopyRefusal | null;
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

/** Whether the hole says that the history lost lines: no copy refused is
 * said in its place. Its while is counted only then. */
export function saysLost({ refused, lost }: Pick<HoleStatus, "refused" | "lost">): boolean {
  return refused === null && lost;
}

/** The one thing a hole says, if any: what passes before what stays until
 * it is over, and of each the failure first. */
export function holeStatusWords({ refused, lost, unreadable, late }: HoleStatus): string | null {
  if (refused !== null) return REFUSED[refused];
  if (saysLost({ refused, lost })) return "Oldest history dropped to free space";
  if (unreadable) return "Couldn't load history";
  return late ? "Loading history…" : null;
}

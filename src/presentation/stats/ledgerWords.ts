import type { LedgerLimited } from "../../ipc/generated/usage/LedgerLimited";
import type { LedgerStatus } from "../../ipc/generated/usage/LedgerStatus";
import type { LedgerTrouble } from "../../ipc/generated/usage/LedgerTrouble";
import type { UsageFiles } from "../../ipc/generated/usage/UsageFiles";
import type { UsageFileTrouble } from "../../ipc/generated/usage/UsageFileTrouble";
import { formatMoment } from "../format";

/** Why the usage history cannot be used at the moment, after a colon.
 * `backups`: whether copies of it are listed beside these words. */
export function ledgerTroubleWords(trouble: LedgerTrouble, backups: boolean): string {
  switch (trouble.code) {
    case "newer":
      return "it was last used by a newer KeepDeck. Update KeepDeck to use it.";
    case "gone":
      return `the file usage.sqlite is missing from KeepDeck's folder, but copies of it are there: ${trouble.copies}.${backups ? " Those that can be used are under Backups, each with the command that brings it back." : ""} To start with an empty history instead, move all of them to another folder.`;
    case "full":
      return "the disk is full.";
    case "busy":
      return "another program is using the file, perhaps a second KeepDeck.";
    case "refused":
      return `the file could not be read or written. The log says why.${backups ? " If it stays like this after a restart, a copy can be brought back: see Backups." : ""}`;
    case "stopped":
      return "it stopped working. Restart KeepDeck.";
  }
}

/** Why no copy of the history could be made, after a colon. */
export function limitedWords(limited: LedgerLimited): string {
  switch (limited.code) {
    case "space":
      return `it needs ${gigabytes(limited.needed)} and ${gigabytes(limited.free)} is free.`;
    case "unsound":
      return "the copy was not the same as the original.";
    case "refused":
      return "the copy could not be written. The log says why.";
  }
}

function gigabytes(bytes: number): string {
  return `${(bytes / 1e9).toFixed(2)} GB`;
}

const several = (count: number, one: string, many: string) => (count === 1 ? `1 ${one}` : `${count} ${many}`);

/** How much is not in the figures yet, or null for nothing. */
export function waitingWords(status: LedgerStatus): string | null {
  return status.delayed > 0 ? `${several(status.delayed, "report is", "reports are")} waiting to be added.` : null;
}

/** Said while the figures on screen are those of `at`, for the newest could
 * not be read at `failedAt`. */
export function oldFiguresWords(at: number, failedAt: number): string {
  return `The figures could not be updated and are those of ${formatMoment(at, failedAt)}. KeepDeck tries again by itself.`;
}

/** Said in place of figures that could not be read at all. */
export const NO_FIGURES = "The usage figures could not be read. KeepDeck tries again by itself.";

const AGAIN = "KeepDeck tries again by itself.";

/** What is wrong with each small file beside the history, and what of it the
 * reader notices. */
const FILE_WORDS: Record<keyof UsageFiles, (trouble: UsageFileTrouble) => string> = {
  awards(trouble) {
    switch (trouble.code) {
      case "unreadable":
        return `Your achievements could not be read from achievements.json or its copy, and new ones are not saved. ${AGAIN}`;
      case "notWritten":
        return `New achievements are not being saved: achievements.json could not be written. ${AGAIN}`;
      case "noCopy":
        return `Your achievements are saved, but without a copy beside them. ${AGAIN}`;
      case "damaged":
        return `The file with your achievements was damaged and is kept as ${trouble.keptAs}. They were restored from the copies there are and from your usage history.`;
    }
  },
  digest(trouble) {
    switch (trouble.code) {
      case "unreadable":
        return `The file digest.json could not be read, so no weekly report is sent. ${AGAIN}`;
      case "damaged":
        return `The file digest.json was damaged and is kept as ${trouble.keptAs}. The last weekly report may have come twice.`;
      case "notWritten":
      case "noCopy":
        return `It could not be saved which weekly report was sent last, so it may come again. ${AGAIN}`;
    }
  },
  activity(trouble) {
    switch (trouble.code) {
      case "unreadable":
        return `The file activity.json could not be read, so your streak is not shown. ${AGAIN}`;
      case "damaged":
        return `The file activity.json was damaged and is kept as ${trouble.keptAs}. Your streak may be shorter: earlier days count only by their usage.`;
      case "notWritten":
      case "noCopy":
        return "The days of your streak are not being saved in activity.json. The log says why.";
    }
  },
};

/** Said in place of achievements that cannot be shown; null while they are
 * only not there yet. */
export function noAwardsWords(status: LedgerStatus | null): string | null {
  const trouble = status?.files.awards ?? null;
  return trouble?.code === "unreadable" ? FILE_WORDS.awards(trouble) : null;
}

/** What a reader has to know beside the figures, or null for nothing. */
export function ledgerNotice(status: LedgerStatus, backups: boolean): string | null {
  const said: string[] = [];
  if (status.trouble) said.push(`New usage is not being saved: ${ledgerTroubleWords(status.trouble, backups)}`);
  const waiting = waitingWords(status);
  if (waiting) said.push(waiting);
  if (status.limited) said.push(`No backup of your usage history could be made: ${limitedWords(status.limited)} Until there is one, KeepDeck adds usage but does not update the file's format.`);
  if (status.heldBack > 0) said.push(`${several(status.heldBack, "entry", "entries")} could not be counted and ${status.heldBack === 1 ? "is" : "are"} kept aside.`);
  for (const file of ["awards", "digest", "activity"] as const) {
    const trouble = status.files[file];
    if (trouble) said.push(FILE_WORDS[file](trouble));
  }
  return said.length > 0 ? said.join(" ") : null;
}

import type { UsageRepairNotDone } from "../../ipc/generated/usage/UsageRepairNotDone";
import type { UsageRepairNotNow } from "../../ipc/generated/usage/UsageRepairNotNow";
import type { UsageRepairWhy } from "../../ipc/generated/usage/UsageRepairWhy";
import { ledgerTroubleWords, limitedWords } from "./ledgerWords";

/** What to call the codes of usage that was counted twice. */

const NO_FILE = "the agent's own file of the session is gone or does not match the history";
const TWO_AT_ONCE = "two processes may have worked on the session at the same time";
const DOES_NOT_ADD_UP = "the calls and the totals in the history do not add up";
const NO_MATCH = "the extra usage does not match one run of calls";
const NO_DATES = "the session's file does not say when its processes ran";

const WHY: Record<UsageRepairWhy, string> = {
  notInFile: NO_FILE,
  totalFell: TWO_AT_ONCE,
  notFromItsStart: "KeepDeck did not see the session from its start, or it began too long ago",
  callsUnknown: DOES_NOT_ADD_UP,
  bookedTooLittle: DOES_NOT_ADD_UP,
  notOneRun: NO_MATCH,
  noTotal: NO_MATCH,
  besideAnother: NO_MATCH,
  noDate: NO_DATES,
  noLaterRow: "the session was not opened again since; once it was, KeepDeck looks again at its next start",
  noRunningTime: NO_DATES,
  unknownStart: TWO_AT_ONCE,
  notOneStart: TWO_AT_ONCE,
  anotherProcess: TWO_AT_ONCE,
  callBeforeStart: TWO_AT_ONCE,
  mayBeLost: "some of the calls may be missing from the session's own total",
  grewTooLittle: "some of the calls are missing from the session's own total",
  notHeld: NO_MATCH,
};

/** Why a session's extra usage is not offered, within a sentence. */
export function repairWhyWords(why: UsageRepairWhy): string {
  return WHY[why];
}

/** Why one line stayed as it was. */
export function notDoneWords(why: UsageRepairNotDone): string {
  switch (why.code) {
    case "changed":
      return "It changed in the meantime. What is still counted twice there is listed again.";
    case "notProven":
      return why.why === null ? "Nothing is counted twice there any more." : `It can no longer be proven: ${repairWhyWords(why.why)}.`;
    case "notHeld":
      return "The history no longer holds that much there.";
    case "noBucket":
      return "That part of the history was damaged and set aside, so there is nothing to put it back into.";
    case "unknown":
      return "It is not known any more.";
  }
}

/** Why nothing was changed at all, or why nobody knows whether it was. `backups`: whether copies of the history
 * are listed beside these words. */
export function notNowWords(why: UsageRepairNotNow, backups: boolean): string {
  switch (why.code) {
    case "limited":
      return "Nothing was changed: there is no backup of your usage history from before this version yet.";
    case "noCopy":
      return `Nothing was changed, because no backup could be made: ${limitedWords(why.copy)}`;
    case "trouble":
      return `Nothing was changed: ${ledgerTroubleWords(why.trouble, backups)}`;
    case "unheard":
      return `KeepDeck does not know yet whether this was carried out: ${ledgerTroubleWords(why.trouble, backups)} The list shows it once your usage history can be used again.`;
    case "stopped":
      return `Nothing was changed: ${ledgerTroubleWords({ code: "stopped" }, backups)}`;
  }
}

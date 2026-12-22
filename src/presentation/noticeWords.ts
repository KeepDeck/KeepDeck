import { localDayNamed } from "../domain/usage/time";
import type { LimitNotice } from "../ipc/generated/limits/LimitNotice";
import type { UsageAward } from "../ipc/generated/usage/UsageAward";
import type { UsageDigest } from "../ipc/generated/usage/UsageDigest";
import { achievementRequirement } from "./stats/achievementCaptions";
import { awardIcon, awardTitle } from "./stats/awardNames";
import { groupsOf, totalsOf } from "./stats/usageQuestions";
import { leadingSentences, sessionsSentence, spentSentence, weekDays } from "./stats/weekWords";
import { windowKey, windowLabel } from "./usage/limitWindows";
import { runOutPhrase, windowResetCaption } from "./usage/limitWords";

/** A limit about to run out, as a notification: "claude 5h window hits the
 * limit in ~12m", and when it resets. A later one of the same window takes
 * its place. */
export function limitNoticeWords(notice: LimitNotice): { title: string; body: string; tag: string } {
  const { outAt, judgedAt } = notice;
  return {
    title: `${notice.agent} ${windowLabel(notice, "long")} window ${runOutPhrase(outAt, judgedAt, "join")}`,
    // Only a window that is not over yet is told of.
    body: windowResetCaption({ ...notice, over: false }, judgedAt, "long"),
    tag: `exhaustion:${windowKey(notice)}`,
  };
}

/** An award just won, by the name and for the reason the gallery gives. */
export function awardNoticeWords(award: UsageAward): { title: string; body: string; icon: string; tag: string } {
  return {
    title: `Achievement unlocked: ${awardTitle(award)}`,
    body: achievementRequirement(award),
    icon: awardIcon(award),
    tag: `achievement:${award.id}`,
  };
}

/** How the last week went: what it cost, and the model that led it, or where
 * none did in how many sessions. `week` is its Monday's day ordinal, by which
 * Weekly opens on it. Null where it does not tell of a week at all. */
export function digestNoticeWords({ week: monday, totals, models, incomplete }: UsageDigest): { title: string; body: string; tag: string; week: number } | null {
  const reply = { answers: [totals, models] };
  const [spent, led] = [totalsOf(reply), groupsOf(reply, "model")];
  if (spent === null || led === null) return null;
  const said = [spentSentence(spent), leadingSentences(spent, led) ?? sessionsSentence(spent), ...(incomplete ? ["Some usage could not be counted yet."] : [])];
  const week = localDayNamed(monday);
  return { title: `Your week in KeepDeck · ${weekDays(spent.first, spent.last)}`, body: said.join(" "), tag: `digest:${week}`, week };
}

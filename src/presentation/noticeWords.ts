import type { LimitNotice } from "../ipc/generated/limits/LimitNotice";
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

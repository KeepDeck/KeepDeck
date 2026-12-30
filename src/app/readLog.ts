import { log, type LogTarget } from "../ipc/log";

/** How an agent's last read went: it gave what was asked for, it threw, or
 * what it gave could not be made out. */
export type Went = "read" | "failed" | "unreadable";

/** Says it once when an agent's reads stop working and once when they work
 * again: a line for each would bury the log. `what` is read, in the plural. */
export function createReadLog(target: LogTarget, what: string) {
  const went = new Map<string, Went>();
  return (agent: string, now: Went, why: string): void => {
    const before = went.get(agent) ?? "read";
    went.set(agent, now);
    if (now === before) return;
    log.info(target, now === "read" ? `${agent}'s ${what} are read again` : `${agent}'s ${what} cannot be read: ${why}`);
  };
}

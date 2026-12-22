// What the page has of the usage it was told of, as a reader of it sees it:
// what a session spent, and where a limit's window stands. The scenarios ask
// here and nowhere else, so a page that gets its figures another way changes
// this file, never them.
import type { TokenCounts } from "@keepdeck/plugin-api";
import type { UsageHistorySnapshot } from "../../app/usageHistoryManager";
import type { AppRuntime } from "../../app/runtime";
import type { UsageWindow } from "../../domain/usage";
import { accountWindowKeys, currentSegment, NO_REPORTS } from "../../domain/usage/reportJournal";
import { callsOf, repliedTo, type Host } from "./host";

/** What a session spent, as the page has it: how many calls, and the tokens
 * of each class it has any of. */
export type Spent = { calls: number } & Partial<Record<Exclude<keyof TokenCounts, "total">, number>>;

/** One reading of a window: how much was used, and when it was so. */
export interface Reading {
  usedPct: number;
  at: number;
}

/** A limit's window as the page has it: what it shows as used, and the
 * readings of its current run, oldest first. */
export interface WindowStands {
  usedPct: number;
  run: Reading[];
}

/** Which of an agent's windows: by its length, and its meter if it names
 * one. */
export type WhichWindow = Pick<UsageWindow, "windowMinutes" | "meter">;

/** The page's usage, as a scenario asks for it. */
export interface PageUsage {
  /** Whether the page has the history kept before it started. */
  historyIn(): boolean;
  /** Whether the page was told that usage cannot be saved at the moment. */
  savingFails(): boolean;
  /** What `sessionId` has spent; no calls and no tokens for a session the
   * page knows nothing of. */
  spent(sessionId: string): Spent;
  /** Where the window stands, or null for one the page does not have. */
  window(agent: string, which: WhichWindow): WindowStands | null;
  /** Whether the app has answered for keeping the window's newest reading:
   * what the page has of it now, a launch after this one can have too. */
  windowKept(agent: string, which: WhichWindow): boolean;
}

const CLASSES = ["input", "cacheRead", "cacheWrite", "cacheWrite1h", "output", "reasoning"] as const;

export function pageUsage(
  host: Host,
  runtime: Pick<AppRuntime, "usageManager" | "windowReportJournal">,
  history: () => UsageHistorySnapshot,
): PageUsage {
  const stands = (agent: string, which: WhichWindow): WindowStands | null => {
    const account = runtime.usageManager.getSnapshot().accounts.get(agent);
    if (account?.kind !== "reported") return null;
    const window = account.windows.find(({ windowMinutes, meter }) => windowMinutes === which.windowMinutes && meter === which.meter);
    if (!window) return null;
    const key = accountWindowKeys(agent, account.windows).get(window)?.key ?? "";
    const reports = runtime.windowReportJournal.getSnapshot().byKey.get(key) ?? NO_REPORTS;
    return { usedPct: window.usedPct, run: currentSegment(reports, window).map(({ usedPct, reportedAt }) => ({ usedPct, at: reportedAt })) };
  };
  return {
    historyIn: () => {
      const { status } = history();
      return status !== null && !status.loading && status.trouble === null;
    },
    savingFails: () => (history().status?.trouble ?? null) !== null,
    spent(sessionId) {
      const spent: Spent = { calls: 0 };
      for (const row of history().ledger.events) {
        if (row.sessionId !== sessionId) continue;
        spent.calls += row.calls;
        for (const kind of CLASSES) {
          const tokens = row.tokens[kind] ?? 0;
          if (tokens > 0) spent[kind] = (spent[kind] ?? 0) + tokens;
        }
      }
      return spent;
    },
    window: stands,
    windowKept(agent, which) {
      const newest = stands(agent, which)?.run.slice(-1)[0];
      if (newest === undefined) return false;
      // Both places it is kept in: the window as last shown, and its
      // readings. The app has answered the write that names this reading.
      const answered = (cmd: string) => repliedTo(host, cmd, host.launchedAt()).some((args) => JSON.stringify(args).includes(String(newest.at)));
      const appends = callsOf(host, "usage_reports_append", host.launchedAt()).length;
      return answered("usage_cache_save") && answered("usage_reports_append") && repliedTo(host, "usage_reports_append", host.launchedAt()).length === appends;
    },
  };
}

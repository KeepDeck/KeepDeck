// What the page has of the usage it was told of, as a reader of it sees it:
// what a session spent, and where a limit's window stands. The scenarios ask
// here and nowhere else, so a page that gets its figures another way changes
// this file, never them.
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { isDeepStrictEqual } from "node:util";
import { isJsonRecord, type TokenCounts } from "@keepdeck/plugin-api";
import type { UsageHistorySnapshot } from "../../app/usageHistoryManager";
import type { AppRuntime } from "../../app/runtime";
import type { WindowStanding } from "../../ipc/generated/limits/WindowStanding";
import { latestOccurredAt } from "../../domain/usage/history/ledger";
import { rowTeam, teamHistory, type RowTeam } from "../../domain/usage/stats/teams";
import type { Host } from "./host";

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
export type WhichWindow = Pick<WindowStanding, "windowMinutes" | "meter">;

/** The page's usage, as a scenario asks for it. */
export interface PageUsage {
  /** Whether the page has the history kept before it started. */
  historyIn(): boolean;
  /** Whether the page was told that usage cannot be saved at the moment. */
  savingFails(): boolean;
  /** What `sessionId` has spent; no calls and no tokens for a session the
   * page knows nothing of. */
  spent(sessionId: string): Spent;
  /** When the newest call the page has was made; 0 without any. */
  latest(): number;
  /** The teams `sessionId`'s usage is shown under, each once. */
  teams(sessionId: string): RowTeam[];
  /** Where the window stands, or null for one the page does not have. */
  window(agent: string, which: WhichWindow): WindowStands | null;
  /** Whether the app has kept the window's newest reading: what the page has
   * of it now, a launch after this one can have too. */
  windowKept(agent: string, which: WhichWindow): boolean;
}

const CLASSES = ["input", "cacheRead", "cacheWrite", "cacheWrite1h", "output", "reasoning"] as const;

export function pageUsage(
  host: Host,
  runtime: Pick<AppRuntime, "limits" | "deckStore">,
  history: () => UsageHistorySnapshot,
): PageUsage {
  const stands = (agent: string, which: WhichWindow): WindowStands | null => {
    const account = runtime.limits.getSnapshot()?.agents.find((known) => known.agent === agent)?.account;
    if (account?.kind !== "reported") return null;
    const window = account.windows.find(({ windowMinutes, meter }) => windowMinutes === which.windowMinutes && meter === which.meter);
    return window ? { usedPct: window.usedPct, run: window.observed } : null;
  };
  /** A file of the app's home, or nothing where there is none yet. */
  const fileText = (name: string) => {
    const path = join(host.home, name);
    return existsSync(path) ? readFileSync(path, "utf8") : "";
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
    latest: () => latestOccurredAt(history().ledger.events),
    teams(sessionId) {
      const { journal, workspaces } = runtime.deckStore.getSnapshot();
      const known = teamHistory(journal.records, new Map(workspaces.map(({ id, name }) => [id, name])));
      const teams = history()
        .ledger.events.filter((row) => row.sessionId === sessionId)
        .map((row) => rowTeam(row, known));
      return teams.filter((team, at) => teams.findIndex((other) => isDeepStrictEqual(other, team)) === at);
    },
    window: stands,
    windowKept(agent, which) {
      const newest = stands(agent, which)?.run.slice(-1)[0];
      if (newest === undefined) return false;
      // Both places it is kept in: its readings, a line each, and the
      // accounts as last shown.
      const inJournal = fileText("usage-reports.jsonl")
        .split("\n")
        .some((line) => isReading(line, { agent, ...which }, newest.at));
      return inJournal && fileText("usage-cache.json").includes(String(newest.at));
    },
  };
}

/** Whether a journal's line is the window's reading of `at`. The line being
 * written may be there in part. */
function isReading(line: string, window: WhichWindow & { agent: string }, at: number): boolean {
  let said: unknown;
  try {
    said = JSON.parse(line);
  } catch {
    return false;
  }
  return isJsonRecord(said) && said.agent === window.agent && said.windowMinutes === window.windowMinutes && said.meter === window.meter && said.reportedAt === at;
}

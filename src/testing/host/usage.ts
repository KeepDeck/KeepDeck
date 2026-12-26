// What the app has of the usage it was told of: what a session spent, by the
// scenario's own store, and how the ledger and a limit's window stand, by the
// page. The scenarios ask here and nowhere else, so an app that keeps it
// another way changes this file, never them.
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { isJsonRecord } from "@keepdeck/plugin-api";
import type { TokenCounts } from "../../ipc/generated/usage/TokenCounts";
import type { AppRuntime } from "../../app/runtime";
import type { WindowStanding } from "../../ipc/generated/limits/WindowStanding";
import type { LedgerStatus } from "../../ipc/generated/usage/LedgerStatus";
import type { Place } from "../../ipc/generated/usage/Place";
import type { Host } from "./host";
import { bookedOf, latestBooked } from "./usageStore";

/** What a session spent: how many calls, and the tokens of each class it has
 * any of. */
export type Spent = { calls: number } & Omit<TokenCounts, "total">;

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

/** The team a session's usage was booked under, and how it is known: told
 * with the usage, or taken over from the journal of sessions. */
export type BookedTeam = { kind: "member"; name: string; source: "recorded" | "journal" | "branch" } | { kind: "none" } | { kind: "unknown" };

/** The app's usage, as a scenario asks for it. */
export interface PageUsage {
  /** Whether the page heard that the history kept before it started is in. */
  historyIn(): boolean;
  /** The state of the figures the page heard of last; higher with every later
   * one. */
  rev(): number;
  /** Whether the page was told that usage cannot be saved at the moment. */
  savingFails(): boolean;
  /** What is booked of `sessionId`; no calls and no tokens for a session with
   * no usage. */
  spent(sessionId: string): Spent;
  /** When the newest call that is booked was made; 0 without any. */
  latest(): number;
  /** The teams `sessionId`'s usage is booked under, each once. */
  teams(sessionId: string): BookedTeam[];
  /** Where the window stands, or null for one the page does not have. */
  window(agent: string, which: WhichWindow): WindowStands | null;
  /** Whether the app has kept the window's newest reading: what the page has
   * of it now, a launch after this one can have too. */
  windowKept(agent: string, which: WhichWindow): boolean;
}

const CLASSES = ["input", "cacheRead", "cacheWrite", "cacheWrite1h", "output", "reasoning"] as const;

export function pageUsage(
  host: Host,
  runtime: Pick<AppRuntime, "limits">,
  ledger: { status(): LedgerStatus | null; rev(): number },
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
      const status = ledger.status();
      return status !== null && !status.loading && status.trouble === null;
    },
    rev: () => ledger.rev(),
    savingFails: () => (ledger.status()?.trouble ?? null) !== null,
    spent(sessionId) {
      const spent: Spent = { calls: 0 };
      for (const { calls, tokens } of bookedOf(host.home, sessionId)) {
        spent.calls += calls;
        for (const kind of CLASSES) {
          const counted = tokens[kind] ?? 0;
          if (counted > 0) spent[kind] = (spent[kind] ?? 0) + counted;
        }
      }
      return spent;
    },
    latest: () => latestBooked(host.home),
    teams(sessionId) {
      const teams = bookedOf(host.home, sessionId).map(({ place }) => bookedTeam(place));
      return [...new Map(teams.map((team) => [JSON.stringify(team), team])).values()];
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

function bookedTeam({ team }: Place): BookedTeam {
  if (team === undefined || team === null) return { kind: "unknown" };
  return team.kind === "none" ? { kind: "none" } : { kind: "member", name: team.name, source: team.inferred ?? "recorded" };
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

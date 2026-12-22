import { describe, expect, it } from "vitest";
import { usageEvent as event, type UsageRowOverrides } from "../../domain/usage/history/event.testSupport";
import type { UsageStep } from "../../domain/usage/stats/fold";
import { localDayNumber, localDayStart, localHourStart } from "../../domain/usage/time";
import { inZone } from "../../domain/usage/time.testSupport";
import type { WindowStanding } from "../../ipc/generated/limits/WindowStanding";
import { agentLimits, DAY, extraUsage, HOUR, LIMITS_NOW as NOW, limitsStanding, MINUTE } from "../usage/limits.testSupport";
import { limitGroups, windowSteps } from "./limitRows";

const rowsOf = (windows: Partial<WindowStanding>[], usage: UsageRowOverrides[] = []) =>
  limitGroups(limitsStanding([agentLimits("codex", windows)]), usage.map((row) => event({ agent: "codex", ...row }))).flatMap((group) => group.rows);
const spent = (steps: UsageStep[] | null | undefined) => (steps ?? []).reduce((sum, step) => sum + step.costUsd, 0);
const tokens = (steps: UsageStep[] | null | undefined) => (steps ?? []).reduce((sum, step) => sum + step.tokensLessCacheReads, 0);

describe("the Limits tab's groups", () => {
  it("gives a card to each provider with something to show, and only to those", () => {
    const billed = { agent: "opencode", reportedAt: NOW, old: false, account: { kind: "unavailable" as const } };
    const wallet = agentLimits("kimi", [], { extraUsage: extraUsage() });
    const groups = limitGroups(limitsStanding([agentLimits("claude", [{}]), agentLimits("codex", []), wallet, billed]), []);
    expect(groups.map((group) => [group.agent.agent, group.rows.length])).toEqual([["claude", 1], ["kimi", 0]]);
  });

  it("lists the account's own windows first, shortest first, then those of one model", () => {
    const rows = rowsOf([{ windowMinutes: null, scope: "quota" }, { windowMinutes: 10_080 }, { windowMinutes: 300 }]);
    expect(rows.map((row) => [row.window.windowMinutes, row.window.scope])).toEqual([[300, undefined], [10_080, undefined], [null, "quota"]]);
  });
});

describe("this machine's usage beside a window", () => {
  it("counts only its own agent's, and only inside the window", () => {
    // A 5h window with two hours to go: it began three hours ago.
    const [row] = rowsOf([{ resetsAt: NOW + 2 * HOUR }], [
      { occurredAt: NOW - HOUR, tokens: { input: 100 } },
      { occurredAt: NOW - 2 * HOUR, sessionId: "s2", rootSessionId: "s2", tokens: { output: 50 }, costUsd: 0.5 },
      { occurredAt: NOW - 4 * HOUR, tokens: { input: 9_999 }, costUsd: 9 }, // before it began
      { agent: "claude", occurredAt: NOW - HOUR, tokens: { input: 7_777 }, costUsd: 7 },
    ]);
    expect(row?.span).toEqual({ from: NOW - 3 * HOUR, to: NOW + 2 * HOUR });
    expect([spent(row?.usage), tokens(row?.usage)]).toEqual([0.5, 150]);
  });

  it("goes by where the window began as told, not by its length", () => {
    const [row] = rowsOf([{ beginsAt: NOW - 31 * DAY, resetsAt: NOW + DAY, windowMinutes: 43_200 }], [
      { occurredAt: NOW - 30.5 * DAY, costUsd: 3 },
    ]);
    expect(row?.span).toEqual({ from: NOW - 31 * DAY, to: NOW + DAY });
    expect(spent(row?.usage)).toBe(3);
  });

  // A reset long past once showed a week of usage as a 5h window's own.
  it("is not counted for a window that is over, nor for one whose bounds are not known", () => {
    const usage = [{ occurredAt: NOW - 30 * MINUTE }];
    const none = { span: null, usage: null };
    expect(rowsOf([{ resetsAt: NOW - HOUR, over: true }], usage)).toMatchObject([none]);
    expect(rowsOf([{ resetsAt: null }, { windowMinutes: null }], usage)).toMatchObject([none, none]);
  });

  it("is never claimed for one model's window, which keeps its clock", () => {
    const [row] = rowsOf([{ resetsAt: NOW + 3 * DAY, windowMinutes: 10_080, scope: "opus" }], [{ occurredAt: NOW - HOUR, costUsd: 5 }]);
    expect(row).toMatchObject({ span: { from: NOW - 4 * DAY, to: NOW + 3 * DAY }, usage: null });
  });

  it("steps through a week by calendar day, and through a 5h window by the hour", () => {
    inZone("Asia/Nicosia", () => {
      // A week that began a day and a half ago, and a 5h window two hours in.
      const [short, long] = rowsOf(
        [{ resetsAt: NOW + 5.5 * DAY, windowMinutes: 10_080 }, { resetsAt: NOW + 3 * HOUR }],
        [
          { occurredAt: NOW - 30 * MINUTE, costUsd: 2 },
          { occurredAt: NOW - 30 * HOUR, costUsd: 1 },
          { occurredAt: NOW - 3 * DAY, costUsd: 50 }, // before the week began
        ],
      );
      const days = long?.usage ?? [];
      expect(spent(days)).toBe(3);
      // Each step opens at a local midnight, the first one the day the week began, the last today.
      expect(days.every((step) => step.start === localDayStart(localDayNumber(step.start)))).toBe(true);
      expect(days[0]?.start).toBe(localDayStart(localDayNumber(NOW - 1.5 * DAY)));
      expect(days[days.length - 1]?.start).toBe(localDayStart(localDayNumber(NOW)));
      expect(spent(short?.usage)).toBe(2);
      expect(short?.usage?.map((step) => step.start)).toEqual([localHourStart(NOW - 2 * HOUR), localHourStart(NOW - HOUR), localHourStart(NOW)]);
    });
  });

  it("tells a window of two days or more by the day, a shorter one by the hour", () => {
    const steps = (hours: number) => windowSteps({ from: NOW, to: NOW + hours * HOUR });
    expect([steps(48), steps(47), steps(5)]).toEqual(["day", "hour", "hour"]);
  });
});

import { describe, expect, it } from "vitest";
import type { WindowStanding } from "../../ipc/generated/limits/WindowStanding";
import type { UsageAnswer } from "../../ipc/generated/usage/UsageAnswer";
import { agentLimits, DAY, extraUsage, HOUR, LIMITS_NOW as NOW, limitsStanding, MINUTE } from "../usage/limits.testSupport";
import { limitGroups, windowQuestions, windowSteps } from "./limitRows";
import { replyOf, windowAnswer } from "./usageReply.testSupport";

const rowsOf = (windows: Partial<WindowStanding>[], answers: UsageAnswer[] = []) =>
  limitGroups(limitsStanding([agentLimits("codex", windows)]), replyOf(answers)).flatMap((group) => group.rows);
/** An answer for a window of codex; nobody looks at its steps here. */
const answered = (from: number, to: number, agent = "codex") => windowAnswer({ agent, from, to }, []);

describe("the Limits tab's groups", () => {
  it("gives a card to each provider with something to show, and only to those", () => {
    const billed = { agent: "opencode", reportedAt: NOW, old: false, account: { kind: "unavailable" as const } };
    const wallet = agentLimits("kimi", [], { extraUsage: extraUsage() });
    const groups = limitGroups(limitsStanding([agentLimits("claude", [{}]), agentLimits("codex", []), wallet, billed]), null);
    expect(groups.map((group) => [group.agent.agent, group.rows.length])).toEqual([["claude", 1], ["kimi", 0]]);
  });

  it("lists the account's own windows first, shortest first, then those of one model", () => {
    const rows = rowsOf([{ windowMinutes: null, scope: "quota" }, { windowMinutes: 10_080 }, { windowMinutes: 300 }]);
    expect(rows.map((row) => [row.window.windowMinutes, row.window.scope])).toEqual([[300, undefined], [10_080, undefined], [null, "quota"]]);
  });
});

describe("this machine's usage beside a window", () => {
  const [from, to] = [NOW - 3 * HOUR, NOW + 2 * HOUR];

  it("is the answer for that window of that agent", () => {
    const mine = answered(from, to);
    const [short, long] = rowsOf([{ resetsAt: to }, { resetsAt: NOW + DAY, windowMinutes: 10_080 }], [answered(from, to, "claude"), answered(NOW - 6 * DAY, NOW + DAY), mine]);
    expect(short).toMatchObject({ span: { from, to } });
    expect(short?.used).toBe(mine);
    expect(long?.used?.question).toMatchObject({ from: NOW - 6 * DAY });
    expect(rowsOf([{ resetsAt: to }])[0]?.used).toBeNull();
  });

  it("stands while the window's bounds move a little, and never for the next window", () => {
    const before = answered(from - 90_000, to - 90_000);
    expect(rowsOf([{ resetsAt: to }], [before])[0]?.used).toBe(before);
    // The one that ended as this one began, and one reset early.
    for (const moved of [5 * HOUR, HOUR]) expect(rowsOf([{ resetsAt: to }], [answered(from - moved, to - moved)])[0]?.used).toBeNull();
  });

  it("is told apart for two limits alike, each by the nearest", () => {
    const [one, other] = [answered(from, to), answered(from + 5 * MINUTE, to + 5 * MINUTE)];
    const rows = rowsOf([{ resetsAt: to + 5 * MINUTE + 1_000, meter: "b" }, { resetsAt: to + 1_000, meter: "a" }], [one, other]);
    expect(rows.map((row) => [row.window.meter, row.used === other])).toEqual([["b", true], ["a", false]]);
    expect(rows[1]?.used).toBe(one);
  });

  // A reset long past once showed a week of usage as a 5h window's own.
  it("is not told of a window that is over, of one whose bounds are not known, nor of one model's, which keeps its clock", () => {
    const answers = [answered(from, to), answered(NOW - 6 * HOUR, NOW - HOUR)];
    const none = { span: null, used: null };
    expect(rowsOf([{ resetsAt: NOW - HOUR, over: true }, { resetsAt: null }], answers)).toMatchObject([none, none]);
    expect(rowsOf([{ windowMinutes: null }], answers)).toMatchObject([none]);
    expect(rowsOf([{ resetsAt: to, scope: "opus" }], answers)).toMatchObject([{ span: { from, to }, used: null }]);
  });

  it("tells a window of two days or more by the day, a shorter one by the hour", () => {
    const steps = (hours: number) => windowSteps({ from: NOW, to: NOW + hours * HOUR });
    expect([steps(48), steps(47), steps(5)]).toEqual(["day", "hour", "hour"]);
  });
});

describe("what is asked of the windows", () => {
  const standing = (...windows: Partial<WindowStanding>[]) => limitsStanding([agentLimits("codex", windows)]);
  const moved = (ms: number) => standing({ resetsAt: NOW + 2 * HOUR + ms });

  it("is one question for each that has a beginning and an end and is of all models", () => {
    const month = { beginsAt: NOW - 31 * DAY, resetsAt: NOW + DAY, windowMinutes: 43_200 };
    const asked = windowQuestions(standing({}, month, { scope: "opus" }, { resetsAt: null }, { resetsAt: NOW - HOUR, over: true }), []);
    expect(asked).toEqual([
      { kind: "window", agent: "codex", from: NOW - 3 * HOUR, to: NOW + 2 * HOUR },
      // By where it began as told, not by its length.
      { kind: "window", agent: "codex", from: NOW - 31 * DAY, to: NOW + DAY },
    ]);
  });

  it("is asked anew once in 25 readings that each move the reset by 3 s", () => {
    let asked = windowQuestions(moved(0), []);
    const all = new Set([asked]);
    for (let reading = 1; reading <= 25; reading += 1) {
      asked = windowQuestions(moved(reading * 3_000), asked);
      all.add(asked);
    }
    // Held against what was asked last, not against the reading before.
    expect([...all].map(([question]) => question?.to)).toEqual([NOW + 2 * HOUR, NOW + 2 * HOUR + 60_000]);
  });

  it("is asked at once of a new window, and leaves the question of the others as it is", () => {
    const week = { resetsAt: NOW + DAY, windowMinutes: 10_080 };
    const asked = windowQuestions(standing({}, week), []);
    const next = windowQuestions(standing({ resetsAt: NOW + 7 * HOUR }, week), asked);
    expect(next.map((question) => question.to)).toEqual([NOW + 7 * HOUR, NOW + DAY]);
    expect(next[1]).toBe(asked[1]);
    expect(windowQuestions(standing(week), next)).toEqual([asked[1]]);
  });

  it("comes to rest over two limits with the same bounds", () => {
    // It is held against its own last word while the tab renders.
    const twins = standing({ meter: "a" }, { meter: "b" });
    let asked = windowQuestions(twins, []);
    for (let render = 0; render < 2; render += 1) asked = windowQuestions(twins, asked);
    expect(asked).toHaveLength(2);
    expect(windowQuestions(twins, asked)).toBe(asked);
  });

  it("is nothing, and the same nothing, without any limit", () => {
    const none = windowQuestions(null, []);
    expect(none).toEqual([]);
    expect(windowQuestions(standing(), none)).toBe(none);
  });
});

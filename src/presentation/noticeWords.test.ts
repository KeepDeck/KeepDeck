import { describe, expect, it } from "vitest";
import type { LimitNotice } from "../ipc/generated/limits/LimitNotice";
import { DAY, HOUR, LIMITS_NOW as NOW, MINUTE } from "./usage/limits.testSupport";
import { limitNoticeWords } from "./noticeWords";

const words = (over: Partial<LimitNotice> = {}) =>
  limitNoticeWords({ agent: "codex", windowMinutes: 10_080, outAt: NOW + 40 * MINUTE, resetsAt: NOW + 2 * DAY, judgedAt: NOW, ...over });

describe("limitNoticeWords", () => {
  it("says which limit runs out, in how long, and when it resets, counted from when it was judged", () => {
    expect(words()).toMatchObject({ title: "codex week window hits the limit in ~40m", body: "resets in 2d 0h" });
    expect(words({ judgedAt: NOW + 10 * MINUTE, resetsAt: NOW + HOUR })).toMatchObject({
      title: "codex week window hits the limit in ~30m", body: "resets in 50m",
    });
  });

  it("says that a limit is reached, and a plan's allowance as such", () => {
    expect(words({ outAt: NOW, windowMinutes: null, resetsAt: null })).toMatchObject({
      title: "codex plan window limit reached", body: "plan allowance",
    });
  });

  it("lets a later notice of the same window take the place of the one before, and of no other", () => {
    expect(words({ outAt: NOW + MINUTE }).tag).toBe(words().tag);
    const others = [{ agent: "claude" }, { windowMinutes: 300 }, { scope: "opus" }, { meter: "primary" }, { ordinal: 1 }];
    expect(new Set([words(), ...others.map(words)].map((said) => said.tag)).size).toBe(others.length + 1);
  });
});

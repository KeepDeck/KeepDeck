import { describe, expect, it, vi } from "vitest";
import type { LimitNotice } from "../ipc/generated/limits/LimitNotice";
import { LIMITS_NOW, MINUTE } from "../presentation/usage/limits.testSupport";
import type { LimitsAsk } from "./limitsFeed";
import type { NotifyInput } from "./notificationCenter";

vi.mock("../ipc/log", () => ({ log: { warn: vi.fn() } }));
import { createNoticeCarrier } from "./noticeCarrier";

const notice: LimitNotice = {
  agent: "claude", windowMinutes: 300, outAt: LIMITS_NOW + 12 * MINUTE, resetsAt: LIMITS_NOW + 155 * MINUTE, judgedAt: LIMITS_NOW,
};
const announce = (attempt: number): LimitsAsk => ({ kind: "announce", attempt, notice });
const settled = () => new Promise((resolve) => setTimeout(resolve, 0));

function carrier({ settingsReady = () => Promise.resolve(), takes = true } = {}) {
  const notify = vi.fn<(input: NotifyInput) => boolean>(() => takes);
  const announced = vi.fn((_attempt: number, _shown: boolean) => Promise.resolve());
  let ask: (ask: LimitsAsk) => void = () => {};
  const created = createNoticeCarrier({
    feed: { onAsk: (listener) => ((ask = listener), () => (ask = () => {})) },
    announced,
    settingsReady,
    notify,
  });
  return { created, notify, answers: () => announced.mock.calls, ask: (word: LimitsAsk) => ask(word) };
}

describe("the notice carrier", () => {
  it("tells the user, and answers at once that something took it", async () => {
    const { notify, answers, ask } = carrier();
    await settled();
    ask(announce(4));
    expect(notify.mock.calls).toEqual([[{
      title: "claude 5h window hits the limit in ~12m",
      body: "resets in 2h 35m",
      icon: "⏳",
      severity: "warning",
      source: { type: "stats", tab: "limits" },
      tag: expect.stringMatching(/^exhaustion:/),
    }]]);
    expect(answers()).toEqual([[4, true]]);
  });

  it("answers that nothing took it, and tells it again when asked again", async () => {
    const { notify, answers, ask } = carrier({ takes: false });
    await settled();
    ask(announce(1));
    ask(announce(2));
    expect(notify).toHaveBeenCalledTimes(2);
    expect(answers()).toEqual([[1, false], [2, false]]);
  });

  it("refuses at once while the settings are not loaded, and tells no one", async () => {
    let load = () => {};
    const { notify, answers, ask } = carrier({ settingsReady: () => new Promise((resolve) => (load = resolve)) });
    ask(announce(1));
    expect(answers()).toEqual([[1, false]]);
    expect(notify).not.toHaveBeenCalled();
    load();
    await settled();
    ask(announce(2));
    expect(answers()[1]).toEqual([2, true]);
  });

  it("goes by the default settings when they cannot be loaded, rather than never telling", async () => {
    const { answers, ask } = carrier({ settingsReady: () => Promise.reject(new Error("unreadable")) });
    await settled();
    ask(announce(1));
    expect(answers()).toEqual([[1, true]]);
  });

  it("leaves reads to the reader, and tells nothing once disposed", async () => {
    const { created, notify, answers, ask } = carrier();
    await settled();
    ask({ kind: "read", attempt: 1, agent: "claude" });
    created.dispose();
    ask(announce(2));
    expect([notify.mock.calls, answers()]).toEqual([[], []]);
  });
});

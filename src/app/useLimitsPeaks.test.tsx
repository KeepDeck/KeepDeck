// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { LimitsPeaks } from "../ipc/generated/limits/LimitsPeaks";
import type { LimitsStanding } from "../ipc/generated/limits/LimitsStanding";
import { limitsStanding } from "../presentation/usage/limits.testSupport";

const limitsPeaks = vi.hoisted(() => vi.fn<(from: string, to: string) => Promise<LimitsPeaks | null>>());
vi.mock("../ipc/limits", () => ({ limitsPeaks }));
vi.mock("../ipc/log", () => ({ log: { warn: vi.fn() } }));
import { AppRuntimeProvider } from "./runtimeContext";
import { useLimitsPeaks } from "./useLimitsPeaks";

type Days = [from: string, to: string];
const LAST_WEEK: Days = ["2026-11-02", "2026-11-08"];
const THIS_WEEK: Days = ["2026-11-09", "2026-11-11"];
const peaksOf = (knownSince: number): LimitsPeaks => ({ peaks: [], knownSince, laterKnown: [] });

describe("useLimitsPeaks", () => {
  let root: Root;
  let standing: LimitsStanding | null;
  const listeners = new Set<() => void>();
  const seen: { peaks: LimitsPeaks | null } = { peaks: null };

  beforeEach(() => {
    root = createRoot(document.createElement("div"));
    standing = null;
    seen.peaks = null;
    limitsPeaks.mockReset();
  });
  afterEach(() => act(() => root.unmount()));

  const feed = {
    start: () => Promise.resolve(),
    getSnapshot: () => standing,
    subscribe: (listener: () => void) => (listeners.add(listener), () => listeners.delete(listener)),
    onAsk: () => () => {},
  };
  function Reader({ days: [from, to] }: { days: Days }) {
    seen.peaks = useLimitsPeaks(from, to);
    return null;
  }
  const settle = (body: () => void) => act(async () => body());
  const show = (days: Days) =>
    settle(() => root.render(createElement(AppRuntimeProvider, { runtime: { limits: feed } }, createElement(Reader, { days }))));
  const told = (next: LimitsStanding) =>
    settle(() => {
      standing = next;
      for (const listener of [...listeners]) listener();
    });

  it("asks for the days it is given", async () => {
    limitsPeaks.mockResolvedValue(peaksOf(1));
    await show(LAST_WEEK);
    expect(limitsPeaks.mock.calls).toEqual([LAST_WEEK]);
    expect(seen.peaks).toEqual(peaksOf(1));
  });

  it("asks again each time the limits are told, so a new reading shows without a restart", async () => {
    limitsPeaks.mockResolvedValueOnce(peaksOf(1)).mockResolvedValueOnce(peaksOf(2));
    await show(THIS_WEEK);
    await told(limitsStanding([], 5, 1));
    expect(limitsPeaks).toHaveBeenCalledTimes(2);
    expect(seen.peaks).toEqual(peaksOf(2));
  });

  it("shows nothing of the week before while the next one is read", async () => {
    let answer: (peaks: LimitsPeaks) => void = () => {};
    limitsPeaks.mockResolvedValueOnce(peaksOf(1)).mockReturnValueOnce(new Promise((resolve) => (answer = resolve)));
    await show(THIS_WEEK);
    await show(LAST_WEEK);
    expect(seen.peaks).toBeNull();
    await act(async () => answer(peaksOf(2)));
    expect(seen.peaks).toEqual(peaksOf(2));
  });
});

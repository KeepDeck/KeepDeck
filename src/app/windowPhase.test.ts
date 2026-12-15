// @vitest-environment happy-dom
import { afterEach, describe, expect, it, vi } from "vitest";
import type { WindowPhase } from "../ipc/generated/window/WindowPhase";
import { log } from "../ipc/log";
import { RESUBSCRIBE_MS } from "./keptSubscription";
import { createWindowPhase, SHELL_HEIGHT, SHELL_WIDTH, type WindowPhaseOnPage } from "./windowPhase";

/** The settled window `n`, its view `width` × `height`. */
const settled = (n: number, width: number, height: number): WindowPhase => ({
  settled: true,
  n,
  view: { width, height },
});

/** The page's window resized to a viewport of `width` × `height`. */
function resize(width: number, height: number) {
  Object.defineProperties(window, {
    innerWidth: { configurable: true, value: width },
    innerHeight: { configurable: true, value: height },
  });
  window.dispatchEvent(new Event("resize"));
}

/** The shell's variables on the root, as they stand. */
const shell = () => ({
  width: document.documentElement.style.getPropertyValue(SHELL_WIDTH),
  height: document.documentElement.style.getPropertyValue(SHELL_HEIGHT),
});

let owner: WindowPhaseOnPage | null = null;

/** The owner started on this page, in a viewport of `width` × `height`, and
 *  how the window's door tells it a phase — the door's subscriptions, each
 *  made as `subscribe` answers it. */
function started(width: number, height: number, subscribe = vi.fn(() => Promise.resolve())) {
  resize(width, height);
  let tell: (phase: WindowPhase) => void = () => {
    throw new Error("the owner never subscribed");
  };
  owner = createWindowPhase({
    subscribe: (onPhase) => {
      tell = onPhase;
      return subscribe();
    },
  });
  owner.start(document);
  return { owner, tell: (phase: WindowPhase) => tell(phase), subscribe };
}

afterEach(() => {
  owner?.dispose();
  owner = null;
  document.documentElement.style.removeProperty(SHELL_WIDTH);
  document.documentElement.style.removeProperty(SHELL_HEIGHT);
  vi.useRealTimers();
  vi.restoreAllMocks();
});

describe("the window's phase on the page", () => {
  it("lays the shell as shellBox decides: in the settled window's view, to the fraction", () => {
    const { owner, tell } = started(1280, 800);
    expect(shell(), "no phase heard: the shell follows the viewport").toEqual({ width: "", height: "" });
    expect(owner.inView()).toBeNull();

    tell(settled(3, 1280.5, 799.5));
    expect(shell()).toEqual({ width: "1280.5px", height: "799.5px" });
    expect(owner.inView()).toBe(3);

    tell(settled(4, 1100, 700));
    expect(shell(), "the viewport is far from the new view").toEqual({ width: "", height: "" });
    expect(owner.inView()).toBeNull();
  });

  it("holds the fact in the same run as the shell: a listener told after reads both agreeing", () => {
    const { owner, tell } = started(1280, 800);
    const read: { shell: ReturnType<typeof shell>; inView: number | null }[] = [];
    owner.subscribe(() => read.push({ shell: shell(), inView: owner.inView() }));

    tell(settled(5, 1280, 800));
    tell({ settled: false, n: 5, view: { width: 1280, height: 800 } });

    expect(read).toEqual([
      { shell: { width: "1280px", height: "800px" }, inView: 5 },
      { shell: { width: "", height: "" }, inView: null },
    ]);
  });

  it("decides anew on a resize of the page's window", () => {
    const { owner, tell } = started(1280, 800);
    tell(settled(6, 1280, 800));
    let told = 0;
    owner.subscribe(() => (told += 1));

    // A live resize starts: the viewport leaves the view by a px or more.
    resize(1279, 800);
    expect(shell()).toEqual({ width: "", height: "" });
    expect(owner.inView()).toBeNull();

    // The viewport back within a px of the view the window settled in.
    resize(1280, 800);
    expect(shell()).toEqual({ width: "1280px", height: "800px" });
    expect(owner.inView()).toBe(6);
    expect(told, "each resize lays the shell anew and says so").toBe(2);
  });

  it("says where the shell stands each time that changes or the window settles anew, with what it was told", () => {
    const info = vi.spyOn(log, "info").mockImplementation(() => {});
    const { tell } = started(1280, 772);
    tell(settled(1, 1280, 800));
    tell(settled(2, 1280, 800));
    tell(settled(3, 1280, 772));
    resize(1280, 772);
    expect(info.mock.calls).toEqual([
      ["web:window", 'the shell stands in the viewport: the window {"settled":true,"n":1,"view":{"width":1280,"height":800}}, the viewport {"width":1280,"height":772}'],
      ["web:window", 'the shell stands in the viewport: the window {"settled":true,"n":2,"view":{"width":1280,"height":800}}, the viewport {"width":1280,"height":772}'],
      ["web:window", 'the shell stands in the view of the settled window 3: the window {"settled":true,"n":3,"view":{"width":1280,"height":772}}, the viewport {"width":1280,"height":772}'],
    ]);
  });

  it("subscribes again after a subscription that failed, and lays the shell by what the new one hears", async () => {
    vi.useFakeTimers();
    const warn = vi.spyOn(log, "warn").mockImplementation(() => {});
    const subscribe = vi.fn(() => Promise.resolve());
    subscribe.mockRejectedValueOnce(new Error("no app"));
    const { owner, tell } = started(1280, 800, subscribe);
    await vi.advanceTimersByTimeAsync(0);
    expect(warn).toHaveBeenCalledWith("web:window", expect.stringContaining("no app"));

    await vi.advanceTimersByTimeAsync(RESUBSCRIBE_MS);
    expect(subscribe).toHaveBeenCalledTimes(2);
    tell(settled(8, 1280, 800));
    expect(shell()).toEqual({ width: "1280px", height: "800px" });
    expect(owner.inView()).toBe(8);
  });

  it("drops the fact once the phase leaves settled", () => {
    const { owner, tell } = started(1280, 800);
    tell(settled(7, 1280, 800));
    expect(owner.inView()).toBe(7);

    tell({ settled: false, n: 7, view: { width: 1280, height: 800 } });
    expect(owner.inView()).toBeNull();
    expect(shell()).toEqual({ width: "", height: "" });
  });
});

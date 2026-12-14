import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { HINT_SHOWN_MS, type Hint } from "../presentation/hints";
import { createHintChannel, type HintChannel } from "./hintChannel";

const REFUSED: Hint = { kind: "stageFailed", fault: { kind: "refused", why: { kind: "noChrome" } } };
const UNREACHABLE: Hint = { kind: "stageFailed", fault: { kind: "unreachable" } };
/** The plaque: a team's shape changed, with its Undo. */
const PLAQUE: Hint = { kind: "shaped", workspaceId: "ws-1", team: "team-1", step: { kind: "evenGrid" } };

let channel: HintChannel;
beforeEach(() => {
  vi.useFakeTimers();
  channel = createHintChannel();
});
afterEach(() => {
  channel.dispose();
  vi.useRealTimers();
});

describe("the hint channel", () => {
  it("shows nothing until a hint is shown", () => {
    expect(channel.current()).toBeNull();
  });

  it("shows a hint at once, telling its listeners, and the same hint until it changes", () => {
    const heard = vi.fn();
    channel.subscribe(heard);
    channel.show(REFUSED);
    expect(channel.current()).toBe(REFUSED);
    expect(heard).toHaveBeenCalledOnce();
    // A stable snapshot: what a reader of the store compares.
    expect(channel.current()).toBe(channel.current());
  });

  it("keeps a hint for eight seconds, then takes it down and tells its listeners", () => {
    const heard = vi.fn();
    channel.subscribe(heard);
    channel.show(REFUSED);
    vi.advanceTimersByTime(7_999);
    expect(channel.current()).toBe(REFUSED);
    expect(heard).toHaveBeenCalledOnce();
    vi.advanceTimersByTime(1);
    expect(channel.current()).toBeNull();
    expect(heard).toHaveBeenCalledTimes(2);
  });

  it("shows a second hint in place of the first, telling its listeners, for its own HINT_SHOWN_MS", () => {
    const heard = vi.fn();
    channel.subscribe(heard);
    channel.show(REFUSED);
    vi.advanceTimersByTime(5_000);
    channel.show(UNREACHABLE);
    expect(channel.current()).toBe(UNREACHABLE);
    // A reader drawing the first is told the shown hint changed, though the
    // channel was never empty between them.
    expect(heard).toHaveBeenCalledTimes(2);
    // Where the first would have gone, the second stays.
    vi.advanceTimersByTime(HINT_SHOWN_MS - 5_000);
    expect(channel.current()).toBe(UNREACHABLE);
    vi.advanceTimersByTime(5_000 - 1);
    expect(channel.current()).toBe(UNREACHABLE);
    vi.advanceTimersByTime(1);
    expect(channel.current()).toBeNull();
  });

  it("stops being told: a listener that left hears nothing more", () => {
    const heard = vi.fn();
    const leave = channel.subscribe(heard);
    leave();
    channel.show(REFUSED);
    vi.advanceTimersByTime(HINT_SHOWN_MS);
    expect(heard).not.toHaveBeenCalled();
  });

  it("takes the plaque down at once on a key the agent gets, or text, telling its listeners — never on a Cmd chord", () => {
    const heard = vi.fn();
    channel.subscribe(heard);
    channel.show(PLAQUE);
    channel.heard({ kind: "key", meta: true });
    expect(channel.current()).toBe(PLAQUE);
    expect(heard).toHaveBeenCalledOnce();
    channel.heard({ kind: "key", meta: false });
    expect(channel.current()).toBeNull();
    expect(heard).toHaveBeenCalledTimes(2);

    channel.show(PLAQUE);
    channel.heard({ kind: "text" });
    expect(channel.current()).toBeNull();
    expect(heard).toHaveBeenCalledTimes(4);
    // Nothing shown: the input tells no one.
    channel.heard({ kind: "key", meta: false });
    expect(heard).toHaveBeenCalledTimes(4);
  });

  it("leaves a hint the person's input does not take down for its time", () => {
    const heard = vi.fn();
    channel.subscribe(heard);
    channel.show(REFUSED);
    channel.heard({ kind: "key", meta: false });
    channel.heard({ kind: "text" });
    expect(channel.current()).toBe(REFUSED);
    expect(heard).toHaveBeenCalledOnce();
  });

  it("takes its timer down with a hint input took down: nothing goes off later, and the next hint stays its whole time", () => {
    const heard = vi.fn();
    channel.subscribe(heard);
    channel.show(PLAQUE);
    vi.advanceTimersByTime(5_000);
    channel.heard({ kind: "text" });
    expect(vi.getTimerCount()).toBe(0);
    vi.advanceTimersByTime(HINT_SHOWN_MS);
    expect(heard).toHaveBeenCalledTimes(2);

    channel.show(REFUSED);
    vi.advanceTimersByTime(HINT_SHOWN_MS - 1);
    expect(channel.current()).toBe(REFUSED);
  });

  it("dismisses the hint asked, while it is the one shown, its timer with it — and no other", () => {
    const heard = vi.fn();
    channel.subscribe(heard);
    channel.show(PLAQUE);
    // An equal hint is not the one shown: a plaque shown again is another.
    channel.dismiss({ ...PLAQUE });
    channel.dismiss(REFUSED);
    expect(channel.current()).toBe(PLAQUE);
    expect(heard).toHaveBeenCalledOnce();

    channel.dismiss(PLAQUE);
    expect(channel.current()).toBeNull();
    expect(heard).toHaveBeenCalledTimes(2);
    expect(vi.getTimerCount()).toBe(0);

    channel.show(REFUSED);
    channel.dismiss(PLAQUE);
    expect(channel.current()).toBe(REFUSED);
  });

  it("shows the hint a team's shape ended in, as any hint shown, for its own HINT_SHOWN_MS", () => {
    const heard = vi.fn();
    channel.subscribe(heard);
    channel.show(REFUSED);
    channel.shaped({ kind: "show", hint: PLAQUE });
    expect(channel.current()).toBe(PLAQUE);
    expect(heard).toHaveBeenCalledTimes(2);
    vi.advanceTimersByTime(HINT_SHOWN_MS - 1);
    expect(channel.current()).toBe(PLAQUE);
    vi.advanceTimersByTime(1);
    expect(channel.current()).toBeNull();
  });

  it("takes the team's plaque down at once on an end that takes it down, its timer with it — and no other hint", () => {
    const heard = vi.fn();
    channel.subscribe(heard);
    const down = { kind: "plaqueDown", workspaceId: "ws-1", team: "team-1" } as const;
    // Another team's plaque, and a hint that is no plaque, stay.
    const other: Hint = { ...PLAQUE, team: "team-2" };
    channel.show(other);
    channel.shaped(down);
    expect(channel.current()).toBe(other);
    channel.show(REFUSED);
    channel.shaped(down);
    expect(channel.current()).toBe(REFUSED);
    expect(heard).toHaveBeenCalledTimes(2);

    channel.show(PLAQUE);
    channel.shaped(down);
    expect(channel.current()).toBeNull();
    expect(heard).toHaveBeenCalledTimes(4);
    expect(vi.getTimerCount()).toBe(0);
    // Nothing shown: the end tells no one.
    channel.shaped(down);
    expect(heard).toHaveBeenCalledTimes(4);
  });

  it("goes for good once disposed: the hint down, its timer gone, a hint shown after it nothing", () => {
    const heard = vi.fn();
    channel.subscribe(heard);
    channel.show(REFUSED);
    heard.mockClear();
    channel.dispose();
    expect(channel.current()).toBeNull();
    expect(vi.getTimerCount()).toBe(0);
    channel.show(UNREACHABLE);
    expect(channel.current()).toBeNull();
    expect(vi.getTimerCount()).toBe(0);
    vi.advanceTimersByTime(HINT_SHOWN_MS);
    expect(heard).not.toHaveBeenCalled();
  });
});

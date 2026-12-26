import { EventEmitter } from "node:events";
import { existsSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { HEARTBEAT_MS } from "../resources/keepdeck-plugin/foreground.js";
import { watchDoorbell } from "../resources/keepdeck-plugin/doorbell.js";

/** A watcher whose events are the test's to bring or to drop. */
const fake = vi.hoisted(() => ({ change: (): void => {}, closed: 0, refuses: false }));
vi.mock("node:fs", async (original) => {
  const fs = await original<typeof import("node:fs")>();
  const watch = (_dir: string, listener: () => void) => {
    if (fake.refuses) throw new Error("no watcher here");
    fake.change = listener;
    return Object.assign(new EventEmitter(), { unref() {}, close: () => void fake.closed++ });
  };
  return { ...fs, watch, default: { ...fs, watch } };
});

describe("the deck's doorbell", () => {
  let dir: string;
  let stop: (() => void) | undefined;
  const onRing = vi.fn();
  const ring = () => writeFileSync(join(dir, "mail.wake"), "");
  const waiting = () => existsSync(join(dir, "mail.wake"));

  beforeEach(() => {
    vi.useFakeTimers();
    onRing.mockClear();
    Object.assign(fake, { change: () => {}, closed: 0, refuses: false });
    dir = mkdtempSync(join(tmpdir(), "kd-doorbell-"));
  });
  afterEach(() => {
    stop?.();
    stop = undefined;
    vi.useRealTimers();
    rmSync(dir, { recursive: true, force: true });
  });

  it("hears a ring the moment the watcher brings it, once", () => {
    stop = watchDoorbell(dir, onRing);
    ring();
    fake.change();
    expect(onRing).toHaveBeenCalledTimes(1);
    expect(waiting()).toBe(false);
    // Taken down: neither another event nor the heartbeat hears it again.
    fake.change();
    vi.advanceTimersByTime(3 * HEARTBEAT_MS);
    expect(onRing).toHaveBeenCalledTimes(1);
  });

  it("hears a ring that landed before it was watching", () => {
    ring();
    stop = watchDoorbell(dir, onRing);
    expect(onRing).toHaveBeenCalledTimes(1);
  });

  it.each([["dropped its event", false], ["could not be opened", true]])(
    "hears a ring within a heartbeat when the watcher %s", (_case, refuses) => {
      fake.refuses = refuses;
      stop = watchDoorbell(dir, onRing);
      ring();
      expect(onRing).not.toHaveBeenCalled();
      vi.advanceTimersByTime(HEARTBEAT_MS);
      expect(onRing).toHaveBeenCalledTimes(1);
      expect(waiting()).toBe(false);
    },
  );

  it("hears nothing once stopped, and leaves the ring for whoever watches next", () => {
    watchDoorbell(dir, onRing)();
    expect(fake.closed).toBe(1);
    expect(vi.getTimerCount()).toBe(0);
    ring();
    vi.advanceTimersByTime(3 * HEARTBEAT_MS);
    expect(onRing).not.toHaveBeenCalled();
    expect(waiting()).toBe(true);
  });
});

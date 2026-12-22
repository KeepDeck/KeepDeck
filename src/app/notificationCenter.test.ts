import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Settings } from "../domain/settings";
import { createWorkspaceInstance } from "../domain/workspaceInstance";
import { DEFAULT_SETTINGS } from "../domain/settings";
import {
  createNotificationCenter,
  type NotificationCenter,
} from "./notificationCenter";
import type { SystemBanner } from "../ipc/notify";
import { setWindowFocusForTest } from "./windowFocus";

const notifyIpc = vi.hoisted(() => ({
  sendSystemNotification: vi.fn<(banner: SystemBanner) => Promise<boolean>>(),
}));
vi.mock("../ipc/notify", () => notifyIpc);

const windowIpc = vi.hoisted(() => ({
  onWindowFocusChanged: vi.fn(() => Promise.resolve(() => {})),
  windowIsFocused: vi.fn(() => Promise.resolve(true)),
}));
vi.mock("../ipc/window", () => windowIpc);

const settings = vi.hoisted(() => ({
  current: null as Settings | null,
}));
vi.mock("./settingsManager", () => ({
  getSettings: () => settings.current,
}));

function withNotificationPrefs(
  prefs: Partial<Settings["notifications"]>,
): void {
  settings.current = {
    ...DEFAULT_SETTINGS,
    notifications: { ...DEFAULT_SETTINGS.notifications, ...prefs },
  };
}

const paneSource = {
  type: "pane",
  workspace: { id: "ws-1", instance: createWorkspaceInstance() },
  paneId: "p-1",
} as const;

let {
  clearAllNotifications,
  getNotifications,
  markAllNotificationsRead,
  markNotificationRead,
  notify,
  setSourceVisibilityProbe,
  subscribeNotifications,
  takeBanner,
}: NotificationCenter = createNotificationCenter();

describe("notificationCenter", () => {
  beforeEach(() => {
    ({
      clearAllNotifications,
      getNotifications,
      markAllNotificationsRead,
      markNotificationRead,
      notify,
      setSourceVisibilityProbe,
      subscribeNotifications,
      takeBanner,
    } = createNotificationCenter());
    notifyIpc.sendSystemNotification.mockReset().mockResolvedValue(true);
    settings.current = null; // pre-boot: DEFAULT_SETTINGS apply
    setWindowFocusForTest(false);
    vi.useFakeTimers();
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it("isolates the state and subscribers of independently created centers", () => {
    const first = createNotificationCenter();
    const second = createNotificationCenter();
    const firstListener = vi.fn();
    first.subscribeNotifications(firstListener);

    first.notify({ title: "first", source: { type: "app" } });

    expect(first.getNotifications()).toHaveLength(1);
    expect(second.getNotifications()).toHaveLength(0);
    expect(firstListener).toHaveBeenCalledTimes(1);

    second.notify({ title: "second", source: { type: "app" } });
    expect(first.getNotifications()[0].title).toBe("first");
    expect(firstListener).toHaveBeenCalledTimes(1);
  });

  it("records the notification and posts a banner (default mode, unfocused)", () => {
    notify({ title: "Agent crashed", source: paneSource, severity: "error" });
    expect(getNotifications()).toHaveLength(1);
    expect(getNotifications()[0]).toMatchObject({
      title: "Agent crashed",
      severity: "error",
      source: paneSource,
    });
    expect(notifyIpc.sendSystemNotification).toHaveBeenCalledWith({
      id: expect.any(String),
      title: "Agent crashed",
    });
  });

  it("severity defaults to info; listeners fire per change", () => {
    const listener = vi.fn();
    subscribeNotifications(listener);
    notify({ title: "t", source: { type: "app" } });
    expect(getNotifications()[0].severity).toBe("info");
    expect(listener).toHaveBeenCalledTimes(1);
  });

  it("master switch off drops everything", () => {
    withNotificationPrefs({ enabled: false });
    notify({ title: "t", source: paneSource });
    expect(getNotifications()).toHaveLength(0);
    expect(notifyIpc.sendSystemNotification).not.toHaveBeenCalled();
  });

  it("mode=system keeps the list empty but banners", () => {
    withNotificationPrefs({ mode: "system" });
    notify({ title: "t", source: paneSource });
    expect(getNotifications()).toHaveLength(0);
    expect(notifyIpc.sendSystemNotification).toHaveBeenCalledTimes(1);
  });

  it("mode=app records but never touches the OS", () => {
    withNotificationPrefs({ mode: "app" });
    notify({ title: "t", source: paneSource });
    expect(getNotifications()).toHaveLength(1);
    expect(notifyIpc.sendSystemNotification).not.toHaveBeenCalled();
  });

  it("an event watched at its source lands in history already read", () => {
    setWindowFocusForTest(true);
    setSourceVisibilityProbe((source) => source.type === "pane");
    notify({ title: "t", source: paneSource });
    // Still recorded — history is history — but watched events are not
    // NEWS: per-event entries from a pane the user is staring at must not
    // grow the unread badge.
    expect(getNotifications()).toHaveLength(1);
    expect(getNotifications()[0].readAt).toBeDefined();
    expect(notifyIpc.sendSystemNotification).not.toHaveBeenCalled();

    // Unwatched (window unfocused): the identical event is unread again.
    setWindowFocusForTest(false);
    notify({ title: "t2", source: paneSource });
    expect(getNotifications()[0].title).toBe("t2");
    expect(getNotifications()[0].readAt).toBeUndefined();
  });

  it("watched events land read in app-only mode too — the fact is mode-independent", () => {
    withNotificationPrefs({ mode: "app" });
    setWindowFocusForTest(true);
    setSourceVisibilityProbe(() => true);
    notify({ title: "t", source: paneSource });
    expect(getNotifications()[0].readAt).toBeDefined();
  });

  it("banners when focused but the source is off screen", () => {
    setWindowFocusForTest(true);
    setSourceVisibilityProbe(() => false);
    notify({ title: "t", source: paneSource });
    expect(notifyIpc.sendSystemNotification).toHaveBeenCalledTimes(1);
  });

  it("counts watched-in-place as delivered in system mode; cooldown as not", async () => {
    withNotificationPrefs({ mode: "system" });
    setWindowFocusForTest(true);
    setSourceVisibilityProbe(() => true);
    // The user is looking at the source surface: no banner, but the event
    // announced itself in place — a persisting caller must not re-announce.
    await expect(notify({ title: "t", source: paneSource, tag: "a" })).resolves.toBe(true);
    expect(notifyIpc.sendSystemNotification).not.toHaveBeenCalled();

    // Cooldown suppression reaches nobody THIS time — stays undelivered.
    setSourceVisibilityProbe(() => false);
    await expect(notify({ title: "t", source: paneSource, tag: "b" })).resolves.toBe(true);
    await expect(notify({ title: "t", source: paneSource, tag: "b" })).resolves.toBe(false);
  });

  describe("told", () => {
    const award = { title: "Day One", source: { type: "stats" }, tag: "achievement:day" } as const;

    it.each([true, false])("in system mode is what the banner's answer says: %s", async (shown) => {
      withNotificationPrefs({ mode: "system" });
      notifyIpc.sendSystemNotification.mockResolvedValue(shown);
      await expect(notify(award)).resolves.toBe(shown);
      expect(notifyIpc.sendSystemNotification).toHaveBeenCalledWith(expect.objectContaining({ title: "Day One", tag: "achievement:day" }));
    });

    it("with the list is at once, whatever becomes of the banner", async () => {
      notifyIpc.sendSystemNotification.mockReturnValue(new Promise(() => {}));
      await expect(notify(award)).resolves.toBe(true);
    });

    it("is nobody when notifications are off or the plugin is muted", async () => {
      withNotificationPrefs({ mutedPlugins: ["keepdeck.git"] });
      await expect(notify({ title: "t", source: { type: "plugin", pluginId: "keepdeck.git" } })).resolves.toBe(false);
      withNotificationPrefs({ enabled: false });
      await expect(notify(award)).resolves.toBe(false);
    });
  });

  it("same-tag banners respect the cooldown; the entry still updates", () => {
    notify({ title: "first", source: paneSource, tag: "x" });
    vi.advanceTimersByTime(1_000);
    notify({ title: "second", source: paneSource, tag: "x" });
    expect(notifyIpc.sendSystemNotification).toHaveBeenCalledTimes(1);
    expect(getNotifications()).toHaveLength(1);
    expect(getNotifications()[0].title).toBe("second");
    vi.advanceTimersByTime(10_000);
    notify({ title: "third", source: paneSource, tag: "x" });
    expect(notifyIpc.sendSystemNotification).toHaveBeenCalledTimes(2);
  });

  it("the cooldown is keyed per tag, or per source when untagged", () => {
    notify({ title: "a", source: paneSource, tag: "tag-a" });
    vi.advanceTimersByTime(1_000);
    // A different tag inside tag-a's window still banners…
    notify({ title: "b", source: paneSource, tag: "tag-b" });
    // …and so does a DIFFERENT untagged source…
    notify({ title: "c", source: { type: "app" } });
    expect(notifyIpc.sendSystemNotification).toHaveBeenCalledTimes(3);
    // …but untagged entries from ONE source share its cooldown: a pane
    // emitting a stream of separate history entries must not banner per
    // entry — the entry still lands, only the banner waits.
    notify({ title: "u1", source: paneSource });
    notify({ title: "u2", source: paneSource });
    expect(notifyIpc.sendSystemNotification).toHaveBeenCalledTimes(4);
    expect(getNotifications().map((n) => n.title)).toEqual([
      "u2",
      "u1",
      "c",
      "b",
      "a",
    ]);
  });

  describe("by how loud an entry is", () => {
    const about = (taskId: string) => ({ type: "tasks", workspace: paneSource.workspace, taskId }) as const;
    const banners = () => notifyIpc.sendSystemNotification.mock.calls.map(([{ title }]) => title);
    const unread = () => getNotifications().filter((one) => one.readAt === undefined).map((one) => one.title);

    it("history lands read, with no banner, beside the news of its task", () => {
      notify({ title: "accepted", source: about("task-1"), tag: "task-1" });
      vi.advanceTimersByTime(10_000);
      notify({ title: "started", source: about("task-1"), tag: "task-1:history", weight: "history" });
      expect(unread()).toEqual(["accepted"]);
      expect(getNotifications().map((one) => one.title)).toEqual(["started", "accepted"]);
      expect(banners()).toEqual(["accepted"]);
    });

    it("what is urgent has its banner right after another, and one for two of the same task", () => {
      notify({ title: "sent back", source: about("task-1"), weight: "news" });
      notify({ title: "blocked", source: about("task-2"), weight: "urgent" });
      notify({ title: "blocked again", source: about("task-2"), weight: "urgent" });
      notify({ title: "blocked too", source: about("task-3"), weight: "urgent" });
      expect(banners()).toEqual(["sent back", "blocked", "blocked too"]);
      expect(unread()).toHaveLength(4);
    });

    it("a series with a pause of its own has one banner in it, stays unread, and silences nothing else", () => {
      const pause = { key: "made", ms: 60_000 };
      for (let i = 0; i < 10; i += 1) {
        notify({ title: `made ${i}`, source: about(`task-${i}`), pause });
        vi.advanceTimersByTime(5_000);
      }
      notify({ title: "accepted", source: about("task-1") });
      expect(banners()).toEqual(["made 0", "accepted"]);
      expect(unread()).toHaveLength(11);
      vi.advanceTimersByTime(10_000);
      notify({ title: "made later", source: about("task-11"), pause });
      expect(banners()).toHaveLength(3);
    });

    it("on screen in a focused window even what is urgent lands read", () => {
      setWindowFocusForTest(true);
      setSourceVisibilityProbe(() => true);
      notify({ title: "blocked", source: about("task-1"), weight: "urgent" });
      expect([unread(), banners()]).toEqual([[], []]);
    });
  });

  describe("a banner sent", () => {
    const sent = () => notifyIpc.sendSystemNotification.mock.calls.map(([{ id }]) => id);

    it("hands over what it told of, once, also after the list was cleared", () => {
      notify({ title: "a", source: paneSource, tag: "a" });
      notify({ title: "b", source: paneSource, tag: "b" });
      const listed = getNotifications();
      const [a, b] = sent();
      clearAllNotifications();
      expect(takeBanner(b)).toBe(listed[0]);
      expect(takeBanner(a)).toBe(listed[1]);
      expect([takeBanner(a), takeBanner("of an earlier run")]).toEqual([null, null]);
      // The list's own ids start anew at every launch: no banner goes by one.
      expect(listed.map(({ id }) => id)).not.toContain(a);
    });

    it("does so in system mode, which keeps no list", () => {
      withNotificationPrefs({ mode: "system" });
      notify({ title: "a", source: paneSource });
      expect(getNotifications()).toEqual([]);
      expect(takeBanner(sent()[0])).toMatchObject({ title: "a", source: paneSource });
    });

    it("is forgotten when it was not shown", async () => {
      notifyIpc.sendSystemNotification.mockResolvedValue(false);
      withNotificationPrefs({ mode: "system" });
      await notify({ title: "a", source: paneSource });
      expect(takeBanner(sent()[0])).toBeNull();
    });

    it("is remembered with the last 256", () => {
      for (let i = 0; i < 257; i += 1) notify({ title: `n${i}`, source: paneSource, tag: `tag-${i}` });
      const ids = sent();
      expect([takeBanner(ids[0]), takeBanner(ids[1])?.title, takeBanner(ids[256])?.title]).toEqual([null, "n1", "n256"]);
    });
  });

  it("the cooldown memory is bounded: the coldest key is evicted, not leaked", () => {
    notify({ title: "first", source: paneSource, tag: "tag-first" });
    expect(notifyIpc.sendSystemNotification).toHaveBeenCalledTimes(1);
    // 512 fresh tags push "tag-first" out of the bounded map…
    for (let i = 0; i < 512; i += 1) {
      notify({ title: `n${i}`, source: paneSource, tag: `tag-${i}` });
    }
    // …so its cooldown is forgotten: a re-banner inside the 5s window goes
    // through (the safe failure direction — redundant, never swallowed).
    notify({ title: "again", source: paneSource, tag: "tag-first" });
    expect(notifyIpc.sendSystemNotification).toHaveBeenCalledTimes(514);
  });

  it("mutes a plugin's notifications without touching others", () => {
    withNotificationPrefs({ mutedPlugins: ["keepdeck.git"] });
    notify({
      title: "muted",
      source: { type: "plugin", pluginId: "keepdeck.git" },
    });
    notify({
      title: "loud",
      source: { type: "plugin", pluginId: "keepdeck.run" },
    });
    expect(getNotifications()).toHaveLength(1);
    expect(getNotifications()[0].title).toBe("loud");
  });

  it("read state flows through and no-ops keep the snapshot reference", () => {
    notify({ title: "a", source: paneSource });
    notify({ title: "b", source: paneSource });
    const [b] = getNotifications();
    markNotificationRead(b.id);
    expect(
      getNotifications().find((n) => n.id === b.id)?.readAt,
    ).toBeDefined();
    const snapshot = getNotifications();
    markNotificationRead("unknown");
    expect(getNotifications()).toBe(snapshot);
    markAllNotificationsRead();
    expect(getNotifications().every((n) => n.readAt !== undefined)).toBe(true);
  });

  it("clears in-app history once while preserving the banner cooldown", () => {
    notify({ title: "first", source: paneSource, tag: "x" });
    expect(notifyIpc.sendSystemNotification).toHaveBeenCalledTimes(1);

    const listener = vi.fn();
    const unsubscribe = subscribeNotifications(listener);
    clearAllNotifications();
    expect(getNotifications()).toHaveLength(0);
    expect(listener).toHaveBeenCalledTimes(1);

    clearAllNotifications();
    expect(listener).toHaveBeenCalledTimes(1);

    vi.advanceTimersByTime(1_000);
    notify({ title: "second", source: paneSource, tag: "x" });
    expect(getNotifications()).toHaveLength(1);
    expect(notifyIpc.sendSystemNotification).toHaveBeenCalledTimes(1);
    unsubscribe();
  });
});

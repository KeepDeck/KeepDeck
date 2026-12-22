import { beforeEach, describe, expect, it, vi } from "vitest";
import {
  BANNER_OPENED_EVENT,
  ensureNotificationPermission,
  onBannerOpened,
  resetNotifyIpc,
  sendSystemNotification,
} from "./notify";

const os = vi.hoisted(() => ({
  isPermissionGranted: vi.fn<() => Promise<boolean>>(),
  requestPermission: vi.fn<() => Promise<string>>(),
  sendNotification: vi.fn(),
}));
vi.mock("@tauri-apps/plugin-notification", () => os);

const app = vi.hoisted(() => ({ invoke: vi.fn(), listen: vi.fn() }));
vi.mock("@tauri-apps/api/core", async (importOriginal) => ({ ...(await importOriginal<typeof import("@tauri-apps/api/core")>()), invoke: app.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: app.listen }));

const logged = vi.hoisted(() => ({ warn: vi.fn() }));
vi.mock("./log", () => ({ log: logged }));

describe("the grant the settings page asks for", () => {
  beforeEach(() => {
    resetNotifyIpc();
    os.isPermissionGranted.mockReset();
    os.requestPermission.mockReset();
  });

  it("a System-Settings grant is honored mid-run — the denial is not cached", async () => {
    os.isPermissionGranted.mockResolvedValue(false);
    os.requestPermission.mockResolvedValue("denied");
    await expect(ensureNotificationPermission()).resolves.toBe(false);
    os.isPermissionGranted.mockResolvedValue(true);
    await expect(ensureNotificationPermission()).resolves.toBe(true);
  });

  it("prompts at most once per run, however often it is asked", async () => {
    os.isPermissionGranted.mockResolvedValue(false);
    os.requestPermission.mockResolvedValue("denied");
    await Promise.all([ensureNotificationPermission(), ensureNotificationPermission()]);
    await ensureNotificationPermission();
    expect(os.requestPermission).toHaveBeenCalledTimes(1);
  });

  it("an accepted prompt answers the very ask that triggered it", async () => {
    os.isPermissionGranted.mockResolvedValueOnce(false); // pre-prompt read
    os.requestPermission.mockResolvedValue("granted");
    os.isPermissionGranted.mockResolvedValue(true); // post-prompt re-read
    await expect(ensureNotificationPermission()).resolves.toBe(true);
  });

  it("a failing permission API is no grant, never a throw", async () => {
    os.isPermissionGranted.mockRejectedValue(new Error("no bridge"));
    os.requestPermission.mockRejectedValue(new Error("no bridge"));
    await expect(ensureNotificationPermission()).resolves.toBe(false);
  });
});

describe("a banner", () => {
  beforeEach(() => {
    resetNotifyIpc();
    // What the plugin answers of the grant has no say in a banner.
    os.isPermissionGranted.mockReset().mockResolvedValue(false);
    os.requestPermission.mockReset().mockResolvedValue("denied");
    os.sendNotification.mockClear();
    app.invoke.mockReset();
    logged.warn.mockClear();
  });

  it("goes out by the app, under its id, and was told once the app says so", async () => {
    app.invoke.mockResolvedValue(true);
    await expect(sendSystemNotification({ id: "b-1", title: "Review", body: "task-7 waits", tag: "task-7" })).resolves.toBe(true);
    await expect(sendSystemNotification({ id: "b-2", title: "Done" })).resolves.toBe(true);
    expect(app.invoke.mock.calls).toEqual([
      ["banner_show", { id: "b-1", title: "Review", body: "task-7 waits", tag: "task-7" }],
      ["banner_show", { id: "b-2", title: "Done", body: null, tag: null }],
    ]);
    expect(os.requestPermission).not.toHaveBeenCalled();
  });

  it.each([
    ["was not shown", () => app.invoke.mockResolvedValue(false), 0],
    ["failed", () => app.invoke.mockRejectedValue(new Error("no such command")), 1],
  ])("that %s told nobody and goes no other way: a denial is not gone round", async (_, answer, warned) => {
    answer();
    await expect(sendSystemNotification({ id: "b-1", title: "Review", body: "task-7 waits" })).resolves.toBe(false);
    expect(app.invoke).toHaveBeenCalledTimes(1);
    expect(os.sendNotification).not.toHaveBeenCalled();
    expect(logged.warn).toHaveBeenCalledTimes(warned);
  });

  it("is heard by its id when opened", async () => {
    const unlisten = () => {};
    app.listen.mockResolvedValue(unlisten);
    const heard = vi.fn();
    await expect(onBannerOpened(heard)).resolves.toBe(unlisten);
    const [event, tell] = app.listen.mock.calls[0] ?? [];
    expect(event).toBe(BANNER_OPENED_EVENT);
    tell({ payload: "b-1" });
    expect(heard).toHaveBeenCalledWith("b-1");
  });
});

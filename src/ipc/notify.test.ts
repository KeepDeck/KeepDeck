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

const flush = () => new Promise<void>((r) => setTimeout(r, 0));

describe("notification permission", () => {
  beforeEach(() => {
    resetNotifyIpc();
    os.isPermissionGranted.mockReset();
    os.requestPermission.mockReset();
    os.sendNotification.mockClear();
    // Not the app's to send, as in a dev build: the plugin does.
    app.invoke.mockReset().mockResolvedValue(false);
  });

  it("a System-Settings grant is honored mid-run — the denial is not cached", async () => {
    // First send: not granted, the prompt is refused.
    os.isPermissionGranted.mockResolvedValue(false);
    os.requestPermission.mockResolvedValue("denied");
    sendSystemNotification("b-first", "first");
    await flush();
    expect(os.sendNotification).not.toHaveBeenCalled();

    // The user flips it in System Settings; the next send must go through.
    os.isPermissionGranted.mockResolvedValue(true);
    sendSystemNotification("b-second", "second");
    await flush();
    expect(os.sendNotification).toHaveBeenCalledWith({ title: "second" });
  });

  it("prompts at most once per run, however many denied sends pile up", async () => {
    os.isPermissionGranted.mockResolvedValue(false);
    os.requestPermission.mockResolvedValue("denied");
    sendSystemNotification("b-a", "a");
    sendSystemNotification("b-b", "b");
    await flush();
    await ensureNotificationPermission();
    expect(os.requestPermission).toHaveBeenCalledTimes(1);
    expect(os.sendNotification).not.toHaveBeenCalled();
  });

  it("an accepted prompt delivers the very send that triggered it", async () => {
    os.isPermissionGranted.mockResolvedValueOnce(false); // pre-prompt read
    os.requestPermission.mockResolvedValue("granted");
    os.isPermissionGranted.mockResolvedValue(true); // post-prompt re-read
    sendSystemNotification("b-hello", "hello", "world");
    await flush();
    expect(os.sendNotification).toHaveBeenCalledWith({
      title: "hello",
      body: "world",
    });
  });

  it("a failing permission API degrades to no banner, never a throw", async () => {
    os.isPermissionGranted.mockRejectedValue(new Error("no bridge"));
    os.requestPermission.mockRejectedValue(new Error("no bridge"));
    sendSystemNotification("b-x", "x");
    await flush();
    expect(os.sendNotification).not.toHaveBeenCalled();
    await expect(ensureNotificationPermission()).resolves.toBe(false);
  });
});

describe("a banner of the app's own", () => {
  beforeEach(() => {
    resetNotifyIpc();
    os.isPermissionGranted.mockReset().mockResolvedValue(true);
    os.sendNotification.mockClear();
    app.invoke.mockReset();
  });

  it("goes out under its id, and the plugin sends nothing", async () => {
    app.invoke.mockResolvedValue(true);
    sendSystemNotification("b-1", "Review", "task-7 waits");
    sendSystemNotification("b-2", "Done");
    await flush();
    expect(app.invoke.mock.calls).toEqual([
      ["banner_show", { id: "b-1", title: "Review", body: "task-7 waits" }],
      ["banner_show", { id: "b-2", title: "Done", body: null }],
    ]);
    expect(os.sendNotification).not.toHaveBeenCalled();
  });

  it.each([
    ["it is not the app's to send", () => app.invoke.mockResolvedValue(false)],
    ["the app failed to", () => app.invoke.mockRejectedValue(new Error("no such command"))],
  ])("goes by the plugin, as it was, when %s", async (_, answer) => {
    answer();
    sendSystemNotification("b-1", "Review", "task-7 waits");
    await flush();
    expect(os.sendNotification.mock.calls).toEqual([[{ title: "Review", body: "task-7 waits" }]]);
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

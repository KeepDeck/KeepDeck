import { beforeEach, describe, expect, it, vi } from "vitest";
import {
  BANNER_OPENED_EVENT,
  askBannerPermission,
  bannerPermission,
  onBannerOpened,
  sendSystemNotification,
} from "./notify";

const app = vi.hoisted(() => ({ invoke: vi.fn(), listen: vi.fn() }));
vi.mock("@tauri-apps/api/core", async (importOriginal) => ({ ...(await importOriginal<typeof import("@tauri-apps/api/core")>()), invoke: app.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: app.listen }));

const logged = vi.hoisted(() => ({ warn: vi.fn() }));
vi.mock("./log", () => ({ log: logged }));

describe("the permission to show banners", () => {
  beforeEach(() => {
    app.invoke.mockReset();
    logged.warn.mockClear();
  });

  it("is read without asking the person, and asked for by a command of its own", async () => {
    app.invoke.mockImplementation(async (command: string) => (command === "banner_permission" ? "notAsked" : "denied"));
    await expect(bannerPermission()).resolves.toBe("notAsked");
    expect(app.invoke.mock.calls).toEqual([["banner_permission"]]);
    await expect(askBannerPermission()).resolves.toBe("denied");
  });

  it.each([bannerPermission, askBannerPermission])("is unavailable when the app cannot say, never a throw", async (asked) => {
    app.invoke.mockRejectedValue(new Error("no bridge"));
    await expect(asked()).resolves.toBe("unavailable");
    expect(logged.warn).toHaveBeenCalledTimes(1);
  });
});

describe("a banner", () => {
  beforeEach(() => {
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
  });

  it.each([
    ["was not shown", () => app.invoke.mockResolvedValue(false), 0],
    ["failed", () => app.invoke.mockRejectedValue(new Error("no such command")), 1],
  ])("that %s told nobody and goes no other way: a denial is not gone round", async (_, answer, warned) => {
    answer();
    await expect(sendSystemNotification({ id: "b-1", title: "Review", body: "task-7 waits" })).resolves.toBe(false);
    expect(app.invoke).toHaveBeenCalledTimes(1);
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

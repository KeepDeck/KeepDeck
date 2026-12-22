// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Settings } from "../../domain/settings";
import { DEFAULT_SETTINGS } from "../../domain/settings";
import { NotificationsSection } from "./NotificationsSection";
import type { Permission } from "../../ipc/generated/banners/Permission";
import { present } from "@keepdeck/plugin-api/testing";

const notifyIpc = vi.hoisted(() => ({
  bannerPermission: vi.fn<() => Promise<Permission>>(),
  askBannerPermission: vi.fn<() => Promise<Permission>>(),
}));
vi.mock("../../app/runtimeContext", async () =>
  (await import("../../app/runtimeContext.test-support")).runtimePartsModule({ notificationPermission: notifyIpc }));

const settings = vi.hoisted(() => ({ current: null as Settings | null }));
vi.mock("../../app/useSettings", async () =>
  (await import("../../app/testing")).settingsHooksOver(settings, vi.fn()),
);

const flush = () => act(() => new Promise<void>((r) => setTimeout(r, 0)));

function withPrefs(prefs: Partial<Settings["notifications"]>): void {
  settings.current = {
    ...DEFAULT_SETTINGS,
    notifications: { ...DEFAULT_SETTINGS.notifications, ...prefs },
  };
}

describe("NotificationsSection permission handling", () => {
  let root: Root;

  beforeEach(() => {
    notifyIpc.bannerPermission.mockReset().mockResolvedValue("notAsked");
    notifyIpc.askBannerPermission.mockReset().mockResolvedValue("allowed");
    settings.current = null;
    document.body.innerHTML = "<div id='host'></div>";
    root = createRoot(present(document.getElementById("host"), "element \"host\""));
  });

  afterEach(() => {
    act(() => root.unmount());
  });

  const allowButton = () => [...document.querySelectorAll("button")].find((b) => b.textContent === "Allow notifications");
  const mount = () =>
    act(() => root.render(createElement(NotificationsSection)));

  it("NEVER prompts on mount, and app-only/off modes never even read the OS", async () => {
    // The dialog mounts every section on any settings open; a mount-time
    // prompt would ambush a user who came for a different page — and the
    // app-only mode's contract is that the OS isn't touched at all.
    for (const prefs of [{ enabled: false }, { mode: "app" as const }]) {
      withPrefs(prefs);
      mount();
      await flush();
    }
    expect(notifyIpc.askBannerPermission).not.toHaveBeenCalled();
    expect(notifyIpc.bannerPermission).not.toHaveBeenCalled();

    for (const prefs of [{}, { mode: "system" as const }]) {
      withPrefs(prefs);
      mount();
      await flush();
    }
    expect(notifyIpc.askBannerPermission).not.toHaveBeenCalled();
    // One probe: it fires on the app-only→system-facing TRANSITION and stays
    // quiet while the mode remains system-facing (same mounted section).
    expect(notifyIpc.bannerPermission).toHaveBeenCalledTimes(1);
  });

  it("the explicit Allow button is what requests permission", async () => {
    withPrefs({});
    mount();
    await flush();
    const allow = present(allowButton(), "button \"Allow notifications\"");
    act(() => allow.click());
    await flush();
    expect(notifyIpc.askBannerPermission).toHaveBeenCalledTimes(1);
    // Granted → the warning block disappears.
    expect(document.querySelector(".settings__hint--warn")).toBeNull();
  });

  it("a refused prompt switches to the System Settings guidance", async () => {
    notifyIpc.askBannerPermission.mockResolvedValue("denied");
    withPrefs({});
    mount();
    await flush();
    const allow = present(allowButton(), "button \"Allow notifications\"");
    act(() => allow.click());
    await flush();
    expect(
      document.querySelector(".settings__hint--warn")?.textContent,
    ).toContain("System Settings");
    // No second Allow button — the OS will not re-prompt.
    expect(allowButton()).toBeUndefined();
  });

  it.each(["denied", "unavailable"] as const)("%s from the start is said, with nothing to press", async (permission) => {
    notifyIpc.bannerPermission.mockResolvedValue(permission);
    withPrefs({});
    mount();
    await flush();
    expect(document.querySelector(".settings__hint--warn")).not.toBeNull();
    expect(allowButton()).toBeUndefined();
  });

  it("no answer from the OS is said, and Allow is offered all the same", async () => {
    notifyIpc.bannerPermission.mockResolvedValue("noAnswer");
    withPrefs({});
    mount();
    await flush();
    expect(document.querySelector(".settings__hint--warn")?.textContent).toContain("hasn't said");
    act(() => present(allowButton(), "button \"Allow notifications\"").click());
    await flush();
    expect(document.querySelector(".settings__hint--warn")).toBeNull();
  });

  it("asks once while the OS's question is open, and may again when it was left alone", async () => {
    let answer = (_permission: Permission) => {};
    notifyIpc.askBannerPermission.mockImplementation(() => new Promise((resolve) => (answer = resolve)));
    withPrefs({});
    mount();
    await flush();
    const allow = present(allowButton(), "button \"Allow notifications\"");
    act(() => allow.click());
    act(() => allow.click());
    expect(notifyIpc.askBannerPermission).toHaveBeenCalledTimes(1);
    answer("notAsked");
    await flush();
    act(() => allow.click());
    expect(notifyIpc.askBannerPermission).toHaveBeenCalledTimes(2);
  });

  it("no permission warning at all in the app-only mode", async () => {
    withPrefs({ mode: "app" });
    mount();
    await flush();
    expect(document.querySelector(".settings__hint--warn")).toBeNull();
  });
});

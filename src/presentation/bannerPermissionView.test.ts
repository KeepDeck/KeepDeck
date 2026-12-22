import { describe, expect, it } from "vitest";
import { bannerPermissionView } from "./bannerPermissionView";

describe("what settings say of the permission to show banners", () => {
  it.each([
    ["notAsked", "KeepDeck doesn't have the OS's permission to show banners yet; until then only the bell shows them.", true],
    ["denied", "The OS is blocking KeepDeck's notifications — allow them in System Settings → Notifications; until then only the bell shows them.", false],
    ["unavailable", "The OS shows no banners for this copy of KeepDeck; only the bell shows them.", false],
    ["noAnswer", "The OS hasn't said whether KeepDeck may show banners; if it may not, only the bell shows them.", true],
  ] as const)("%s", (permission, hint, canAsk) => {
    expect(bannerPermissionView(permission, { enabled: true, mode: "system-and-app" })).toEqual({ hint, canAsk });
  });

  it.each([
    ["notAsked", "; until then nothing will be shown."],
    ["denied", "; until then nothing will be shown."],
    ["unavailable", "; nothing will be shown."],
    ["noAnswer", "; if it may not, nothing will be shown."],
  ] as const)("%s with banners alone: nothing else tells them", (permission, tail) => {
    expect(bannerPermissionView(permission, { enabled: true, mode: "system" })?.hint.endsWith(tail)).toBe(true);
  });

  it("is nothing while banners are allowed, not wanted, or it is not known yet", () => {
    const banners = { enabled: true, mode: "system" } as const;
    expect(bannerPermissionView("allowed", banners)).toBeNull();
    expect(bannerPermissionView(null, banners)).toBeNull();
    expect(bannerPermissionView("denied", { enabled: true, mode: "app" })).toBeNull();
    expect(bannerPermissionView("denied", { ...banners, enabled: false })).toBeNull();
  });
});

import { describe, expect, it, vi } from "vitest";
import type { Notification } from "../domain/notifications";
import { listenBannerClicks } from "./bannerClicks";

const told: Notification = { id: "ntf-1", title: "Review", severity: "info", at: 0, source: { type: "app" } };

function rig(opens = true) {
  let click = (_id: string) => {};
  let heard = () => {};
  const unlisten = vi.fn();
  const center = { takeBanner: vi.fn((id: string) => (id === "b-1" ? told : null)), markNotificationRead: vi.fn() };
  const application = { openNotification: vi.fn(() => opens) };
  const clicks = listenBannerClicks(center, application, (handler) => {
    click = handler;
    return new Promise((resolve) => {
      heard = () => resolve(unlisten);
    });
  });
  return { clicks, center, application, unlisten, click: (id: string) => click(id), listening: async () => {
    heard();
    await Promise.resolve();
  } };
}

describe("listenBannerClicks", () => {
  it("opens what the banner told of and reads its line", () => {
    const { center, application, click } = rig();
    click("b-1");
    expect(application.openNotification).toHaveBeenCalledWith(told);
    expect(center.markNotificationRead).toHaveBeenCalledWith("ntf-1");
  });

  it("leaves the line unread when nothing could be opened, and does nothing for a banner it does not know", () => {
    const { center, application, click } = rig(false);
    click("of an earlier run");
    expect(application.openNotification).not.toHaveBeenCalled();
    click("b-1");
    expect(application.openNotification).toHaveBeenCalledTimes(1);
    expect(center.markNotificationRead).not.toHaveBeenCalled();
  });

  it("stops with the page, also when it was not listening yet", async () => {
    const early = rig();
    early.clicks.dispose();
    early.click("b-1");
    expect(early.application.openNotification).not.toHaveBeenCalled();
    await early.listening();
    expect(early.unlisten).toHaveBeenCalledTimes(1);

    const late = rig();
    await late.listening();
    expect(late.unlisten).not.toHaveBeenCalled();
    late.clicks.dispose();
    expect(late.unlisten).toHaveBeenCalledTimes(1);
  });
});

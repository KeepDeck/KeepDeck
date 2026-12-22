import { describe, expect, it } from "vitest";
import { useHost } from "../testing/host/host";
import { askBannerPermission, bannerPermission, showBanner } from "./notify";

/** The host is no application, as a dev build is not: macOS shows it none. */
describe("a banner on the host", () => {
  const host = useHost();

  it("is not shown, with a text and a tag and without, and nobody was told", async () => {
    host();
    await expect(showBanner({ id: "b-1", title: "Review", body: "task-7 waits", tag: "task-7" })).resolves.toBe(false);
    await expect(showBanner({ id: "b-2", title: "Review" })).resolves.toBe(false);
  });

  it("is unavailable, read and asked for", async () => {
    host();
    await expect(bannerPermission()).resolves.toBe("unavailable");
    await expect(askBannerPermission()).resolves.toBe("unavailable");
  });
});

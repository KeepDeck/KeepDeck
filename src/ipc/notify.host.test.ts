import { describe, expect, it } from "vitest";
import { useHost } from "../testing/host/host";
import { showBanner } from "./notify";

/** The host is built as a dev build is: no banner can appear from here. */
describe("a banner of the app's own, on the host", () => {
  const host = useHost();

  it("is left to the plugin by a dev build, with a text and without", async () => {
    host();
    await expect(showBanner("b-1", "Review", "task-7 waits")).resolves.toBe(false);
    await expect(showBanner("b-2", "Review")).resolves.toBe(false);
  });
});

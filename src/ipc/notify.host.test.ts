import { describe, expect, it } from "vitest";
import { useHost } from "../testing/host/host";
import { showBanner } from "./notify";

/** The host is no application, as a dev build is not: macOS shows it none. */
describe("a banner on the host", () => {
  const host = useHost();

  it("is not shown, with a text and without, and nobody was told", async () => {
    host();
    await expect(showBanner("b-1", "Review", "task-7 waits")).resolves.toBe(false);
    await expect(showBanner("b-2", "Review")).resolves.toBe(false);
  });
});

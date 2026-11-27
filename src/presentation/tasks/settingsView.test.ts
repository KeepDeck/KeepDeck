import { describe, expect, it } from "vitest";
import { offWaitingHint, showTasksSocketHint } from "./settingsView";

describe("settingsView", () => {
  it("says the socket is down only while the feature is on and the socket is not", () => {
    expect(showTasksSocketHint(true, false)).toBe(true);
    expect(showTasksSocketHint(true, true)).toBe(false);
    expect(showTasksSocketHint(false, false)).toBe(false);
  });

  it("says Off is waiting while the setting reads Off and the boards are still on — nothing otherwise", () => {
    expect(offWaitingHint(false, true)).toContain("Off is waiting");
    expect(offWaitingHint(false, true)).toContain("Off completes once every board has");
    expect(offWaitingHint(false, false)).toBeNull();
    expect(offWaitingHint(true, true)).toBeNull();
    expect(offWaitingHint(true, false)).toBeNull();
  });
});

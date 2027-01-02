import { describe, expect, it } from "vitest";
import { isPaneActionTarget } from "./guestContributions";

describe("a pane action's target, as it crosses from the host", () => {
  it("is a project ref and a pane id", () => {
    expect(isPaneActionTarget({ project: { id: "ws-1", instance: "i-1" }, paneId: "pane-1" })).toBe(true);
  });

  it("is refused when any part of it is missing or of the wrong kind, so the action does not run", () => {
    for (const target of [
      undefined,
      null,
      "pane-1",
      { paneId: "pane-1" },
      { project: { id: "ws-1", instance: "i-1" } },
      { project: { id: "ws-1" }, paneId: "pane-1" },
      { project: "ws-1", paneId: "pane-1" },
      { project: { id: "ws-1", instance: "i-1" }, paneId: 7 },
    ]) {
      expect(isPaneActionTarget(target)).toBe(false);
    }
  });
});

import { describe, expect, it } from "vitest";
import { hiddenBy, type PaneVisibilityView } from "./paneVisibility";

describe("hiddenBy", () => {
  it("names each reason a pane is off the grid, in a fixed order, and none for a pane on it", () => {
    expect(hiddenBy(undefined, "pane-1")).toEqual([]);
    expect(hiddenBy({}, "pane-1")).toEqual([]);
    expect(hiddenBy({ minimized: ["pane-1"] }, "pane-1")).toEqual(["minimized"]);
    expect(hiddenBy({ suspendedTray: ["pane-1"] }, "pane-1")).toEqual(["suspendedTray"]);
    // Both at once — a suspend from the grid leaves a pane in both lists.
    expect(hiddenBy({ minimized: ["pane-1"], suspendedTray: ["pane-1"] }, "pane-1")).toEqual([
      "minimized",
      "suspendedTray",
    ]);
    expect(hiddenBy({ minimized: ["pane-2"] }, "pane-1")).toEqual([]);
  });

  it("does not count the maximize spotlight — a covered pane is still on the grid", () => {
    const view: PaneVisibilityView = { focus: ["pane-1"] };
    expect(hiddenBy(view, "pane-2")).toEqual([]);
  });
});

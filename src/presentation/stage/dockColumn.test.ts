import { describe, expect, it } from "vitest";
import { dockColumn, dockShown, type DockFacts } from "./dockColumn";

/** A workspace's dock open, with two tabs, docked — unless said. */
const dock = (over: Partial<DockFacts> = {}): DockFacts => ({ open: true, tabs: 2, mode: "docked", ...over });

describe("dockShown", () => {
  it("stands the dock as its mode says while it is open with tabs to show", () => {
    expect(dockShown(dock())).toBe("docked");
    expect(dockShown(dock({ mode: "floating" }))).toBe("floating");
    expect(dockShown(dock({ tabs: 1 }))).toBe("docked");
  });

  it("stands no dock while it is closed or has no tab", () => {
    expect(dockShown(dock({ open: false }))).toBeNull();
    expect(dockShown(dock({ tabs: 0 }))).toBeNull();
    expect(dockShown(dock({ open: false, mode: "floating" }))).toBeNull();
    expect(dockShown(dock({ tabs: 0, mode: "floating" }))).toBeNull();
  });
});

describe("dockColumn", () => {
  it("stands the column exactly when the dock is drawn docked: open, with tabs", () => {
    expect(dockColumn(dock())).toBe(true);
  });

  it("stands no column while the dock is closed, has no tab or floats", () => {
    expect(dockColumn(dock({ open: false }))).toBe(false);
    expect(dockColumn(dock({ tabs: 0 }))).toBe(false);
    expect(dockColumn(dock({ mode: "floating" }))).toBe(false);
  });

  it("asks what the app draws: the column stands where dockShown draws the dock docked, and nowhere else", () => {
    const cases: DockFacts[] = [true, false].flatMap((open) => [0, 1, 3].flatMap((tabs) => (["docked", "floating"] as const).map((mode) => ({ open, tabs, mode }))));
    for (const facts of cases) expect(dockColumn(facts), JSON.stringify(facts)).toBe(dockShown(facts) === "docked");
  });
});

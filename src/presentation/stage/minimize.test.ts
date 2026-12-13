import { describe, expect, it } from "vitest";
import type { FrameAsk } from "../../ipc/generated/arrangement/FrameAsk";
import { canMinimize } from "./minimize";

const ask = (members: string[], hidden: string[] = [], maximized: string | null = null): FrameAsk => ({
  team: "team-1",
  members,
  view: { hidden, maximized },
});

describe("canMinimize", () => {
  it("refuses the last member on the grid, whoever else is off it", () => {
    expect(canMinimize(ask(["pane-1"]))).toBe(false);
    expect(canMinimize(ask(["pane-1", "pane-2", "pane-3"], ["pane-1", "pane-3"]))).toBe(false);
    expect(canMinimize(ask(["pane-1", "pane-2"], ["pane-1", "pane-2"]))).toBe(false);
  });

  it("allows it while more than one is on the grid — a maximized one too, the other behind it", () => {
    expect(canMinimize(ask(["pane-1", "pane-2"]))).toBe(true);
    expect(canMinimize(ask(["pane-1", "pane-2"], [], "pane-1"))).toBe(true);
    expect(canMinimize(ask(["pane-1", "pane-2", "pane-3"], ["pane-3"], "pane-2"))).toBe(true);
  });
});

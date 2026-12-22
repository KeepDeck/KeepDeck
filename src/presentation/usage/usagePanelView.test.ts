import { describe, expect, it } from "vitest";
import type { AgentInfo } from "../../domain/agents";
import { agentLimits, extraUsage, HOUR, LIMITS_NOW as NOW, MINUTE } from "./limits.testSupport";
import { usagePanelView } from "./usagePanelView";

const agent: AgentInfo = { id: "claude", label: "Claude Code", command: "claude", features: [], installed: true, path: null };

describe("usagePanelView", () => {
  it("waits for the first report", () => {
    expect(usagePanelView({ agent, limits: undefined }, NOW, "used")).toEqual({
      label: "Claude Code", status: "waiting for the first report", windows: [], extraUsage: null,
    });
  });

  it("settles each window: its name, value, lines and curve, the account's own first", () => {
    const limits = agentLimits(
      "claude",
      [
        { windowMinutes: 10_080, usedPct: 40, scope: "opus" },
        {
          windowMinutes: 10_080,
          usedPct: 62,
          observed: [{ at: NOW - HOUR, usedPct: 50 }, { at: NOW, usedPct: 62 }],
          forecast: { kind: "out", outAt: NOW + HOUR, urgency: "warn" },
          paceEnds: { at: NOW + HOUR, usedPct: 100 },
        },
      ],
      { reportedAt: NOW - MINUTE, extraUsage: extraUsage() },
    );
    const view = usagePanelView({ agent, limits }, NOW, "left");
    expect(view.status).toBe("Updated 1m ago");
    expect(view.windows.map((window) => [window.label, window.value, window.captions.length, window.burn !== null])).toEqual([
      ["week", { text: "38% left", className: "usage-level--warn" }, 2, true],
      ["week · opus", { text: "60% left" }, 1, false],
    ]);
    expect(view.extraUsage?.used).toBe("$50.00");
    expect(usagePanelView({ agent, limits: agentLimits("claude", [{}]) }, NOW, "used").extraUsage).toBeNull();
  });
});

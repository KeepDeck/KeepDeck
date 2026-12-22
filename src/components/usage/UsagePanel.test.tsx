// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, describe, expect, it, vi } from "vitest";

vi.mock("../../app/useSettings", async () =>
  (await import("../../app/testing")).settingsHooksOver({ current: null }, vi.fn()),
);

import type { AgentInfo } from "../../domain/agents";
import type { WindowStanding } from "../../ipc/generated/limits/WindowStanding";
import { agentLimits, extraUsage, HOUR, LIMITS_NOW as NOW, MINUTE, type ReportedLimits } from "../../presentation/usage/limits.testSupport";
import { UsagePanel } from "./UsagePanel";

const agent: AgentInfo = { id: "claude", label: "Claude", command: "claude", features: [], installed: true, path: null };
const WINDOW = { usedPct: 62, resetsAt: NOW + 155 * MINUTE };
const DOOMED: Partial<WindowStanding> = {
  ...WINDOW,
  observed: [{ at: NOW - HOUR, usedPct: 50 }, { at: NOW, usedPct: 62 }],
  forecast: { kind: "out", outAt: NOW + 2 * HOUR, urgency: "warn" },
  paceEnds: { at: NOW + 2 * HOUR, usedPct: 100 },
};

let root: Root;
afterEach(() => act(() => root.unmount()));

function render(limits?: ReportedLimits) {
  const host = document.createElement("div");
  document.body.appendChild(host);
  root = createRoot(host);
  act(() =>
    root.render(
      createElement(UsagePanel, {
        chip: { agent, limits },
        display: "used" as const,
        now: NOW,
        seriesColors: new Map<string, string>(),
        onOpenStats: vi.fn(),
        onClose: vi.fn(),
      }),
    ),
  );
  return host;
}

describe("UsagePanel", () => {
  it("waits for the first report of an agent that has none", () => {
    const host = render();
    expect(host.querySelector(".usage-panel__provider")?.textContent).toBe("Claudewaiting for the first report");
    expect(host.querySelector(".usage-window")).toBeNull();
  });

  it("shows two windows alike as two rows, each with its own history and name", () => {
    const calm = { usedPct: 30, resetsAt: NOW + 100 * MINUTE };
    const host = render(agentLimits("claude", [calm, { ...DOOMED, ordinal: 1 }]));
    const rows = [...host.querySelectorAll(".usage-window")];
    expect(rows.map((row) => row.querySelector(".usage-window__label")?.textContent)).toEqual(["5h 1", "5h 2"]);
    expect(rows.map((row) => row.querySelector(".usage-burn") !== null)).toEqual([false, true]);
    expect(rows[0]?.textContent).toContain("resets in 1h 40m");
    expect(rows[0]?.textContent).not.toContain("the limit");
  });

  it("says the run-out ahead of the reset — never instead of it — and draws the sparkline", () => {
    const host = render(agentLimits("claude", [DOOMED]));
    // The run-out, coloured, then the reset: how long the wait is after it.
    const lines = [...host.querySelectorAll(".usage-window__lines small")];
    expect(lines.map((line) => line.textContent)).toEqual(["hits the limit in ~2h 0m", "resets in 2h 35m"]);
    expect(lines[0]?.className).toBe("usage-level--warn");
    expect(host.querySelector(".usage-burn")).not.toBeNull();
  });

  it("keeps a quiet row without a pace", () => {
    const host = render(agentLimits("claude", [WINDOW]));
    expect(host.textContent).toContain("resets in 2h 35m");
    expect(host.textContent).not.toContain("the limit");
    expect(host.querySelector(".usage-burn")).toBeNull();
  });

  it("shows the account's Extra Usage as a row under its windows: spend, cap's bar and lines", () => {
    const spending = extraUsage({ usedThisMonth: 12.5, monthlyCap: 50, balance: 3 });
    const host = render(agentLimits("claude", [WINDOW], { extraUsage: spending }));
    const rows = [...host.querySelectorAll(".usage-window")];
    expect(rows).toHaveLength(2);
    const extra = rows[1];
    expect(extra?.querySelector(".usage-window__label")?.textContent).toBe("Extra Usage");
    expect(extra?.querySelector(".usage-window__detail")?.textContent).toBe("$12.50");
    expect(extra?.querySelector<HTMLElement>(".usage-bar i")?.style.width).toBe("25%");
    expect([...(extra?.querySelectorAll(".usage-window__lines small") ?? [])].map((line) => line.textContent)).toEqual([
      "Used this month",
      "Monthly limit $50.00",
      "Balance $3.00",
    ]);
  });

  it("shows no Extra Usage row for an account without it", () => {
    expect(render(agentLimits("claude", [WINDOW])).querySelectorAll(".usage-window")).toHaveLength(1);
  });
});

// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { AgentInfo } from "../../domain/agents";
import { AppRuntimeProvider } from "../../app/runtimeContext";
import { createLimitsFeed } from "../../app/testing";
import type { LimitsTold } from "../../ipc/generated/limits/LimitsTold";
import type { AgentLimits } from "../../ipc/generated/limits/AgentLimits";
import { agentLimits, DAY, LIMITS_NOW, limitsStanding, MINUTE } from "../../presentation/usage/limits.testSupport";
import { UsageChips } from "./UsageChips";
import { present } from "@keepdeck/plugin-api/testing";
import { elementOf, instanceOf } from "../../testing/values.test-support";

const settingsMock = vi.hoisted(() => ({ updateSettings: vi.fn() }));
vi.mock("../../app/useSettings", async () =>
  (await import("../../app/testing")).settingsHooksOver({ current: null }, settingsMock.updateSettings),
);

const CLAUDE: AgentInfo = {
  id: "claude",
  label: "Claude Code",
  command: "claude",
  features: [
    { id: "usage.pane", label: "Pane usage" },
    { id: "usage.account", label: "Account limits" },
  ],
  usageAvailable: true,
  installed: true,
  path: null,
};

const OPENCODE: AgentInfo = {
  ...CLAUDE,
  id: "opencode",
  label: "OpenCode",
  command: "opencode",
  features: [{ id: "usage.pane", label: "Pane usage" }],
};

/** Claude's 5h window at `usedPct`, and its week at 13%. */
const claudeAt = (usedPct: number, over: Parameters<typeof agentLimits>[2] = {}) =>
  agentLimits("claude", [{ usedPct }, { usedPct: 13, resetsAt: LIMITS_NOW + 4 * DAY, windowMinutes: 10_080 }], over);

describe("UsageChips", () => {
  let root: Root;
  let host: HTMLElement;
  let hear: (told: LimitsTold) => void;
  let feed: ReturnType<typeof createLimitsFeed>;
  const openStats = vi.fn();

  beforeEach(async () => {
    feed = createLimitsFeed(async (onTold) => void (hear = onTold));
    await feed.start();
    settingsMock.updateSettings.mockReset();
    openStats.mockReset();
    document.body.innerHTML = "<div id='host'></div>";
    host = present(document.getElementById("host"), "the #host element");
    root = createRoot(host);
  });

  afterEach(() => act(() => root.unmount()));

  /** The core tells how the limits stand. */
  const told = (...agents: AgentLimits[]) => act(() => hear({ kind: "standing", standing: limitsStanding(agents) }));

  const render = (
    liveAgents: ReadonlySet<string> = new Set(),
    agents: AgentInfo[] = [CLAUDE],
  ) =>
    act(() =>
      root.render(
        createElement(
          AppRuntimeProvider,
          { runtime: { limits: feed } },
          createElement(UsageChips, {
            agents,
            liveAgents,
            onOpenStats: openStats,
          }),
        ),
      ),
    );

  it("renders nothing without live agents or data", () => {
    render();
    expect(host.textContent).toBe("");
  });

  it("gives a live agent its chip immediately, waiting for data", () => {
    render(new Set(["claude"]));
    const chip = present(host.querySelector(".usage-chip"), "the .usage-chip element");
    expect(chip.textContent).toContain("···");
    expect(chip.getAttribute("title")).toContain("waiting");
  });

  it("does not create an account chip for a live pane-only agent", () => {
    render(new Set(["opencode"]), [OPENCODE]);
    expect(host.querySelector(".usage-chip")).toBeNull();
  });

  it("does not wait forever when account usage is declared but unavailable", () => {
    render(new Set(["claude"]), [{ ...CLAUDE, usageAvailable: false }]);
    expect(host.querySelector(".usage-chip")).toBeNull();
  });

  it("rings the tightest window, names both in the hover, calm below the thresholds", () => {
    told(claudeAt(42));
    render();
    const chip = present(host.querySelector<HTMLElement>(".usage-chip"), "the .usage-chip element");
    // One number: the window closest to its limit (5h at 42%, week at 13%).
    expect(chip.textContent).toBe("42%");
    expect(chip.title).toBe("Claude Code · 5h 42% · wk 13%");
    const ring = present(chip.querySelector<HTMLElement>(".progress-ring"), "the .progress-ring element");
    expect(ring.style.getPropertyValue("--progress-ring-fill")).toBe("42");
    expect(ring.className).toBe("progress-ring");
    expect(chip.querySelector(".usage-level--warn")).toBeNull();
    expect(chip.className).not.toContain("usage-chip--dim");
    // Chips are numbers-only — fill bars belong to the panel.
    expect(chip.querySelector(".usage-bar")).toBeNull();
  });

  it("colors only at the thresholds", () => {
    told(claudeAt(91));
    render();
    expect(host.querySelector(".usage-level--critical")).not.toBeNull();
    expect(present(host.querySelector(".progress-ring"), "the .progress-ring element").className).toBe("progress-ring progress-ring--critical");
  });

  it("shows a limit told while it is up, and drops the chip of an account that has none any more", () => {
    render();
    told(claudeAt(42));
    expect(host.querySelector(".usage-chip")?.textContent).toBe("42%");
    told({ agent: "claude", reportedAt: LIMITS_NOW, old: false, account: { kind: "unavailable" } });
    expect(host.querySelector(".usage-chip")).toBeNull();
  });

  it("marks stale data instead of showing confident numbers", () => {
    told(claudeAt(42, { reportedAt: LIMITS_NOW - 31 * MINUTE, old: true }));
    render();
    const chip = present(host.querySelector(".usage-chip"), "the .usage-chip element");
    expect(chip.className).toContain("usage-chip--dim");
    expect(chip.querySelector(".usage-chip__stale")).not.toBeNull();
  });

  it("labels a balance row as an allowance, not an unknown reset", () => {
    told(
      agentLimits("claude", [
        // A quota-style BALANCE: no duration, no reset instant.
        { usedPct: 1, resetsAt: null, windowMinutes: null, scope: "quota" },
        // A rolling window that just didn't share its reset.
        { usedPct: 10, resetsAt: null, windowMinutes: 300 },
      ]),
    );
    render();
    act(() => {
      (elementOf(host, ".usage-chip", HTMLButtonElement)).click();
    });
    const panel = present(host.querySelector("#usage-panel"), "the #usage-panel element");
    expect(panel.textContent).toContain("plan allowance");
    expect(panel.textContent).toContain("reset unknown");
  });

  it("opens the panel with countdowns and flips the display setting", () => {
    told(claudeAt(42));
    render();
    const chip = present(host.querySelector(".usage-chip"), "the .usage-chip element");
    // Named only while the panel it names exists — closed, there is nothing
    // to point at.
    expect(chip.getAttribute("aria-controls")).toBeNull();
    act(() => {
      (instanceOf(chip, HTMLButtonElement, "chip")).click();
    });
    expect(chip.getAttribute("aria-controls")).toBe("usage-panel");
    const panel = present(host.querySelector("#usage-panel"), "the #usage-panel element");
    expect(panel.textContent).toContain("Claude Code");
    expect(panel.textContent).toContain("Updated now");
    // The panel spells the window out; the abbreviation stays on the chip.
    expect(panel.textContent).toContain("week");
    expect(panel.textContent).toContain("resets in 2h 0m");
    expect(panel.querySelector(".usage-bar")).not.toBeNull();

    act(() => {
      (elementOf(panel, ".usage-panel__toggle", HTMLButtonElement)).click();
    });
    expect(settingsMock.updateSettings).toHaveBeenCalledWith({
      usageDisplay: "left",
    });
  });

  it("lets only the open chip claim the panel", () => {
    // There is ONE panel and one panel id, so a chip that named it whatever
    // was open told a screen reader it controlled another provider's panel.
    const codex: AgentInfo = { ...CLAUDE, id: "codex", label: "Codex" };
    render(new Set(["claude", "codex"]), [CLAUDE, codex]);
    const chips = host.querySelectorAll<HTMLButtonElement>(".usage-chip");
    expect(chips).toHaveLength(2);
    act(() => chips[1].click());
    expect(chips[1].getAttribute("aria-controls")).toBe("usage-panel");
    expect(chips[0].getAttribute("aria-controls")).toBeNull();
    expect(chips[0].getAttribute("aria-expanded")).toBe("false");
  });

  it("leaves account limits for the global usage statistics screen", () => {
    told(claudeAt(42));
    render();
    act(() => {
      (elementOf(host, ".usage-chip", HTMLButtonElement)).click();
    });

    const open = present(host.querySelector<HTMLButtonElement>(".usage-panel__stats"), "the .usage-panel__stats element");
    expect(open.textContent).toContain("Open statistics");
    act(() => open.click());

    expect(openStats).toHaveBeenCalledOnce();
    expect(host.querySelector("#usage-panel")).toBeNull();
  });
});

// @vitest-environment happy-dom
import { act, createElement, type ComponentProps } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  createAgentStatusTracker,
  type AgentStatusTracker,
} from "../../app/testing";
import { AppRuntimeProvider } from "../../app/runtimeContext";
import { teamBadgeTitle } from "../../ui/badges";
import {
  MINIMIZED_TOOLTIP_DELAY_MS,
  MinimizedItem,
} from "./MinimizedItem";
import { present } from "@keepdeck/plugin-api/testing";
import { statusEdge } from "../../testing/values.test-support";

describe("MinimizedItem", () => {
  let root: Root;
  let statusTracker: AgentStatusTracker;
  const onClick = vi.fn();

  const render = (props: ComponentProps<typeof MinimizedItem>) =>
    act(() => {
      root.render(
        createElement(
          AppRuntimeProvider,
          { runtime: { statusTracker } },
          createElement(MinimizedItem, props),
        ),
      );
    });

  beforeEach(() => {
    vi.useFakeTimers();
    statusTracker = createAgentStatusTracker();
    statusTracker.registerNormalizer(
      "claude",
      (payload) => statusEdge(payload),
    );
    document.body.innerHTML = "<div id='host'></div>";
    root = createRoot(present(document.getElementById("host"), "the #host element"));
    onClick.mockClear();
    render({
      paneId: "pane-1",
      title: "A deliberately long agent title",
      gitBadge: {
        label: "fix/a-deliberately-long-branch",
        title: "fix/a-deliberately-long-branch",
      },
      label: "Show A deliberately long agent title",
      active: true,
      onClick,
    });
  });

  afterEach(() => {
    act(() => root.unmount());
    vi.useRealTimers();
  });

  it("frames a stopped agent with a dashed ring, no dot, and keeps the branch to the details", () => {
    render({
      paneId: "pane-1",
      title: "Claude 1",
      label: "Show Claude 1",
      stopped: true,
      gitBadge: { label: "main", title: "main" },
      active: true,
      onClick,
    });
    const chip = present(document.querySelector(".minimized"), "the .minimized element");
    expect(chip.classList.contains("minimized--frame-stopped")).toBe(true);
    expect(present(chip.firstElementChild, "the firstElementChild of chip").className).toBe("minimized__agent");
    expect(chip.querySelector(".minimized__branch")).toBeNull();
    expect(chip.querySelector(".minimized__word")).toBeNull();
  });

  it("says in words that an agent needs you, or has failed", () => {
    act(() =>
      statusTracker.report("pane-1", {
        agent: "claude",
        edge: { kind: "waiting", at: Date.now(), reason: "permission" },
      }),
    );
    const word = present(document.querySelector<HTMLElement>(".minimized__word"), "the .minimized__word element");
    expect(word.textContent).toBe("needs you");
    expect(word.className).toBe("minimized__word minimized__word--waiting");
  });

  it("a YOLO pane keeps its warning marker in the stand-in; a plain one doesn't", () => {
    // The beforeEach mount carries no yolo — the marker must be absent.
    expect(document.querySelector(".minimized__yolo")).toBeNull();

    render({
      paneId: "pane-1",
      title: "Claude 1",
      label: "Show Claude 1",
      yolo: { launched: true, asked: true },
      active: true,
      onClick,
    });
    const marker = present(document.querySelector<HTMLElement>(".minimized__yolo"), "the .minimized__yolo element");
    expect(marker.querySelector("svg")).not.toBeNull();
    expect(marker.title).toContain("without permission prompts");
  });

  it("drops the marker once the agent says it does not run in YOLO", () => {
    // Launched with YOLO, but a policy took it away — or the user left it
    // inside the CLI: the agent's own word is what the stand-in shows.
    render({
      paneId: "pane-1",
      title: "Claude 1",
      label: "Show Claude 1",
      yolo: { launched: true, asked: true },
      active: true,
      onClick,
    });
    expect(document.querySelector(".minimized__yolo")).not.toBeNull();
    act(() =>
      statusTracker.report("pane-1", {
        agent: "claude",
        edge: { kind: "permission-mode", at: Date.now(), mode: "auto" },
      }),
    );
    expect(document.querySelector(".minimized__yolo")).toBeNull();
  });

  it("replaces native title bubbles with full details after hover intent", () => {
    const button = present(document.querySelector<HTMLButtonElement>(".minimized"), "the .minimized element");
    expect(button.title).toBe("");
    expect(document.querySelector("[role='tooltip']")).toBeNull();

    act(() => {
      button.dispatchEvent(new MouseEvent("mouseover", { bubbles: true }));
      vi.advanceTimersByTime(MINIMIZED_TOOLTIP_DELAY_MS - 1);
    });
    expect(document.querySelector("[role='tooltip']")).toBeNull();

    act(() => vi.advanceTimersByTime(1));
    const tooltip = present(document.querySelector<HTMLElement>("[role='tooltip']"), "the [role='tooltip'] element");
    expect(tooltip.textContent).toContain("A deliberately long agent title");
    expect(tooltip.textContent).toContain("fix/a-deliberately-long-branch");
    expect(button.getAttribute("aria-describedby")).toBe(tooltip.id);

    act(() =>
      button.dispatchEvent(new MouseEvent("mouseout", { bubbles: true })),
    );
    expect(document.querySelector("[role='tooltip']")).toBeNull();
  });

  it("closes the cursor's details when the overflow list scrolls under them; focus keeps its", () => {
    const button = present(document.querySelector<HTMLButtonElement>(".minimized"), "the .minimized element");
    act(() => {
      button.dispatchEvent(new MouseEvent("mouseover", { bubbles: true }));
      vi.advanceTimersByTime(MINIMIZED_TOOLTIP_DELAY_MS);
    });
    expect(document.querySelector("[role='tooltip']")).not.toBeNull();
    // The overflow popover's own scroller: its scroll does not bubble.
    const scroller = present(button.parentElement, "the chip's container");
    act(() => scroller.dispatchEvent(new Event("scroll", { bubbles: false })));
    expect(document.querySelector("[role='tooltip']")).toBeNull();
    // A pending one is cancelled too.
    act(() => button.dispatchEvent(new MouseEvent("mouseover", { bubbles: true })));
    act(() => scroller.dispatchEvent(new Event("scroll", { bubbles: false })));
    act(() => vi.advanceTimersByTime(MINIMIZED_TOOLTIP_DELAY_MS));
    expect(document.querySelector("[role='tooltip']")).toBeNull();
    // Focus's details stay through a scroll.
    act(() => button.focus());
    act(() => scroller.dispatchEvent(new Event("scroll", { bubbles: false })));
    expect(document.querySelector("[role='tooltip']")).not.toBeNull();
    act(() => button.blur());
  });

  it("shows the same details immediately for keyboard focus", () => {
    const button = present(document.querySelector<HTMLButtonElement>(".minimized"), "the .minimized element");
    act(() => button.focus());
    expect(document.querySelector("[role='tooltip']")?.textContent).toContain(
      "fix/a-deliberately-long-branch",
    );

    act(() => button.blur());
    expect(document.querySelector("[role='tooltip']")).toBeNull();
  });

  it("names the pane's team and role in the hover details — the chip is too small for the badge", () => {
    render({
      paneId: "pane-1",
      title: "Claude 1",
      team: { name: "improvements", role: "lead" },
      label: "Show Claude 1, lead on team improvements",
      active: true,
      onClick,
    });
    const button = present(document.querySelector<HTMLButtonElement>(".minimized"), "the .minimized element");
    act(() => button.focus());

    const line = present(document.querySelector<HTMLElement>(
      ".minimized-tooltip__team",
    ), "the .minimized-tooltip__team element");
    // The same wording the header badge offers on its own hover — one home.
    expect(line.textContent).toBe(teamBadgeTitle("improvements", "lead"));
  });

  it("shows no team line for a pane on no team", () => {
    const button = present(document.querySelector<HTMLButtonElement>(".minimized"), "the .minimized element");
    act(() => button.focus());
    expect(document.querySelector("[role='tooltip']")).not.toBeNull();
    expect(document.querySelector(".minimized-tooltip__team")).toBeNull();
  });

  it("closes details and shows the agent on click", () => {
    const button = present(document.querySelector<HTMLButtonElement>(".minimized"), "the .minimized element");
    act(() => button.focus());
    act(() => button.click());

    expect(onClick).toHaveBeenCalledOnce();
    expect(document.querySelector("[role='tooltip']")).toBeNull();
  });

  it("tells the pointer coming onto it and leaving — by moving off, or by its list scrolling away — and nothing while its workspace is off screen", () => {
    const onHover = vi.fn();
    const props = { paneId: "pane-1", title: "Claude 1", label: "Show Claude 1", onClick, onHover };
    render({ ...props, active: true });
    const button = present(document.querySelector<HTMLButtonElement>(".minimized"), "the .minimized element");
    act(() => button.dispatchEvent(new MouseEvent("mouseover", { bubbles: true })));
    expect(onHover.mock.calls).toEqual([[true]]);
    act(() => button.dispatchEvent(new MouseEvent("mouseout", { bubbles: true })));
    expect(onHover.mock.calls).toEqual([[true], [false]]);

    onHover.mockClear();
    act(() => button.dispatchEvent(new MouseEvent("mouseover", { bubbles: true })));
    act(() => present(button.parentElement, "the chip's container").dispatchEvent(new Event("scroll", { bubbles: false })));
    expect(onHover.mock.calls).toEqual([[true], [false]]);

    onHover.mockClear();
    render({ ...props, active: false });
    act(() => button.dispatchEvent(new MouseEvent("mouseover", { bubbles: true })));
    expect(onHover).not.toHaveBeenCalledWith(true);
  });

  it("tells the pointer gone when the chip goes from under it, or its workspace goes off screen — no leave to hear — and nothing when it was not on it", () => {
    const onHover = vi.fn();
    const props = { paneId: "pane-1", title: "Claude 1", label: "Show Claude 1", onClick, onHover };
    render({ ...props, active: true });
    const chip = () => present(document.querySelector<HTMLButtonElement>(".minimized"), "the .minimized element");
    act(() => chip().dispatchEvent(new MouseEvent("mouseover", { bubbles: true })));
    render({ ...props, active: false });
    expect(onHover.mock.calls).toEqual([[true], [false]]);

    onHover.mockClear();
    render({ ...props, active: true });
    act(() => chip().dispatchEvent(new MouseEvent("mouseover", { bubbles: true })));
    act(() => root.render(createElement("div")));
    expect(onHover.mock.calls).toEqual([[true], [false]]);

    onHover.mockClear();
    render({ ...props, active: true });
    act(() => root.render(createElement("div")));
    expect(onHover).not.toHaveBeenCalled();
  });

  it("names its one act as it is given — Show — and draws no Restore and no arrow up", () => {
    const button = present(document.querySelector<HTMLButtonElement>(".minimized"), "the .minimized element");
    expect(button.getAttribute("aria-label")).toBe("Show A deliberately long agent title");
    expect(button.textContent).not.toContain("Restore");
    expect(button.querySelector(".minimized__restore")).toBeNull();
    // The only glyph a running chip draws is its agent's mark.
    expect([...button.querySelectorAll("svg")].every((glyph) => glyph.closest(".minimized__agent") !== null)).toBe(true);
  });

  it("wears the pane's status frame — attention must survive minimizing", () => {
    let button = present(document.querySelector<HTMLButtonElement>(".minimized"), "the .minimized element");
    expect(button.className).not.toContain("minimized--frame");

    act(() =>
      statusTracker.report("pane-1", {
        agent: "claude",
        edge: { kind: "waiting", at: Date.now(), reason: "permission" },
      }),
    );
    button = present(document.querySelector<HTMLButtonElement>(".minimized"), "the .minimized element");
    expect(button.className).toContain("minimized--frame-waiting");

    act(() =>
      statusTracker.report("pane-1", {
        agent: "claude",
        edge: { kind: "turn-end", at: Date.now() },
      }),
    );
    button = present(document.querySelector<HTMLButtonElement>(".minimized"), "the .minimized element");
    // No selection in the tray: done shows on its own rung.
    expect(button.className).toContain("minimized--frame-done");

    act(() =>
      statusTracker.report("pane-1", {
        agent: "claude",
        edge: { kind: "turn-start", at: Date.now() },
      }),
    );
    button = present(document.querySelector<HTMLButtonElement>(".minimized"), "the .minimized element");
    // A running agent shows too — the tray is exactly where it isn't on screen.
    expect(button.className).toContain("minimized--frame-working");
  });

  it("names the pane's live status in the hover details", () => {
    const button = present(document.querySelector<HTMLButtonElement>(".minimized"), "the .minimized element");
    const hover = () => {
      act(() => {
        button.dispatchEvent(new MouseEvent("mouseover", { bubbles: true }));
        vi.advanceTimersByTime(MINIMIZED_TOOLTIP_DELAY_MS);
      });
    };

    // No activity yet — no status line at all.
    hover();
    expect(
      document.querySelector(".minimized-tooltip__status"),
    ).toBeNull();

    act(() =>
      statusTracker.report("pane-1", {
        agent: "claude",
        edge: { kind: "waiting", at: Date.now(), reason: "permission" },
      }),
    );
    hover();
    const status = present(document.querySelector<HTMLElement>(
      ".minimized-tooltip__status",
    ), "the .minimized-tooltip__status element");
    expect(status.textContent).toContain("Needs approval");
    expect(status.className).toContain("minimized-tooltip__status--waiting");

    act(() =>
      statusTracker.report("pane-1", {
        agent: "claude",
        edge: { kind: "turn-end", at: Date.now() },
      }),
    );
    hover();
    expect(
      document.querySelector(".minimized-tooltip__status")?.textContent,
    ).toContain("Done");
  });

  it("a retired pane's stand-in keeps no status frame — the tracker is the one authority", () => {
    // Suspend goes through the orchestrator's retire, which clears the
    // pane's activity; the stand-in renders the store verbatim and derives
    // no liveness gate of its own.
    act(() =>
      statusTracker.report("pane-1", {
        agent: "claude",
        edge: { kind: "waiting", at: Date.now(), reason: "permission" },
      }),
    );
    act(() => statusTracker.clear("pane-1"));
    render({
      paneId: "pane-1",
      title: "Claude 1",
      label: "Show Claude 1",
      stopped: true,
      active: true,
      onClick,
    });
    const button = present(document.querySelector<HTMLButtonElement>(".minimized"), "the .minimized element");
    // No stale status frame: only the stopped ring a suspended agent wears.
    expect(button.className).toBe("minimized minimized--chip minimized--frame-stopped");
  });
});

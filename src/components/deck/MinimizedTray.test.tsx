// @vitest-environment happy-dom
import { act, createElement, useState, type ReactElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createAgentStatusTracker } from "../../app/testing";
import { AppRuntimeProvider } from "../../app/runtimeContext";
import {
  MinimizedTray,
  type MinimizedTrayEntry,
  visibleTrayItemCount,
} from "./MinimizedTray";
import { MinimizedItem } from "./MinimizedItem";
import { inertBackground } from "../../ui/inertBackground";
import { TRAY_LABELS, trayRuns, type TrayChip, type TrayRun } from "../../presentation/trayView";
import { present } from "@keepdeck/plugin-api/testing";

/** The runtime slice the stand-ins read (their activity selector). No test
 * here reports activity, so one instance across the file is inert. */
const runtime = {
  statusTracker: createAgentStatusTracker(),
};
const withRuntime = (el: ReactElement) => (
  <AppRuntimeProvider runtime={runtime}>{el}</AppRuntimeProvider>
);

/** A chip alone in its run: the run's words, which it begins. */
const ALONE: TrayRun = { label: "Minimized:", starts: true };

describe("visibleTrayItemCount", () => {
  it("shows every natural-width item when the row fits exactly", () => {
    // 200 + 210 + 220px items + 2 × 8px gaps.
    expect(visibleTrayItemCount(646, [200, 210, 220])).toBe(3);
  });

  it("reserves the last slot for an explicit overflow control", () => {
    expect(visibleTrayItemCount(645, [200, 210, 220])).toBe(2);
    // 200px item + 8px gap + 48px overflow control.
    expect(visibleTrayItemCount(256, [200, 210, 220])).toBe(1);
    expect(visibleTrayItemCount(255, [200, 210, 220])).toBe(0);
  });

  it("handles empty and single-item trays without inventing overflow", () => {
    expect(visibleTrayItemCount(1000, [])).toBe(0);
    expect(visibleTrayItemCount(272, [272])).toBe(1);
  });

  it("caps pathological measurements at the visual 272px maximum", () => {
    expect(visibleTrayItemCount(328, [400, 100])).toBe(1);
  });
});

describe("MinimizedTray", () => {
  let root: Root;
  let viewportWidth: number;
  let measuredItemWidths: number[];
  let resizeCallback: ResizeObserverCallback = () => {};
  let observed: Element[] = [];
  let rectSpy: ReturnType<typeof vi.spyOn>;
  const shows = [vi.fn(), vi.fn(), vi.fn(), vi.fn()];
  const hovers = [vi.fn(), vi.fn(), vi.fn(), vi.fn()];

  /** Agent 1 behind lead; Agents 2 and 3 minimized, one run; Agent 4
   * suspended — the runs as the stage reads them off the chips. */
  const reasons: TrayChip["reason"][] = [
    { kind: "behind", pane: "lead" },
    { kind: "minimized" },
    { kind: "minimized" },
    { kind: "suspended" },
  ];
  const runs = trayRuns(
    reasons.map((reason, index) => ({ paneId: `pane-${index + 1}`, reason })),
    (paneId) => paneId,
  );

  const entries: MinimizedTrayEntry[] = shows.map((onShow, index) => ({
    id: `pane-${index + 1}`,
    title: `Agent ${index + 1}`,
    gitBadge: {
      label: `fix/branch-${index + 1}`,
      title: `fix/branch-${index + 1}`,
    },
    label: `Show Agent ${index + 1}`,
    run: runs[index],
    onShow,
    onHover: hovers[index],
  }));

  /** The words drawn before the chips, in the row and in the popover. */
  const reasonsIn = (selector: string) =>
    [...document.querySelectorAll(`${selector} .deck__tray-reason`)].map((reason) => reason.textContent);

  beforeEach(() => {
    document.body.innerHTML = "<div id='host'></div>";
    Object.defineProperties(document.documentElement, {
      clientWidth: { configurable: true, value: 1000 },
      clientHeight: { configurable: true, value: 700 },
    });
    viewportWidth = 640;
    measuredItemWidths = [208, 216, 224, 232];
    shows.forEach((show) => show.mockClear());
    hovers.forEach((hover) => hover.mockClear());

    rectSpy = vi
      .spyOn(HTMLElement.prototype, "getBoundingClientRect")
      .mockImplementation(function (this: HTMLElement) {
        if (this.classList.contains("deck__tray-items")) {
          return domRect({ width: viewportWidth, right: viewportWidth });
        }
        // A slot of the sizer: a chip and the words of the run it begins.
        if (this.classList.contains("deck__tray-slot") && this.parentElement?.classList.contains("deck__tray-sizer")) {
          const index = Array.from(this.parentElement.children).indexOf(
            this,
          );
          const width = measuredItemWidths[index] ?? 272;
          return domRect({
            width,
            right: width,
            height: 26,
            bottom: 26,
          });
        }
        if (this.classList.contains("minimized-overflow__trigger")) {
          return domRect({
            top: 650,
            bottom: 676,
            left: 600,
            right: 648,
            width: 48,
            height: 26,
          });
        }
        if (this.classList.contains("minimized-overflow")) {
          return domRect({ width: 288, height: 150, right: 288, bottom: 150 });
        }
        return domRect();
      });

    class ResizeObserverMock {
      constructor(callback: ResizeObserverCallback) {
        resizeCallback = callback;
      }
      observe = vi.fn((element: Element) => observed.push(element));
      unobserve = vi.fn();
      disconnect = vi.fn();
    }
    vi.stubGlobal("ResizeObserver", ResizeObserverMock);
    observed = [];
    root = createRoot(present(document.getElementById("host"), "the #host element"));
  });

  afterEach(() => {
    act(() => root.unmount());
    rectSpy.mockRestore();
    vi.unstubAllGlobals();
    Reflect.deleteProperty(document.documentElement, "clientWidth");
    Reflect.deleteProperty(document.documentElement, "clientHeight");
  });

  it("re-measures when one chip changes width, not only the whole shelf", () => {
    // A chip's word ("needs you") comes and goes with its agent's status; a
    // slot narrower than the widest changes size without the sizer moving.
    act(() =>
      root.render(withRuntime(createElement(MinimizedTray, { entries, active: true }))),
    );
    const slots = [...document.querySelectorAll(".deck__tray-sizer > .deck__tray-slot")];
    expect(slots).toHaveLength(entries.length);
    for (const slot of slots) expect(observed).toContain(slot);
  });

  it("measures each chip with the words of the run it begins, in one slot", () => {
    act(() =>
      root.render(withRuntime(createElement(MinimizedTray, { entries, active: true }))),
    );
    const slots = [...document.querySelectorAll(".deck__tray-sizer > .deck__tray-slot")];
    expect(slots.map((slot) => slot.querySelector(".deck__tray-reason")?.textContent ?? null)).toEqual([
      "Behind lead:",
      "Minimized:",
      null,
      "Suspended:",
    ]);
    for (const slot of slots) expect(slot.querySelectorAll(".minimized--measure")).toHaveLength(1);
  });

  it("says each run's reason once, before its first chip, and no count of the shelf", () => {
    viewportWidth = 1120;
    act(() =>
      root.render(withRuntime(createElement(MinimizedTray, { entries, active: true }))),
    );
    expect(document.querySelectorAll(".deck__tray-items .minimized--chip")).toHaveLength(4);
    expect(reasonsIn(".deck__tray-items")).toEqual(["Behind lead:", "Minimized:", "Suspended:"]);
    // Each before the chip that begins its run, in the chip's own slot.
    const slots = [...document.querySelectorAll(".deck__tray-items > .deck__tray-slot")];
    expect(slots.map((slot) => slot.textContent)).toEqual([
      "Behind lead:Agent 1",
      "Minimized:Agent 2",
      "Agent 3",
      "Suspended:Agent 4",
    ]);
    expect(document.querySelector(".deck__tray-label")).toBeNull();
    expect(document.querySelector(".deck__tray")?.textContent).not.toContain("·");
  });

  it("keeps one row and exposes only the entries represented by +N", async () => {
    act(() =>
      root.render(withRuntime(createElement(MinimizedTray, { entries, active: true }))),
    );

    expect(
      document.querySelectorAll(".deck__tray-items .minimized--chip"),
    ).toHaveLength(2);
    const overflow = present(document.querySelector<HTMLButtonElement>(
      ".minimized-overflow__trigger",
    ), "the .minimized-overflow__trigger element");
    expect(overflow.textContent).toBe("+2");
    expect(overflow.getAttribute("aria-label")).toBe(TRAY_LABELS.more(2));
    expect(overflow.getAttribute("aria-expanded")).toBe("false");

    act(() => overflow.click());
    const popover = present(document.querySelector<HTMLElement>("[role='dialog']"), "the [role='dialog'] element");
    expect(popover.getAttribute("aria-label")).toBe(TRAY_LABELS.overflow);
    expect(present(popover.querySelector(".minimized-overflow__header"), "the popover's header").textContent).toBe(
      `${TRAY_LABELS.overflow}2`,
    );
    expect(popover.getAttribute("aria-modal")).toBe("false");
    expect(document.activeElement).toBe(popover);
    expect(popover.style.width).toBe("248px");
    expect(
      popover.querySelectorAll(".minimized-overflow__list .minimized--chip"),
    ).toHaveLength(2);
    expect(popover.textContent).not.toContain("Agent 1");
    expect(popover.textContent).not.toContain("Agent 2");
    expect(popover.textContent).toContain("Agent 3");
    expect(popover.textContent).toContain("Agent 4");
    expect(overflow.getAttribute("aria-expanded")).toBe("true");

    // A dialog stacked over the popover owns Escape. This listener is
    // capture-phase, so without the yield it dismissed the popover first and
    // then handed focus to an anchor the layer had made unfocusable.
    const layer = document.body.appendChild(document.createElement("div"));
    const releaseLayer = inertBackground(layer);
    act(() =>
      window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" })),
    );
    expect(document.querySelector("[role='dialog']")).not.toBeNull();
    releaseLayer();
    layer.remove();

    act(() =>
      window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" })),
    );
    expect(document.querySelector("[role='dialog']")).toBeNull();
    expect(document.activeElement).toBe(overflow);

    act(() => overflow.click());
    const reopened = present(document.querySelector<HTMLElement>("[role='dialog']"), "the [role='dialog'] element");

    const fourth = present(reopened.querySelector<HTMLButtonElement>(
      "[aria-label='Show Agent 4']",
    ), "the [aria-label='Show Agent 4'] element");
    act(() => fourth.click());
    expect(shows[3]).toHaveBeenCalledOnce();
    expect(document.querySelector("[role='dialog']")).toBeNull();
    await act(
      () =>
        new Promise<void>((resolve) => {
          window.requestAnimationFrame(() => resolve());
        }),
    );
    expect(document.activeElement).toBe(overflow);
  });

  it("tells each chip's own entry of the pointer on it — in the row and in the popover", () => {
    act(() =>
      root.render(withRuntime(createElement(MinimizedTray, { entries, active: true }))),
    );
    const hoverOn = (label: string) => {
      const chip = present(document.querySelector<HTMLButtonElement>(`[aria-label='${label}']`), label);
      act(() => chip.dispatchEvent(new MouseEvent("mouseover", { bubbles: true })));
      act(() => chip.dispatchEvent(new MouseEvent("mouseout", { bubbles: true })));
    };
    hoverOn("Show Agent 2");
    expect(hovers[1].mock.calls).toEqual([[true], [false]]);
    act(() =>
      present(document.querySelector<HTMLButtonElement>(".minimized-overflow__trigger"), "the +N trigger").click(),
    );
    hoverOn("Show Agent 4");
    expect(hovers[3].mock.calls).toEqual([[true], [false]]);
    for (const other of [hovers[0], hovers[2]]) expect(other).not.toHaveBeenCalled();
  });

  it("tells a chip's entry the pointer gone when Escape closes the popover under it", () => {
    act(() =>
      root.render(withRuntime(createElement(MinimizedTray, { entries, active: true }))),
    );
    act(() =>
      present(document.querySelector<HTMLButtonElement>(".minimized-overflow__trigger"), "the +N trigger").click(),
    );
    const chip = present(document.querySelector<HTMLButtonElement>("[aria-label='Show Agent 4']"), "Show Agent 4");
    act(() => chip.dispatchEvent(new MouseEvent("mouseover", { bubbles: true })));
    act(() => window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" })));

    expect(document.querySelector("[role='dialog']")).toBeNull();
    expect(hovers[3].mock.calls).toEqual([[true], [false]]);
  });

  it("repeats in the popover the reason of a run the row began, and says each run there once", () => {
    // The row draws Agents 1 and 2; Agent 3 is in the run Agent 2 began.
    act(() =>
      root.render(withRuntime(createElement(MinimizedTray, { entries, active: true }))),
    );
    expect(reasonsIn(".deck__tray-items")).toEqual(["Behind lead:", "Minimized:"]);
    act(() =>
      present(document.querySelector<HTMLButtonElement>(".minimized-overflow__trigger"), "the +N trigger").click(),
    );
    const list = present(document.querySelector("[role='dialog'] .minimized-overflow__list"), "the popover's list");
    expect([...list.children].map((row) => row.textContent)).toEqual([
      "Minimized:",
      "Agent 3",
      "Suspended:",
      "Agent 4",
    ]);
  });

  it("removes overflow when a resize makes every item fit", () => {
    act(() =>
      root.render(withRuntime(createElement(MinimizedTray, { entries, active: true }))),
    );
    expect(document.querySelector(".minimized-overflow__trigger")).not.toBeNull();

    viewportWidth = 1120;
    act(() =>
      resizeCallback([], {
        observe: () => {},
        unobserve: () => {},
        disconnect: () => {},
      }),
    );

    expect(
      document.querySelectorAll(".deck__tray-items .minimized--chip"),
    ).toHaveLength(4);
    expect(document.querySelector(".minimized-overflow__trigger")).toBeNull();
  });

  it("suppresses its portaled dialog when the source workspace deactivates", () => {
    act(() =>
      root.render(withRuntime(createElement(MinimizedTray, { entries, active: true }))),
    );
    const overflow = present(document.querySelector<HTMLButtonElement>(
      ".minimized-overflow__trigger",
    ), "the .minimized-overflow__trigger element");
    act(() => overflow.click());
    expect(document.querySelector("[role='dialog']")).not.toBeNull();

    act(() =>
      root.render(withRuntime(createElement(MinimizedTray, { entries, active: false }))),
    );
    expect(document.querySelector("[role='dialog']")).toBeNull();
    expect(overflow.getAttribute("aria-expanded")).toBe("false");
  });

  it("keeps focus on a restore action while an open dialog repositions", () => {
    act(() =>
      root.render(withRuntime(createElement(MinimizedTray, { entries, active: true }))),
    );
    const overflow = present(document.querySelector<HTMLButtonElement>(
      ".minimized-overflow__trigger",
    ), "the .minimized-overflow__trigger element");
    act(() => overflow.click());
    const restore = present(document.querySelector<HTMLButtonElement>(
      "[aria-label='Show Agent 4']",
    ), "the [aria-label='Show Agent 4'] element");
    act(() => restore.focus());
    expect(document.activeElement).toBe(restore);

    measuredItemWidths = [208, 216, 224, 260];
    const updatedEntries = entries.map((entry) =>
      entry.id === "pane-4" ? { ...entry, title: "Renamed Agent 4" } : entry,
    );
    act(() =>
      root.render(
        withRuntime(
          createElement(MinimizedTray, {
            entries: updatedEntries,
            active: true,
          }),
        ),
      ),
    );

    expect(document.activeElement).toBe(restore);
    expect(
      document.querySelector<HTMLElement>("[role='dialog']")?.style.width,
    ).toBe("276px");
  });

  it("focuses the restored pane when a direct final chip disappears", () => {
    let frame: FrameRequestCallback | null = null;
    const requestFrame = vi
      .spyOn(window, "requestAnimationFrame")
      .mockImplementation((callback) => {
        frame = callback;
        return 1;
      });

    function DirectRestoreHarness() {
      const [restored, setRestored] = useState(false);
      const entry: MinimizedTrayEntry = {
        id: "direct-pane",
        title: "Direct agent",
        label: "Show direct agent",
        run: ALONE,
        onShow: () => setRestored(true),
        onHover: () => {},
      };
      return (
        <>
          <section
            data-pane-id="direct-pane"
            tabIndex={-1}
            hidden={!restored}
          />
          {!restored && <MinimizedTray entries={[entry]} active />}
        </>
      );
    }

    act(() => root.render(withRuntime(<DirectRestoreHarness />)));
    const restore = present(document.querySelector<HTMLButtonElement>(
      "[aria-label='Show direct agent']",
    ), "the [aria-label='Show direct agent'] element");
    act(() => restore.focus());
    act(() => restore.click());

    const pane = present(document.querySelector<HTMLElement>(
      "[data-pane-id='direct-pane']",
    ), "the [data-pane-id='direct-pane'] element");
    expect(document.activeElement).not.toBe(pane);
    act(() => frame?.(0));
    expect(document.activeElement).toBe(pane);

    requestFrame.mockRestore();
  });

  it("moves focus to the stand-in that replaces a restored tray chip", () => {
    let frame: FrameRequestCallback | null = null;
    const requestFrame = vi
      .spyOn(window, "requestAnimationFrame")
      .mockImplementation((callback) => {
        frame = callback;
        return 1;
      });

    function ReplacementHarness() {
      const [inTray, setInTray] = useState(true);
      const entry: MinimizedTrayEntry = {
        id: "shared-pane",
        title: "Shared agent",
        label: "Show shared agent",
        run: ALONE,
        onShow: () => setInTray(false),
        onHover: () => {},
      };
      return inTray ? (
        <MinimizedTray entries={[entry]} active />
      ) : (
        <MinimizedItem
          paneId="shared-pane"
          title="Shared agent"
          label="Show shared agent from elsewhere"
          active
          restorePaneId="shared-pane"
          onClick={() => {}}
        />
      );
    }

    act(() => root.render(withRuntime(<ReplacementHarness />)));
    const restore = present(document.querySelector<HTMLButtonElement>(
      "[aria-label='Show shared agent']",
    ), "the [aria-label='Show shared agent'] element");
    act(() => restore.focus());
    act(() => restore.click());
    const replacement = present(document.querySelector<HTMLButtonElement>(
      "[data-restore-pane-id='shared-pane']",
    ), "the [data-restore-pane-id='shared-pane'] element");
    expect(document.activeElement).not.toBe(replacement);
    act(() => frame?.(0));
    expect(document.activeElement).toBe(replacement);

    requestFrame.mockRestore();
  });

  it("focuses the restored pane when restoring the last hidden entry removes +N", () => {
    viewportWidth = 0;
    let frame: FrameRequestCallback | null = null;
    const requestFrame = vi
      .spyOn(window, "requestAnimationFrame")
      .mockImplementation((callback) => {
        frame = callback;
        return 1;
      });

    function LastRestoreHarness() {
      const [restored, setRestored] = useState(false);
      const entry: MinimizedTrayEntry = {
        id: "last-pane",
        title: "Last agent",
        label: "Show last agent",
        run: ALONE,
        onShow: () => setRestored(true),
        onHover: () => {},
      };
      return (
        <>
          <section
            data-pane-id="last-pane"
            tabIndex={-1}
            hidden={!restored}
          />
          {!restored && <MinimizedTray entries={[entry]} active />}
        </>
      );
    }

    act(() => root.render(withRuntime(<LastRestoreHarness />)));
    const overflow = present(document.querySelector<HTMLButtonElement>(
      ".minimized-overflow__trigger",
    ), "the .minimized-overflow__trigger element");
    act(() => overflow.click());
    const restore = present(document.querySelector<HTMLButtonElement>(
      "[aria-label='Show last agent']",
    ), "the [aria-label='Show last agent'] element");
    act(() => restore.click());

    expect(document.querySelector(".minimized-overflow__trigger")).toBeNull();
    const pane = present(document.querySelector<HTMLElement>(
      "[data-pane-id='last-pane']",
    ), "the [data-pane-id='last-pane'] element");
    expect(document.activeElement).not.toBe(pane);
    act(() => frame?.(0));
    expect(document.activeElement).toBe(pane);

    requestFrame.mockRestore();
  });
});

function domRect(
  overrides: Partial<DOMRect> = {},
): DOMRect {
  const left = overrides.left ?? 0;
  const top = overrides.top ?? 0;
  const width = overrides.width ?? 0;
  const height = overrides.height ?? 0;
  return {
    x: left,
    y: top,
    top,
    right: overrides.right ?? left + width,
    bottom: overrides.bottom ?? top + height,
    left,
    width,
    height,
    toJSON: () => ({}),
  };
}

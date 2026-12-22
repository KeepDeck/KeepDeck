// @vitest-environment happy-dom
import { present } from "@keepdeck/plugin-api/testing";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createDragManager } from "./dragManager";
import { pointerEvent } from "./dragManager.test-support";
import { EDGE_SCROLL_BAND_PX, EDGE_SCROLL_MAX, edgeScrollSpeed } from "./edgeScroll";

describe("how fast a list scrolls under a drag", () => {
  const box = { top: 100, bottom: 500 };

  it("is nothing away from the edges, faster the nearer, full at the edge and past it", () => {
    expect(edgeScrollSpeed(300, box)).toBe(0);
    expect(edgeScrollSpeed(500 - EDGE_SCROLL_BAND_PX, box)).toBe(0);
    expect(edgeScrollSpeed(500 - EDGE_SCROLL_BAND_PX / 2, box)).toBe(EDGE_SCROLL_MAX / 2);
    expect(edgeScrollSpeed(500, box)).toBe(EDGE_SCROLL_MAX);
    expect(edgeScrollSpeed(700, box)).toBe(EDGE_SCROLL_MAX);
    // Up by the top edge, as fast.
    expect(edgeScrollSpeed(100 + EDGE_SCROLL_BAND_PX / 2, box)).toBe(-EDGE_SCROLL_MAX / 2);
    expect(edgeScrollSpeed(0, box)).toBe(-EDGE_SCROLL_MAX);
  });

  it("keeps a still middle in a list too low for both bands", () => {
    expect(edgeScrollSpeed(140, { top: 100, bottom: 180 })).toBe(0);
    expect(edgeScrollSpeed(5, { top: 5, bottom: 5 })).toBe(0);
  });
});

describe("a drag near a list's edge", () => {
  beforeEach(() => void vi.useFakeTimers());
  afterEach(() => {
    window.dispatchEvent(pointerEvent("pointerup"));
    vi.runOnlyPendingTimers();
    vi.useRealTimers();
    vi.restoreAllMocks();
    document.body.innerHTML = "";
  });

  /** A list from 0 to 400 with 1000px in it, a drag begun on its row. */
  function dragged({ asks = true } = {}) {
    document.body.innerHTML = '<div id="list" style="overflow-y: auto"><button id="row"></button></div>';
    const list = present(document.getElementById("list"), "the list");
    const row = present(document.getElementById("row"), "its row");
    let top = 0;
    Object.defineProperties(list, {
      clientHeight: { value: 400 },
      scrollHeight: { value: 1000 },
      scrollTop: { get: () => top, set: (to: number) => void (top = Math.min(600, Math.max(0, to))) },
    });
    vi.spyOn(list, "getBoundingClientRect").mockReturnValue(new DOMRect(0, 0, 300, 400));
    const onEdgeScroll = vi.fn();
    const drags = createDragManager();
    row.addEventListener("pointerdown", (event) => void drags.start(event, { source: "row", startThresholdPx: 5, onEdgeScroll: asks ? onEdgeScroll : undefined }));
    row.dispatchEvent(pointerEvent("pointerdown", { clientX: 50, clientY: 200 }));
    const move = (clientX: number, clientY: number) => window.dispatchEvent(pointerEvent("pointermove", { clientX, clientY }));
    return { list, drags, move, onEdgeScroll };
  }

  it("scrolls it while the pointer rests there, up to its end, and says so after each step", () => {
    const { list, move, onEdgeScroll } = dragged();
    move(50, 200);
    move(50, 300);
    vi.advanceTimersByTime(200);
    expect(list.scrollTop).toBe(0);
    expect(onEdgeScroll).not.toHaveBeenCalled();
    move(50, 400);
    vi.advanceTimersByTime(100);
    const reached = list.scrollTop;
    expect(reached).toBeGreaterThan(60);
    expect(onEdgeScroll).toHaveBeenCalled();
    vi.advanceTimersByTime(2000);
    expect(list.scrollTop).toBe(600);
    // Back up by the top edge.
    move(50, 0);
    vi.advanceTimersByTime(100);
    expect(list.scrollTop).toBeLessThan(600);
  });

  it("stands still beside the list, away from the edge again, and once the drag is dropped or cancelled", () => {
    const enders: [string, (rig: ReturnType<typeof dragged>) => void][] = [
      ["beside it", ({ move }) => void move(301, 400)],
      ["away from the edge", ({ move }) => void move(50, 200)],
      ["dropped", () => void window.dispatchEvent(pointerEvent("pointerup", { clientX: 50, clientY: 400 }))],
      ["cancelled", ({ drags }) => drags.cancel("escape")],
    ];
    for (const [what, end] of enders) {
      const rig = dragged();
      rig.move(50, 400);
      vi.advanceTimersByTime(100);
      end(rig);
      const at = rig.list.scrollTop;
      expect(at, what).toBeGreaterThan(0);
      vi.advanceTimersByTime(500);
      expect(rig.list.scrollTop, what).toBe(at);
      rig.drags.cancel("escape");
      window.dispatchEvent(pointerEvent("pointerup"));
    }
  });

  it("leaves alone the list of a drag that did not ask for it", () => {
    const quiet = dragged({ asks: false });
    quiet.move(50, 400);
    vi.advanceTimersByTime(500);
    expect(quiet.list.scrollTop).toBe(0);
  });
});

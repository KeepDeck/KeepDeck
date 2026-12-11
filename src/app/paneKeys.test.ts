import { describe, expect, it, vi } from "vitest";
import { reportPaneEntry, subscribePaneComposerTouched, subscribePaneEntries } from "./paneKeys";

describe("paneKeys", () => {
  it("hands every subscriber the pane and what was entered", () => {
    const first = vi.fn();
    const second = vi.fn();
    const stopFirst = subscribePaneEntries(first);
    const stopSecond = subscribePaneEntries(second);
    try {
      reportPaneEntry("pane-1", { kind: "key", navigation: false });
      reportPaneEntry("pane-1", { kind: "text" });
      expect(first.mock.calls).toEqual([
        ["pane-1", { kind: "key", navigation: false }],
        ["pane-1", { kind: "text" }],
      ]);
      expect(second.mock.calls).toEqual(first.mock.calls);
    } finally {
      stopFirst();
      stopSecond();
    }
  });

  it("stops at unsubscribe, and only for the one that left", () => {
    const staying = vi.fn();
    const leaving = vi.fn();
    const stopStaying = subscribePaneEntries(staying);
    subscribePaneEntries(leaving)();
    try {
      reportPaneEntry("pane-1", { kind: "key", navigation: true });
      expect(leaving).not.toHaveBeenCalled();
      expect(staying).toHaveBeenCalledOnce();
    } finally {
      stopStaying();
    }
  });

  it("survives a subscriber that leaves mid-report", () => {
    // The dispatch iterates a COPY for this: a listener that unsubscribes
    // while being notified would otherwise mutate the set under the loop
    // and the next listener would be skipped.
    const later = vi.fn();
    let stopEarly = () => {};
    const early = vi.fn(() => stopEarly());
    stopEarly = subscribePaneEntries(early);
    const stopLater = subscribePaneEntries(later);
    try {
      reportPaneEntry("pane-1", { kind: "text" });
      expect(later).toHaveBeenCalledOnce();
      reportPaneEntry("pane-1", { kind: "text" });
      expect(early).toHaveBeenCalledOnce();
    } finally {
      stopLater();
    }
  });

  it("says a composer was touched by any entry, a key or text", () => {
    const touched: string[] = [];
    const off = subscribePaneComposerTouched((paneId) => touched.push(paneId));
    reportPaneEntry("pane-6", { kind: "key", navigation: true });
    reportPaneEntry("pane-7", { kind: "text" });
    off();
    reportPaneEntry("pane-6", { kind: "text" });
    expect(touched).toEqual(["pane-6", "pane-7"]);
  });
});

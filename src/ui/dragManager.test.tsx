// @vitest-environment happy-dom
import { act, createElement, Fragment, type PointerEvent as ReactPointerEvent, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  createDragManager,
  DragManagerProvider,
  placeDragLabel,
  useDragManager,
  usePointerDrag,
  type DragManager,
} from "./dragManager";
import { pointerEvent } from "./dragManager.test-support";
import { present } from "@keepdeck/plugin-api/testing";

describe("usePointerDrag", () => {
  let host: HTMLDivElement;
  let root: Root;
  let drags: DragManager;
  let events: string[];
  let clicks: number;
  /** Whether the agent's terminal — a textarea on the page — heard each
   * Escape that reached it. */
  let heard: number;
  let field: HTMLTextAreaElement;

  beforeEach(() => {
    vi.useFakeTimers();
    events = [];
    clicks = 0;
    heard = 0;
    drags = createDragManager();
    host = document.body.appendChild(document.createElement("div"));
    field = document.body.appendChild(document.createElement("textarea"));
    field.addEventListener("keydown", () => {
      heard += 1;
    });
    root = createRoot(host);
  });

  afterEach(() => {
    act(() => root.unmount());
    // The press let go: the rest a cancelled gesture keeps is spent, and no
    // test inherits it.
    window.dispatchEvent(pointerEvent("pointerup"));
    act(() => vi.runOnlyPendingTimers());
    vi.useRealTimers();
    document.body.innerHTML = "";
  });

  function Probe({ id = "source", label }: { id?: string; label: string }) {
    const drag = usePointerDrag<{ id: string }>({
      holdMs: 300,
      cancelBeforeStartPx: 10,
      onStart: () => events.push(`start:${label}`),
      onMove: () => events.push(`move:${label}`),
      onDrop: () => events.push(`drop:${label}`),
      onCancel: (_frame, reason) => events.push(`cancel:${label}:${reason}`),
    });
    return createElement(
      "button",
      {
        id,
        onClick: () => {
          clicks += 1;
        },
        onPointerDown: (event: ReactPointerEvent<HTMLButtonElement>) =>
          drag.startPointerDrag(event.nativeEvent, { id }),
      },
      "drag",
    );
  }

  const inDrags = (children: ReactNode) =>
    createElement(DragManagerProvider, { manager: drags }, children);
  const render = (label: string) =>
    act(() => root.render(inDrags(createElement(Probe, { label }))));

  const source = (id = "source") => present(document.getElementById(id), `the drag source ${id}`);
  /** A held press on the source that has become a gesture. */
  const startGesture = (id = "source") =>
    act(() => {
      source(id).dispatchEvent(pointerEvent("pointerdown"));
      vi.advanceTimersByTime(300);
    });
  /** Escape typed into the terminal's textarea; answers the event. */
  const escape = () => {
    const event = new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true });
    act(() => void field.dispatchEvent(event));
    return event;
  };
  /** The press released, and the click the browser makes of it. */
  const release = () =>
    act(() => {
      window.dispatchEvent(pointerEvent("pointerup"));
      source().dispatchEvent(new MouseEvent("click", { bubbles: true }));
    });

  it("arms a long-press drag at 300ms and uses the latest callbacks", () => {
    render("old");
    act(() => {
      source().dispatchEvent(pointerEvent("pointerdown", { clientY: 0 }));
      vi.advanceTimersByTime(299);
    });
    expect(events).toEqual([]);

    act(() => vi.advanceTimersByTime(1));
    expect(events).toEqual(["start:old"]);

    render("new");
    act(() =>
      window.dispatchEvent(pointerEvent("pointermove", { clientY: 4 })),
    );
    act(() => window.dispatchEvent(pointerEvent("pointerup", { clientY: 4 })));
    expect(events).toEqual(["start:old", "move:new", "drop:new"]);
  });

  it("cancels a pending hold when the pointer drifts too far", () => {
    render("only");
    act(() => {
      source().dispatchEvent(pointerEvent("pointerdown", { clientY: 0 }));
      window.dispatchEvent(pointerEvent("pointermove", { clientY: 11 }));
      vi.advanceTimersByTime(300);
      window.dispatchEvent(pointerEvent("pointerup", { clientY: 11 }));
    });
    expect(events).toEqual([]);
  });

  it("suppresses the synthesized click after a completed drag", () => {
    render("only");
    act(() => {
      source().dispatchEvent(pointerEvent("pointerdown"));
      vi.advanceTimersByTime(300);
      window.dispatchEvent(pointerEvent("pointerup"));
      source().dispatchEvent(new MouseEvent("click", { bubbles: true }));
    });
    expect(clicks).toBe(0);
  });

  it("keeps a gesture's Escape to itself: the gesture ends, the terminal never hears it", () => {
    render("only");
    startGesture();
    const typed = escape();
    expect(events).toEqual(["start:only", "cancel:only:escape"]);
    expect(heard).toBe(0);
    expect(typed.defaultPrevented).toBe(true);
  });

  it("stops a gesture's Escape before the document's capture and the window's later listeners", () => {
    let elsewhere = 0;
    const hear = () => {
      elsewhere += 1;
    };
    // A page listener on the document in capture, as a popover's, set
    // before the gesture; one on the window in capture, set during it.
    document.addEventListener("keydown", hear, true);
    try {
      render("only");
      startGesture();
      window.addEventListener("keydown", hear, true);
      escape();
      expect(events).toEqual(["start:only", "cancel:only:escape"]);
      expect(elsewhere).toBe(0);
    } finally {
      document.removeEventListener("keydown", hear, true);
      window.removeEventListener("keydown", hear, true);
    }
  });

  it("leaves Escape alone when no drag is under way", () => {
    render("only");
    const typed = escape();
    expect(heard).toBe(1);
    expect(typed.defaultPrevented).toBe(false);
  });

  it("drops a press not yet a gesture on Escape and lets the Escape go on", () => {
    render("only");
    act(() => {
      source().dispatchEvent(pointerEvent("pointerdown"));
      vi.advanceTimersByTime(100);
    });
    const typed = escape();
    expect(heard).toBe(1);
    expect(typed.defaultPrevented).toBe(false);
    act(() => vi.advanceTimersByTime(300));
    expect(events).toEqual([]);
  });

  it("ends a gesture when the pointer is cancelled, the window loses it, resizes, hides or opens a context menu", () => {
    render("only");
    const hidden = () => {
      Object.defineProperty(document, "visibilityState", { configurable: true, get: () => "hidden" });
      try {
        document.dispatchEvent(new Event("visibilitychange"));
      } finally {
        Reflect.deleteProperty(document, "visibilityState");
      }
    };
    const ends: [string, () => void][] = [
      ["pointercancel", () => source().dispatchEvent(pointerEvent("pointercancel"))],
      ["blur", () => window.dispatchEvent(new FocusEvent("blur"))],
      ["resize", () => window.dispatchEvent(new UIEvent("resize"))],
      ["hidden", hidden],
      ["contextmenu", () => source().dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true }))],
    ];
    for (const [, end] of ends) {
      startGesture();
      act(end);
    }
    expect(events.filter((e) => e.startsWith("cancel:"))).toEqual([
      "cancel:only:lost-window",
      "cancel:only:lost-window",
      "cancel:only:resize",
      "cancel:only:lost-window",
      "cancel:only:contextmenu",
    ]);
  });

  it("runs one drag for the whole app: a press in another view ends the gesture before it", () => {
    act(() =>
      root.render(
        inDrags(
          createElement(
            Fragment,
            null,
            createElement(Probe, { id: "first", label: "first" }),
            createElement(Probe, { id: "second", label: "second" }),
          ),
        ),
      ),
    );
    startGesture("first");
    act(() => void source("second").dispatchEvent(pointerEvent("pointerdown")));
    expect(events).toEqual(["start:first", "cancel:first:replaced"]);
    // The new press is its own: its release, no gesture, clicks.
    act(() => {
      window.dispatchEvent(pointerEvent("pointerup"));
      source("second").dispatchEvent(new MouseEvent("click", { bubbles: true }));
    });
    expect(clicks).toBe(1);
  });

  it("ends the gesture when told from outside, and does nothing with none", () => {
    render("only");
    act(() => drags.cancel("deck"));
    expect(events).toEqual([]);
    startGesture();
    act(() => drags.cancel("deck"));
    expect(events).toEqual(["start:only", "cancel:only:deck"]);
    // Ended for good: nothing hears the pointer's release or Escape now.
    act(() => void window.dispatchEvent(pointerEvent("pointerup")));
    escape();
    expect(events).toEqual(["start:only", "cancel:only:deck"]);
    expect(heard).toBe(1);
  });

  it("tells the session it runs and the tiles it holds, and nothing with none", () => {
    expect(drags.current()).toBeNull();
    const end = drags.start(pointerEvent("pointerdown"), { source: "tile", tiles: ["pane-1"] });
    expect(drags.current()).toEqual({ tiles: ["pane-1"] });
    end?.();
    expect(drags.current()).toBeNull();

    render("only");
    startGesture();
    expect(drags.current()).toEqual({ tiles: [] });
    act(() => drags.cancel("deck"));
    expect(drags.current()).toBeNull();
  });

  it("takes only a primary pointer's left button; a press it refuses leaves the session before it", () => {
    const end = drags.start(pointerEvent("pointerdown"), { source: "tile", tiles: ["pane-1"] });
    expect(drags.start(pointerEvent("pointerdown", { button: 2 }), { source: "right" })).toBeNull();
    const finger = pointerEvent("pointerdown", { isPrimary: false, pointerId: 2 });
    expect(drags.start(finger, { source: "second finger" })).toBeNull();
    expect(drags.current()).toEqual({ tiles: ["pane-1"] });
    end?.();
    expect(drags.current()).toBeNull();
  });

  it("lets a starter end only its own session", () => {
    const first = drags.start(pointerEvent("pointerdown"), { source: "first", tiles: ["pane-1"] });
    const second = drags.start(pointerEvent("pointerdown"), { source: "second", tiles: ["pane-2"] });
    first?.();
    expect(drags.current()).toEqual({ tiles: ["pane-2"] });
    second?.();
    expect(drags.current()).toBeNull();
  });

  it("follows only its own pointer: another's moves and release leave the gesture as it was", () => {
    render("only");
    startGesture();
    act(() => {
      window.dispatchEvent(pointerEvent("pointermove", { pointerId: 2, buttons: 1 }));
      window.dispatchEvent(pointerEvent("pointerup", { pointerId: 2 }));
    });
    expect(events).toEqual(["start:only"]);
    act(() => void window.dispatchEvent(pointerEvent("pointerup")));
    expect(events).toEqual(["start:only", "drop:only"]);
  });

  it("still ends a view's own gesture when it goes after a press the manager refused", () => {
    render("only");
    startGesture();
    act(() => void source().dispatchEvent(pointerEvent("pointerdown", { button: 2 })));
    expect(events).toEqual(["start:only"]);
    act(() => root.render(inDrags(null)));
    expect(drags.current()).toBeNull();
  });

  it("ends a view's gesture quietly when the view goes, and stops listening", () => {
    render("only");
    startGesture();
    act(() => root.render(inDrags(null)));
    expect(events).toEqual(["start:only"]);
    const typed = escape();
    expect(heard).toBe(1);
    expect(typed.defaultPrevented).toBe(false);
  });

  it("gives a press whose gesture Escape cancelled no click on its release", () => {
    render("only");
    startGesture();
    escape();
    release();
    expect(clicks).toBe(0);
  });

  it("gives a press no click on its release whatever cancelled its gesture", () => {
    render("only");
    const cancels: [string, () => void][] = [
      ["blur", () => window.dispatchEvent(new FocusEvent("blur"))],
      ["resize", () => window.dispatchEvent(new UIEvent("resize"))],
      ["deck", () => drags.cancel("deck")],
    ];
    for (const [, cancel] of cancels) {
      startGesture();
      act(cancel);
      release();
    }
    expect(events.filter((e) => e.startsWith("cancel:"))).toEqual([
      "cancel:only:lost-window",
      "cancel:only:resize",
      "cancel:only:deck",
    ]);
    expect(clicks).toBe(0);
  });

  it("keeps a started gesture's pointer from the page — the terminal under it hears no move, no leave, no release — and leaves a press short of a gesture its own", () => {
    const pointed: string[] = [];
    for (const type of ["pointermove", "pointerleave", "pointerup"]) field.addEventListener(type, () => pointed.push(type));
    render("only");
    act(() => {
      source().dispatchEvent(pointerEvent("pointerdown"));
      field.dispatchEvent(pointerEvent("pointermove", { buttons: 1, clientX: 4 }));
      field.dispatchEvent(pointerEvent("pointerleave", { buttons: 1, clientX: 4 }));
    });
    expect(pointed).toEqual(["pointermove", "pointerleave"]);
    act(() => vi.advanceTimersByTime(300));
    act(() => {
      field.dispatchEvent(pointerEvent("pointermove", { buttons: 1, clientX: 40 }));
      field.dispatchEvent(pointerEvent("pointerleave", { buttons: 1, clientX: 40 }));
      field.dispatchEvent(pointerEvent("pointerup", { clientX: 40 }));
    });
    expect(events).toEqual(["start:only", "move:only", "drop:only"]);
    expect(pointed).toEqual(["pointermove", "pointerleave"]);
    // The gesture over, the pointer is the page's again.
    act(() => {
      field.dispatchEvent(pointerEvent("pointermove", { clientX: 50 }));
      field.dispatchEvent(pointerEvent("pointerleave", { clientX: 50 }));
    });
    expect(pointed).toEqual(["pointermove", "pointerleave", "pointermove", "pointerleave"]);
  });

  it("keeps the rest of a cancelled gesture's press from the page: its moves, leaves and release reach nothing", () => {
    const pointed: string[] = [];
    for (const type of ["pointermove", "pointerup"]) field.addEventListener(type, () => pointed.push(type));
    field.addEventListener("pointerleave", () => pointed.push("pointerleave"));
    render("only");
    startGesture();
    escape();
    act(() => {
      field.dispatchEvent(pointerEvent("pointermove", { buttons: 1, clientX: 40 }));
      field.dispatchEvent(pointerEvent("pointerleave", { buttons: 1, clientX: 40 }));
      field.dispatchEvent(pointerEvent("pointerup", { clientX: 40 }));
    });
    expect(pointed).toEqual([]);
    // The press is over at its release: what the pointer does next is the
    // page's again, held or not.
    act(() => void field.dispatchEvent(pointerEvent("pointermove", { buttons: 1, clientX: 50 })));
    expect(pointed).toEqual(["pointermove"]);
  });

  it("hands the pointer back once a cancelled gesture's press was let go out of sight", () => {
    const pointed: string[] = [];
    field.addEventListener("pointermove", () => pointed.push("pointermove"));
    render("only");
    startGesture();
    act(() => void window.dispatchEvent(new FocusEvent("blur")));
    // Back over the page with the button up: let go elsewhere.
    act(() => {
      field.dispatchEvent(pointerEvent("pointermove", { clientX: 40 }));
      field.dispatchEvent(pointerEvent("pointermove", { buttons: 1, clientX: 50 }));
    });
    expect(pointed).toEqual(["pointermove", "pointermove"]);
  });

  it("still clicks a press that Escape ended before it became a gesture", () => {
    render("only");
    act(() => {
      source().dispatchEvent(pointerEvent("pointerdown"));
      vi.advanceTimersByTime(100);
    });
    escape();
    release();
    expect(clicks).toBe(1);
  });

  it("clicks the next press as its own when a cancelled gesture was released out of sight", () => {
    render("only");
    startGesture();
    act(() => void window.dispatchEvent(new FocusEvent("blur")));
    act(() => void source().dispatchEvent(pointerEvent("pointerdown")));
    release();
    expect(clicks).toBe(1);
  });

  it("refuses a view outside the manager's provider", () => {
    const Lonely = () => {
      useDragManager();
      return null;
    };
    const quiet = vi.spyOn(console, "error").mockImplementation(() => {});
    try {
      expect(() => act(() => root.render(createElement(Lonely)))).toThrow("DragManagerProvider is missing");
    } finally {
      quiet.mockRestore();
    }
  });
});

describe("placeDragLabel", () => {
  it("writes a drag's label beside the pointer, 12 px right and 12 px down of it — never under it", () => {
    const label = document.createElement("div");
    placeDragLabel(label, { x: 100, y: 40 });
    expect(label.style.transform).toBe("translate(112px, 52px)");
    placeDragLabel(label, { x: 0, y: 0 });
    expect(label.style.transform).toBe("translate(12px, 12px)");
  });
});

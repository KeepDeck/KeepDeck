// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  FloatingListbox,
  FloatingPanel,
  anchorOutOfView,
  calculateFloatingListboxPlacement,
  FLOATING_LISTBOX_CONTENT_MAX,
  type FloatingListboxAnchorRect,
} from "./FloatingListbox";
import { present } from "@keepdeck/plugin-api/testing";

const rect = (
  overrides: Partial<FloatingListboxAnchorRect> = {},
): FloatingListboxAnchorRect => ({
  top: 40,
  right: 208,
  bottom: 72,
  left: 8,
  width: 200,
  ...overrides,
});

describe("anchorOutOfView", () => {
  const box = { top: 100, bottom: 400, left: 0, right: 300 };
  it("says an anchor scrolled wholly past a clipping box is out of view — on any side", () => {
    expect(anchorOutOfView(rect({ top: 60, bottom: 100 }), [box])).toBe(true);
    expect(anchorOutOfView(rect({ top: 400, bottom: 432 }), [box])).toBe(true);
    expect(anchorOutOfView(rect({ left: 300, right: 500 }), [box])).toBe(true);
  });

  it("keeps an anchor in view while any part of it shows, or with nothing clipping it", () => {
    expect(anchorOutOfView(rect({ top: 90, bottom: 110 }), [box])).toBe(false);
    expect(anchorOutOfView(rect({ top: 150, bottom: 180 }), [box])).toBe(false);
    expect(anchorOutOfView(rect(), [])).toBe(false);
  });
});

describe("calculateFloatingListboxPlacement", () => {
  it("places a fitting list below with the anchor width and a 4px gap", () => {
    expect(
      calculateFloatingListboxPlacement({
        anchorRect: rect(),
        listHeight: 100,
        viewportWidth: 600,
        viewportHeight: 500,
      }),
    ).toEqual({
      side: "below",
      top: 76,
      left: 8,
      width: 200,
      maxHeight: 240,
    });
  });

  it("widens past a small anchor when the content asks for it", () => {
    // The bug this fixes: a `+` button opening a menu clipped every label to
    // the button's own few pixels, so "Agent" read as "Ag".
    expect(
      calculateFloatingListboxPlacement({
        anchorRect: rect({ width: 28 }),
        listHeight: 60,
        contentWidth: 160,
        viewportWidth: 600,
        viewportHeight: 500,
      }).width,
    ).toBe(160);
  });

  it("never narrows below the anchor to please the content", () => {
    // A field-shaped anchor still stands in for its list: matching it is the
    // point, and a short option must not shrink the popup under the control.
    expect(
      calculateFloatingListboxPlacement({
        anchorRect: rect(),
        listHeight: 60,
        contentWidth: 40,
        viewportWidth: 600,
        viewportHeight: 500,
      }).width,
    ).toBe(200);
  });

  it("refuses a content width the viewport cannot hold", () => {
    expect(
      calculateFloatingListboxPlacement({
        anchorRect: rect({ width: 28 }),
        listHeight: 60,
        contentWidth: 5000,
        viewportWidth: 300,
        viewportHeight: 500,
      }).width,
    ).toBe(284);
  });

  it("grows with its content only so far — a long option wraps past it — while a wider anchor still sets the width", () => {
    const width = (anchor: number, content: number) =>
      calculateFloatingListboxPlacement({
        anchorRect: rect({ width: anchor }),
        listHeight: 60,
        contentWidth: content,
        viewportWidth: 1600,
        viewportHeight: 500,
      }).width;
    expect(width(28, 900)).toBe(FLOATING_LISTBOX_CONTENT_MAX);
    expect(width(500, 900)).toBe(500);
  });

  it("keeps the list inside the horizontal viewport margin", () => {
    expect(
      calculateFloatingListboxPlacement({
        anchorRect: rect({ left: 450, right: 550, width: 100 }),
        listHeight: 100,
        viewportWidth: 500,
        viewportHeight: 500,
      }).left,
    ).toBe(392);
  });

  it("keeps to the anchor's trailing edge when it is told to, and still inside the viewport", () => {
    const left = (right: number, contentWidth: number) =>
      calculateFloatingListboxPlacement({
        anchorRect: rect({ left: right - 100, right, width: 100 }),
        listHeight: 100,
        contentWidth,
        viewportWidth: 500,
        viewportHeight: 500,
        align: "end",
      }).left;
    expect(left(450, 250)).toBe(200);
    expect(left(120, 250), "no room to the left").toBe(8);
  });

  it("flips above when the list does not fit below and above has more room", () => {
    expect(
      calculateFloatingListboxPlacement({
        anchorRect: rect({ top: 300, bottom: 332 }),
        listHeight: 200,
        viewportWidth: 600,
        viewportHeight: 400,
      }),
    ).toEqual({
      side: "above",
      top: 96,
      left: 8,
      width: 200,
      maxHeight: 240,
    });
  });

  it("caps and scrolls the list within the larger side when neither side fits", () => {
    expect(
      calculateFloatingListboxPlacement({
        anchorRect: rect({ top: 150, bottom: 182 }),
        listHeight: 500,
        viewportWidth: 600,
        viewportHeight: 300,
      }),
    ).toEqual({
      side: "above",
      top: 8,
      left: 8,
      width: 200,
      maxHeight: 138,
    });
  });

  it("uses actual content height when deciding whether below is sufficient", () => {
    expect(
      calculateFloatingListboxPlacement({
        anchorRect: rect({ top: 130, bottom: 162 }),
        listHeight: 40,
        viewportWidth: 600,
        viewportHeight: 220,
      }).side,
    ).toBe("below");
  });
});

describe("FloatingListbox", () => {
  let host: HTMLElement;
  let anchor: HTMLElement;
  let root: Root | null;
  let anchorRect: FloatingListboxAnchorRect;
  let resizeCallback: ResizeObserverCallback = () => {};
  let observe: ReturnType<typeof vi.fn>;
  let disconnect: ReturnType<typeof vi.fn>;

  const mount = (
    listRef?: (node: HTMLUListElement | null) => void | (() => void),
    { contentHeight = 180, maxHeight }: { contentHeight?: number; maxHeight?: number } = {},
  ) => {
    const setListRef = (node: HTMLUListElement | null) => {
      if (node) {
        Object.defineProperty(node, "scrollHeight", {
          configurable: true,
          value: contentHeight,
        });
      }
      return listRef?.(node);
    };
    act(() => {
      present(root, "the root element").render(
        createElement(
          FloatingListbox,
          {
            anchorRef: { current: anchor },
            listRef: setListRef,
            id: "branches",
            "aria-label": "Branches",
            maxHeight,
          },
          createElement("li", null, "main"),
        ),
      );
    });
  };

  beforeEach(() => {
    document.body.innerHTML = "";
    Object.defineProperties(document.documentElement, {
      clientWidth: { configurable: true, value: 500 },
      clientHeight: { configurable: true, value: 500 },
    });

    host = document.body.appendChild(document.createElement("div"));
    anchor = document.body.appendChild(document.createElement("button"));
    anchorRect = rect({ top: 100, bottom: 132, left: 40, right: 220, width: 180 });
    anchor.getBoundingClientRect = () =>
      ({
        ...anchorRect,
        x: anchorRect.left,
        y: anchorRect.top,
        height: anchorRect.bottom - anchorRect.top,
        toJSON: () => ({}),
      }) as DOMRect;

    observe = vi.fn();
    disconnect = vi.fn();
    class ResizeObserverMock {
      constructor(callback: ResizeObserverCallback) {
        resizeCallback = callback;
      }
      observe = observe;
      unobserve = vi.fn();
      disconnect = disconnect;
    }
    vi.stubGlobal("ResizeObserver", ResizeObserverMock);
    root = createRoot(host);
  });

  afterEach(() => {
    if (root) act(() => present(root, "the root element").unmount());
    root = null;
    vi.unstubAllGlobals();
    Reflect.deleteProperty(document.documentElement, "clientWidth");
    Reflect.deleteProperty(document.documentElement, "clientHeight");
  });

  it("portals a semantic list layer to body and exposes its list ref", () => {
    let exposed: HTMLUListElement | null = null;
    mount((node) => {
      exposed = node;
    });

    const list = present(document.querySelector<HTMLUListElement>("#branches"), "the #branches element");
    expect(exposed).toBe(list);
    expect(list.getAttribute("role")).toBe("listbox");
    expect(list.getAttribute("aria-label")).toBe("Branches");
    expect(list.classList.contains("dropdown__menu--floating")).toBe(true);
    expect(host.contains(list)).toBe(false);
    expect(list.parentElement?.className).toBe("dropdown__layer");
    expect(list.parentElement?.parentElement).toBe(document.body);
    expect(list.parentElement?.style.zIndex).toBe("90");
    expect(list.style.top).toBe("136px");
    expect(list.style.left).toBe("40px");
    expect(list.style.width).toBe("180px");
  });

  it("says so when its anchor scrolls out of the box that shows it, and only then", () => {
    const scroller = document.body.appendChild(document.createElement("div"));
    scroller.style.overflowY = "auto";
    scroller.appendChild(anchor);
    scroller.getBoundingClientRect = () => ({ top: 80, bottom: 300, left: 0, right: 400, width: 400, height: 220, x: 0, y: 80, toJSON: () => ({}) }) as DOMRect;
    const hidden = vi.fn();
    act(() => {
      present(root, "the root element").render(createElement(FloatingListbox, { anchorRef: { current: anchor }, onAnchorHidden: hidden }, createElement("li", null, "main")));
    });
    expect(hidden).not.toHaveBeenCalled();
    // Scrolled up past the box's top edge.
    anchorRect = rect({ top: 40, bottom: 72, left: 40, right: 220, width: 180 });
    act(() => void scroller.dispatchEvent(new Event("scroll")));
    expect(hidden).toHaveBeenCalledTimes(1);
  });

  it("draws a panel as a dialog of its own, bounded by the viewport alone", () => {
    act(() => {
      present(root, "the root element").render(
        createElement(FloatingPanel, { anchorRef: { current: anchor }, id: "days", "aria-label": "Pick days" }, createElement("p", null, "December")),
      );
    });
    const panel = present(document.querySelector<HTMLElement>("#days"), "the panel");
    expect([panel.tagName, panel.getAttribute("role"), panel.getAttribute("aria-label")]).toEqual(["DIV", "dialog", "Pick days"]);
    expect(panel.parentElement?.className).toBe("dropdown__layer");
    expect(panel.style.maxHeight).toBe("356px");
  });

  it("keeps a menu inside its existing overlay stacking context", () => {
    const overlay = document.body.appendChild(document.createElement("div"));
    overlay.className = "modal-overlay";
    overlay.appendChild(anchor);
    mount();

    const layer = present(document.querySelector<HTMLElement>(".dropdown__layer"), "the .dropdown__layer element");
    expect(layer.parentElement).toBe(overlay);
    expect(layer.style.zIndex).toBe("1");
  });

  it("honors a React 19 callback ref's cleanup", () => {
    const cleanup = vi.fn();
    const externalRef = vi.fn((node: HTMLUListElement | null) =>
      node ? cleanup : undefined,
    );
    mount(externalRef);

    act(() => present(root, "the root element").unmount());
    root = null;
    expect(cleanup).toHaveBeenCalledOnce();
    expect(externalRef).toHaveBeenCalledTimes(1);
  });

  it("scrolls a list taller than the shared cap under it, and draws one with a cap of its own to that cap and the viewport", () => {
    mount(undefined, { contentHeight: 400 });
    const list = () => present(document.querySelector<HTMLUListElement>("#branches"), "the #branches element");
    expect(list().style.maxHeight).toBe("240px");

    act(() => present(root, "the root element").unmount());
    root = createRoot(host);
    mount(undefined, { contentHeight: 400, maxHeight: Infinity });
    // Below the anchor: 500 less the 8px margin, the anchor's 132 and the
    // 4px gap.
    expect(list().style.maxHeight).toBe("356px");
  });

  it("repositions on captured ancestor scroll and window resize", () => {
    mount();
    const list = present(document.querySelector<HTMLUListElement>("#branches"), "the #branches element");

    anchorRect = rect({
      top: 300,
      bottom: 332,
      left: 40,
      right: 220,
      width: 180,
    });
    act(() => anchor.dispatchEvent(new Event("scroll")));
    expect(list.style.top).toBe("116px");

    anchorRect = rect({
      top: 100,
      bottom: 132,
      left: 400,
      right: 580,
      width: 180,
    });
    act(() => window.dispatchEvent(new Event("resize")));
    expect(list.style.left).toBe("312px");
  });

  it("observes both elements, recomputes their geometry, and disconnects", () => {
    mount();
    const list = present(document.querySelector<HTMLUListElement>("#branches"), "the #branches element");
    expect(observe).toHaveBeenCalledWith(anchor);
    expect(observe).toHaveBeenCalledWith(list);

    anchorRect = rect({
      top: 200,
      bottom: 232,
      left: 70,
      right: 250,
      width: 180,
    });
    act(() =>
      resizeCallback([], {
        observe: () => {},
        unobserve: () => {},
        disconnect: () => {},
      }),
    );
    expect(list.style.top).toBe("236px");
    expect(list.style.left).toBe("70px");

    act(() => present(root, "the root element").unmount());
    root = null;
    expect(disconnect).toHaveBeenCalledOnce();
  });
});

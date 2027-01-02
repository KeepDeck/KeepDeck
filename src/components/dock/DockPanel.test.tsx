// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { DROP_BLOCKER_ATTR } from "@keepdeck/ui-kit/dropBlocker";
import { VirtualList } from "@keepdeck/ui-kit/VirtualList";
import { pinListViewport } from "@keepdeck/ui-kit/virtualGeometry.test-support";
import { present } from "@keepdeck/plugin-api/testing";
import type { DockWindow } from "../../app/useDockWindow";
import { DockPanel, type DockTabItem } from "./DockPanel";

const tab = (id: string, label: string): DockTabItem => ({
  id,
  label,
  element: createElement("div", { "data-body": id }, label),
});

const TABS = [tab("p:one", "One"), tab("p:two", "Two"), tab("p:three", "Three")];

describe("DockPanel (controlled tab)", () => {
  let host: HTMLElement;
  let root: Root;

  beforeEach(() => {
    document.body.innerHTML = "";
    host = document.body.appendChild(document.createElement("div"));
    root = createRoot(host);
  });
  afterEach(() => act(() => root.unmount()));

  const render = (props: Pick<Parameters<typeof DockPanel>[0], "tabs" | "activeTab" | "onSelectTab" | "popup">) =>
    act(() => root.render(createElement(DockPanel, {
      visible: true, pinned: false, expanded: false,
      onPin: vi.fn(), onExpand: vi.fn(), onClose: vi.fn(), onEditing: vi.fn(),
      ...props,
    })));

  const activeLabel = () =>
    host.querySelector(".dock__tab--active")?.textContent ?? null;
  const tabButtons = () =>
    Array.from(host.querySelectorAll<HTMLButtonElement>('button[role="tab"]'));

  it("marks the caller's picked tab selected", () => {
    render({ tabs: TABS, activeTab: "p:two", onSelectTab: () => {} });
    expect(activeLabel()).toBe("Two");
    const selected = host.querySelectorAll('[aria-selected="true"]');
    expect(selected).toHaveLength(1);
  });

  it("calls onSelectTab with the clicked tab's id", () => {
    const onSelectTab = vi.fn();
    render({ tabs: TABS, activeTab: "p:one", onSelectTab });
    act(() => tabButtons()[2].click());
    expect(onSelectTab).toHaveBeenCalledWith("p:three");
  });

  it("never substitutes a tab for an absent selection", () => {
    render({ tabs: TABS, activeTab: "p:gone", onSelectTab: () => {} });
    expect(activeLabel()).toBeNull();
    expect(host.querySelector(".dock__body:not([hidden])")).toBeNull();
  });

  it("keeps every tab body mounted, hiding the inactive ones", () => {
    render({ tabs: TABS, activeTab: "p:two", onSelectTab: () => {} });
    const bodies = host.querySelectorAll<HTMLElement>(".dock__body");
    expect(bodies).toHaveLength(3);
    const shown = Array.from(bodies).filter((b) => !b.hidden);
    expect(shown).toHaveLength(1);
    expect(shown[0].querySelector("[data-body]")?.getAttribute("data-body")).toBe(
      "p:two",
    );
  });

  it("lays its floor first in the panel, under the tabs and the bodies, hidden from assistive tech", () => {
    render({ tabs: TABS, activeTab: "p:one", onSelectTab: () => {} });
    const floor = host.querySelector(".dock")?.firstElementChild;
    expect(floor?.className).toBe("dock__floor");
    expect(floor?.getAttribute("aria-hidden")).toBe("true");
    expect(floor?.childElementCount).toBe(0);
  });

  it("blocks file drops from reaching the pane under the dock", () => {
    render({ tabs: TABS, activeTab: "p:one", onSelectTab: () => {} });
    expect(host.querySelector(`.dock[${DROP_BLOCKER_ATTR}]`)).not.toBeNull();
  });

  // A list mounted straight into the window is drawn before its tab is put
  // there; both ways over, its sizes must be watched where it now stands.
  it("has a tab's windowed list watched from the window the tab is in, and from no other", () => {
    const frame = document.body.appendChild(document.createElement("iframe"));
    const here = present(document.defaultView, "this window");
    const there = present(frame.contentDocument?.defaultView, "the other window");
    /** What the observers made in `view` are watching now. */
    const watched = (view: typeof here) => {
      const observers: Set<Element>[] = [];
      view.ResizeObserver = class implements ResizeObserver {
        private targets = new Set<Element>();
        constructor() {
          observers.push(this.targets);
        }
        observe(target: Element): void {
          this.targets.add(target);
        }
        unobserve(target: Element): void {
          this.targets.delete(target);
        }
        disconnect(): void {
          this.targets.clear();
        }
      };
      return () => new Set(observers.flatMap((targets) => [...targets]));
    };
    const original = here.ResizeObserver;
    const [panel, popped] = [watched(here), watched(there)];
    const restore = pinListViewport("list", 400, 300, 20);
    const list: DockTabItem = {
      id: "p:list",
      label: "List",
      detachable: true,
      element: createElement(VirtualList<string>, {
        items: ["a", "b", "c"],
        itemKey: (item) => item,
        estimate: () => 20,
        render: (item) => createElement("span", null, item),
        className: "list",
      }),
    };
    const body = there.document.body.appendChild(there.document.createElement("div"));
    const bar = there.document.body.appendChild(there.document.createElement("div"));
    const popup: DockWindow = {
      target: { id: "dock-1", workspace: "w", tab: list.id, bar, body }, pending: null, open: null, retryClose: false,
      abandon() {}, close() {}, returnToPanel() {}, route() {}, requestPreview() {},
    };
    const show = (window?: DockWindow) =>
      render({ tabs: [list], activeTab: list.id, onSelectTab: () => {}, popup: window });
    const drawn = (holder: HTMLElement) => {
      const node = present(holder.querySelector(".list"), "the list");
      const rows = node.querySelectorAll("[data-index]");
      expect(rows).toHaveLength(3);
      return new Set([node, ...rows]);
    };
    try {
      show(popup);
      expect(popped()).toEqual(drawn(body));
      expect(panel().size).toBe(0);

      // The native window is closed before the tab comes back, and WebKit
      // runs no listener on a closed window's document.
      there.document.dispatchEvent = () => true;
      show();
      expect(panel()).toEqual(drawn(host));
      expect(popped().size).toBe(0);

      show(popup);
      expect(popped()).toEqual(drawn(body));
      expect(panel().size).toBe(0);
    } finally {
      restore();
      here.ResizeObserver = original;
    }
  });

  it("shows the alert badge exactly on tabs that carry one", () => {
    render({
      tabs: [TABS[0], { ...TABS[1], alert: true }],
      activeTab: "p:one",
      onSelectTab: () => {},
    });
    const badges = tabButtons().map((b) => b.querySelector(".dock__tab-alert"));
    expect(badges[0]).toBeNull();
    expect(badges[1]).not.toBeNull();
    expect(badges[1]?.getAttribute("aria-label")).toBe("Two has a problem");
  });
});

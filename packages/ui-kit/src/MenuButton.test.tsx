// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, onTestFinished, vi } from "vitest";
import { MenuButton, type MenuButtonProps } from "./MenuButton";
import { present } from "@keepdeck/plugin-api/testing";

describe("MenuButton", () => {
  let root: Root;
  let host: HTMLElement;

  beforeEach(() => {
    document.body.innerHTML = "";
    host = document.body.appendChild(document.createElement("div"));
    root = createRoot(host);
  });
  afterEach(() => act(() => root.unmount()));

  const render = (props: Partial<MenuButtonProps> = {}) =>
    act(() =>
      root.render(
        createElement(MenuButton, {
          actions: [],
          ariaLabel: "Create",
          ...props,
        }),
      ),
    );

  const trigger = () => present(host.querySelector("button"), "the button element");
  // The list is portaled out of the local DOM, so it is found on the document.
  const menu = () => document.querySelector('[role="menu"]');
  const items = () =>
    Array.from(document.querySelectorAll<HTMLButtonElement>('[role="menuitem"]'));

  const ACTIONS = (calls: string[]) => [
    { id: "agent", label: "Agent", onSelect: () => calls.push("agent") },
    { id: "team", label: "Team", onSelect: () => calls.push("team") },
  ];

  /** A key pressed where the focus is. */
  const press = (key: string, more: KeyboardEventInit = {}) => {
    const event = new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, ...more });
    act(() => void present(document.activeElement, "the focus").dispatchEvent(event));
    return event;
  };
  /** The keys that reach the page around the menu, as they come. */
  const heardByThePage = () => {
    const heard: string[] = [];
    const hear = (event: KeyboardEvent) => void heard.push(event.key);
    window.addEventListener("keydown", hear);
    onTestFinished(() => window.removeEventListener("keydown", hear));
    return heard;
  };

  it("shows its three dots, and is named for what it opens", () => {
    render({ actions: ACTIONS([]) });
    expect([trigger().textContent, trigger().getAttribute("aria-label")]).toEqual(["⋯", "Create"]);
    // Or the count of what did not fit.
    render({ actions: ACTIONS([]), children: "+2" });
    expect([trigger().textContent, trigger().getAttribute("aria-label")]).toEqual(["+2", "Create"]);
  });

  it("keeps its menu closed, and says so", () => {
    render({ actions: ACTIONS([]) });
    expect(menu()).toBeNull();
    expect(trigger().getAttribute("aria-haspopup")).toBe("menu");
    expect(trigger().getAttribute("aria-expanded")).toBe("false");
  });

  it("opens a menu of actions, not a listbox of states", () => {
    // The distinction is the reason this exists beside Dropdown: nothing in
    // here is selected, so nothing may report itself as an option.
    render({ actions: ACTIONS([]) });
    act(() => trigger().click());
    expect(menu()).not.toBeNull();
    expect(items().map((i) => i.textContent)).toEqual(["Agent", "Team"]);
    expect(document.querySelectorAll('[role="option"]')).toHaveLength(0);
    expect(trigger().getAttribute("aria-expanded")).toBe("true");
  });

  it("runs the picked action and closes behind it", () => {
    const calls: string[] = [];
    render({ actions: ACTIONS(calls) });
    act(() => trigger().click());
    act(() => items()[1].click());
    expect(calls).toEqual(["team"]);
    expect(menu()).toBeNull();
  });

  it("never claims a menu it has no items for", () => {
    // An empty set would leave `aria-expanded` promising a layer that is not
    // rendered, and a pointer a dead surface to hit.
    render({ actions: [] });
    act(() => trigger().click());
    expect(menu()).toBeNull();
    expect(trigger().getAttribute("aria-expanded")).toBe("false");
  });

  it("draws the reason an item is refused", () => {
    // The failure this exists for: the reason travelled in a native `title`,
    // which this platform draws nowhere — so the rule that refused the item
    // was readable to no one it applied to.
    render({
      actions: [
        {
          id: "agent",
          label: "Agent",
          onSelect: () => {},
          disabled: true,
          refusal: "Max 16 agents",
        },
      ],
    });
    act(() => trigger().click());
    expect(
      document.querySelector(".kd-menu__refusal")?.textContent,
    ).toBe("Max 16 agents");
  });

  it("keeps a refused item reachable, and inert", () => {
    // Reachable because the reason is ON it: a native `disabled` button takes
    // no pointer, no hover and no focus, so its explanation cannot be read by
    // the person it is for. Inert because it is still refused — the press
    // neither runs the action nor closes the menu out from under the reason.
    const calls: string[] = [];
    render({
      actions: [
        {
          id: "agent",
          label: "Agent",
          onSelect: () => calls.push("agent"),
          disabled: true,
          refusal: "Max 16 agents",
        },
      ],
    });
    act(() => trigger().click());
    const item = items()[0];
    expect(item.getAttribute("aria-disabled")).toBe("true");
    expect(item.hasAttribute("disabled")).toBe(false);
    act(() => item.click());
    expect(calls).toEqual([]);
    expect(menu()).not.toBeNull();
  });

  it("says nothing extra about an item that is not refused", () => {
    // Only refusals get a second line. An enabled item explaining itself is a
    // different feature, and the two would look identical.
    render({
      actions: [
        {
          id: "agent",
          label: "Agent",
          onSelect: () => {},
          refusal: "never shown while it is allowed",
        },
      ],
    });
    act(() => trigger().click());
    expect(document.querySelector(".kd-menu__refusal")).toBeNull();
  });

  it("hands focus back to the trigger after a pick", () => {
    // The picked item is unmounted with the menu. Without this, focus falls to
    // <body> and the next Tab restarts at the top of the page.
    render({ actions: ACTIONS([]) });
    act(() => trigger().click());
    act(() => items()[0].focus());
    act(() => items()[0].click());
    expect(document.activeElement).toBe(trigger());
  });

  it("hands focus back to the trigger after Escape", () => {
    render({ actions: ACTIONS([]) });
    act(() => trigger().click());
    act(() => items()[1].focus());
    act(() => {
      items()[1].dispatchEvent(
        new KeyboardEvent("keydown", { key: "Escape", bubbles: true }),
      );
    });
    expect(document.activeElement).toBe(trigger());
  });

  it("lets the pointer keep what it pressed", () => {
    // Pointer-away is the one close that does NOT restore: the browser is
    // already focusing what was pressed, and the menu does not get the last
    // word over the thing the user reached for.
    render({ actions: ACTIONS([]) });
    act(() => trigger().click());
    const outside = document.body.appendChild(document.createElement("button"));
    act(() => {
      outside.dispatchEvent(new MouseEvent("pointerdown", { bubbles: true }));
      outside.focus();
    });
    expect(document.activeElement).toBe(outside);
  });

  it("lets go when the pointer presses something else", () => {
    // Shared with Dropdown through `useAwayClose`, and asserted on both sides:
    // the point of one implementation is that neither consumer drifts, which
    // only a test per consumer can show.
    render({ actions: ACTIONS([]) });
    act(() => trigger().click());
    const outside = document.body.appendChild(document.createElement("button"));
    act(() => {
      outside.dispatchEvent(new MouseEvent("pointerdown", { bubbles: true }));
    });
    expect(menu()).toBeNull();
  });

  it("in a modal shell, runs what is pressed even when the press hands focus up to the shell", () => {
    // As Dropdown's: WebKit hands a pressed item's focus to the overlay.
    act(() => root.unmount());
    const shell = document.body.appendChild(document.createElement("div"));
    shell.className = "modal-overlay";
    shell.tabIndex = -1;
    host = shell.appendChild(document.createElement("div"));
    root = createRoot(host);
    const calls: string[] = [];
    render({ actions: ACTIONS(calls) });
    act(() => trigger().click());
    const team = items()[1];
    act(() => {
      team.dispatchEvent(new MouseEvent("pointerdown", { bubbles: true }));
      shell.dispatchEvent(new FocusEvent("focusin", { bubbles: true }));
    });
    expect(menu()).not.toBeNull();
    act(() => team.click());
    expect(calls).toEqual(["team"]);
    expect(menu()).toBeNull();
    act(() => trigger().click());
    act(() => void shell.dispatchEvent(new MouseEvent("pointerdown", { bubbles: true })));
    expect(menu()).toBeNull();
  });

  it("lets go when the keyboard leaves it", () => {
    render({ actions: ACTIONS([]) });
    act(() => trigger().click());
    const outside = document.body.appendChild(document.createElement("button"));
    act(() => {
      outside.dispatchEvent(new FocusEvent("focusin", { bubbles: true }));
    });
    expect(menu()).toBeNull();
  });

  it("closes on Escape from inside, and leaves outside Escape alone", () => {
    const onOuterEscape = vi.fn();
    document.addEventListener("keydown", onOuterEscape);
    try {
      render({ actions: ACTIONS([]) });
      act(() => trigger().click());
      act(() => {
        trigger().dispatchEvent(
          new KeyboardEvent("keydown", { key: "Escape", bubbles: true }),
        );
      });
      expect(menu()).toBeNull();
      // Stopped at the menu — a modal layer above keeps its own Escape.
      expect(onOuterEscape).not.toHaveBeenCalled();
    } finally {
      document.removeEventListener("keydown", onOuterEscape);
    }
  });

  it("draws its whole menu, bounded by the viewport alone — not scrolled under a listbox's cap", () => {
    // A menu taller than 240px — a team's, with a refusal under each act.
    Object.defineProperty(document.documentElement, "clientHeight", { configurable: true, value: 800 });
    Object.defineProperty(HTMLUListElement.prototype, "scrollHeight", { configurable: true, get: () => 400 });
    try {
      render({ actions: ACTIONS([]) });
      act(() => trigger().click());
      // Below the trigger, drawn at the top: 800 less the 8px margin and the
      // 4px gap.
      expect(present(document.querySelector<HTMLElement>('[role="menu"]'), "the menu").style.maxHeight).toBe("788px");
    } finally {
      Reflect.deleteProperty(document.documentElement, "clientHeight");
      Reflect.deleteProperty(HTMLUListElement.prototype, "scrollHeight");
    }
  });

  it("is walked by the keyboard: opened on its first item, arrows step and wrap, Home and End go to the ends", () => {
    const calls: string[] = [];
    render({ actions: ACTIONS(calls) });
    act(() => trigger().click());
    expect(document.activeElement).toBe(items()[0]);
    press("ArrowDown");
    expect(document.activeElement).toBe(items()[1]);
    press("End");
    expect(document.activeElement).toBe(items()[items().length - 1]);
    press("ArrowDown");
    expect(document.activeElement).toBe(items()[0]);
    press("ArrowUp");
    expect(document.activeElement).toBe(items()[items().length - 1]);
  });

  it("asks for the ring on what a key moves to, and on its button when a key closes it — never on what the mouse opened", () => {
    render({ actions: ACTIONS([]) });
    const focus = vi.spyOn(HTMLElement.prototype, "focus");
    onTestFinished(() => focus.mockRestore());
    const asked = () => focus.mock.calls.map(([options]) => options !== undefined && "focusVisible" in options && options.focusVisible === true);
    act(() => trigger().click());
    press("ArrowDown");
    press("Escape");
    expect(document.activeElement).toBe(trigger());
    expect(asked()).toEqual([false, true, true]);
  });

  it("keeps every plain key while open, and lets a chord through", () => {
    render({ actions: ACTIONS([]) });
    act(() => trigger().click());
    const heard = heardByThePage();
    // Pressed on the list itself, a scrollbar's place, the focus stays in it.
    expect(menu()?.getAttribute("tabindex")).toBe("-1");
    for (const key of ["j", "k", "ArrowDown", "Home", "F5"]) press(key);
    expect([heard, menu() !== null]).toEqual([[], true]);
    press("k", { metaKey: true });
    expect(heard).toEqual(["k"]);
  });

  it("runs nothing by the repeat of the Enter that opened it, nor opens again by the one that picked", () => {
    render({ actions: ACTIONS([]) });
    act(() => trigger().click());
    // A key prevented presses no button: the browser makes the click of it.
    expect(press("Enter", { repeat: true }).defaultPrevented).toBe(true);
    expect([press("Enter").defaultPrevented, press(" ").defaultPrevented]).toEqual([false, false]);
    act(() => items()[0].click());
    expect([menu(), document.activeElement]).toEqual([null, trigger()]);
    expect(press("Enter", { repeat: true }).defaultPrevented).toBe(true);
    expect(press("Enter").defaultPrevented).toBe(false);
  });

  it("closes on Tab, the focus back on its button, and the next Tab is the page's", () => {
    render({ actions: ACTIONS([]) });
    act(() => trigger().click());
    const heard = heardByThePage();
    expect(press("Tab").defaultPrevented).toBe(true);
    expect([menu(), document.activeElement, heard]).toEqual([null, trigger(), []]);
    expect(press("Tab").defaultPrevented).toBe(false);
  });

  it("keeps the focus when the action holding it is taken away", () => {
    render({ actions: ACTIONS([]) });
    act(() => trigger().click());
    press("End");
    expect(document.activeElement?.textContent).toBe("Team");
    render({ actions: ACTIONS([]).slice(0, 1) });
    expect(document.activeElement).toBe(items()[0]);
  });
});

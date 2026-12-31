// @vitest-environment happy-dom
import { act, createElement, useState } from "react";
import { createPortal } from "react-dom";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, onTestFinished, vi } from "vitest";
import { dismissLayers } from "./useAwayClose";
import { Dropdown, type DropdownOption } from "./Dropdown";
import { pickerName, pickerNamed } from "./dropdown.test-support";
import { present } from "@keepdeck/plugin-api/testing";

const OPTIONS = [
  { value: "/wt/a", label: "kd/a" },
  { value: "/repo", label: "Workspace folder" },
];

describe("Dropdown", () => {
  let host: HTMLElement;
  let root: Root;
  let onChange: ReturnType<typeof vi.fn>;

  const mount = (value = "/wt/a", options: DropdownOption[] = OPTIONS) =>
    act(() =>
      root.render(
        createElement(Dropdown, {
          options,
          value,
          onChange,
          ariaLabel: "Pick",
        }),
      ),
    );
  const button = () =>
    present(pickerNamed("Pick"), "the picker");
  const menu = (): HTMLElement | null => {
    const found = document.querySelector('[role="listbox"]');
    return found instanceof HTMLElement ? found : null;
  };

  beforeEach(() => {
    onChange = vi.fn();
    document.body.innerHTML = "";
    host = document.body.appendChild(document.createElement("div"));
    root = createRoot(host);
  });
  afterEach(() => act(() => root.unmount()));

  it("is named by what it picks and what is picked, a composed value too", () => {
    mount();
    expect(pickerName(button())).toBe("Pick: kd/a");
    mount("/repo");
    expect(pickerName(button())).toBe("Pick: Workspace folder");
    const composed = [{ value: "/wt/a", label: createElement("span", null, createElement("i", { "aria-hidden": true }), "kd/a") }];
    act(() => root.render(createElement(Dropdown, { options: composed, value: "/wt/a", onChange, ariaLabel: "Pick" })));
    expect(pickerName(button())).toBe("Pick: kd/a");
  });

  it("inline: a value in a line, its menu as wide as its options — not as the narrow value", () => {
    const rect = vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(function (this: Element) {
      const width = this.matches('[role="listbox"]') ? 180 : this.classList.contains("dropdown") ? 48 : 0;
      return { x: 0, y: 0, top: 0, left: 0, bottom: 20, right: width, width, height: 20, toJSON: () => ({}) } as DOMRect;
    });
    try {
      act(() =>
        root.render(createElement(Dropdown, { options: OPTIONS, value: "/wt/a", onChange, ariaLabel: "Pick", variant: "inline" })),
      );
      expect(present(host.querySelector(".dropdown"), "the .dropdown element").className).toBe("dropdown dropdown--inline");
      act(() => button().click());
      expect(present(menu(), "the menu").style.width).toBe("180px");
      // The field keeps its column's width for its menu.
      act(() => button().click());
      mount();
      act(() => button().click());
      expect(present(menu(), "the menu").style.width).toBe("48px");
    } finally {
      rect.mockRestore();
    }
  });

  it("takes a small size and a quiet offer by name, never by a call-site restyle", () => {
    act(() =>
      root.render(createElement(Dropdown, { options: OPTIONS, value: "/wt/a", onChange, ariaLabel: "Pick", size: "sm", quiet: true })),
    );
    expect(present(host.querySelector(".dropdown"), "the .dropdown element").className).toBe("dropdown dropdown--sm dropdown--quiet");
    mount();
    expect(present(host.querySelector(".dropdown"), "the .dropdown element").className).toBe("dropdown");
  });

  it("shows the current option's label and no native select anywhere", () => {
    mount();
    expect(button().textContent).toBe("kd/a");
    expect(document.querySelector("select")).toBeNull();
  });

  it("portals its listbox beside the mount and still picks an option", () => {
    mount();
    expect(menu()).toBeNull();
    act(() => button().click());
    const listbox = present(menu(), "the menu");
    expect(document.body.contains(listbox)).toBe(true);
    expect(host.contains(listbox)).toBe(false);
    expect(
      [...document.body.children].some(
        (child) => child !== host && child.contains(listbox),
      ),
    ).toBe(true);

    const options = document.querySelectorAll<HTMLButtonElement>(
      '[role="option"]',
    );
    expect([...options].map((o) => o.textContent)).toEqual([
      "kd/a",
      "Workspace folder",
    ]);

    // The option lives outside the control's subtree, but is still inside the
    // dropdown interaction: its pointerdown must not be mistaken for click-away.
    act(() => {
      options[1].dispatchEvent(new Event("pointerdown", { bubbles: true }));
    });
    expect(menu()).toBe(listbox);
    act(() => options[1].click());
    expect(onChange).toHaveBeenCalledWith("/repo");
    expect(menu()).toBeNull();
  });

  it("uses the popup's viewport, focus and outside presses when React lives in the opener", () => {
    const popup = present(window.open("about:blank", "_blank", "popup=yes,width=300,height=200"), "the popup");
    onTestFinished(() => popup.close());
    const doc = popup.document;
    act(() => root.render(createPortal(createElement(Dropdown, { options: OPTIONS, value: "/wt/a", onChange, ariaLabel: "Pick" }), doc.body)));
    const anchor = present(doc.querySelector<HTMLElement>(".dropdown"), "the anchor");
    const trigger = present(anchor.querySelector("button"), "the picker");
    anchor.getBoundingClientRect = () => DOMRect.fromRect({ x: 180, y: 40, width: 120, height: 24 });
    const list = () => doc.querySelector<HTMLElement>('[role="listbox"]');
    const press = (key: string) => act(() => void present(doc.activeElement, "the focus").dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true })));

    act(() => trigger.click());
    const box = present(list(), "the popup's list");
    expect(menu()).toBeNull();
    expect(box.style.left).toBe("172px");
    expect(box.style.maxHeight).toBe("124px");
    Object.defineProperty(doc.documentElement, "clientWidth", { value: 260 });
    act(() => void popup.dispatchEvent(new Event("resize")));
    expect(box.style.left).toBe("132px");
    expect(doc.activeElement?.textContent).toBe("kd/a");
    press("ArrowDown");
    expect(doc.activeElement?.textContent).toBe("Workspace folder");
    press("Escape");
    expect(list()).toBeNull();
    expect(doc.activeElement).toBe(trigger);

    act(() => trigger.click());
    // A row moved from the opener keeps its original JavaScript realm.
    const row = doc.body.appendChild(document.createElement("button"));
    act(() => void row.dispatchEvent(new Event("pointerdown", { bubbles: true })));
    expect(list()).toBeNull();
    act(() => trigger.click());
    act(() => dismissLayers(row));
    expect(list()).not.toBeNull();
    act(() => dismissLayers(anchor));
    expect(list()).toBeNull();
    expect(onChange).not.toHaveBeenCalled();
  });

  it("a click outside closes without picking", () => {
    mount();
    act(() => button().click());
    act(() => {
      document.body.dispatchEvent(
        new Event("pointerdown", { bubbles: true }),
      );
    });
    expect(menu()).toBeNull();
    expect(onChange).not.toHaveBeenCalled();
  });

  it("closes when keyboard focus moves outside the portaled interaction", () => {
    const outside = document.body.appendChild(document.createElement("button"));
    mount();
    act(() => button().click());

    act(() => outside.focus());
    expect(menu()).toBeNull();
    expect(onChange).not.toHaveBeenCalled();
  });

  it("in a modal shell, picks what is pressed even when the press hands focus up to the shell", () => {
    // WebKit on macOS focuses no pressed button: pressing an option moves
    // focus to the nearest focusable ancestor, the dialog's overlay.
    act(() => root.unmount());
    const shell = document.body.appendChild(document.createElement("div"));
    shell.className = "modal-overlay";
    shell.tabIndex = -1;
    root = createRoot(shell.appendChild(document.createElement("div")));
    mount();
    act(() => button().click());
    const option = present(Array.from(document.querySelectorAll<HTMLButtonElement>('[role="option"]')).find((o) => o.textContent === "Workspace folder"), "the matching item");
    act(() => {
      option.dispatchEvent(new MouseEvent("pointerdown", { bubbles: true }));
      shell.dispatchEvent(new FocusEvent("focusin", { bubbles: true }));
    });
    expect(menu()).not.toBeNull();
    act(() => option.click());
    expect(onChange.mock.calls).toEqual([["/repo"]]);
    expect(menu()).toBeNull();
    // A press on the shell's empty space is still away.
    act(() => button().click());
    act(() => void shell.dispatchEvent(new MouseEvent("pointerdown", { bubbles: true })));
    expect(menu()).toBeNull();
  });

  it("keeps focus on the trigger after a pick", () => {
    mount();
    act(() => button().click());
    const option = document.querySelectorAll<HTMLButtonElement>(
      '[role="option"]',
    )[1];

    act(() => option.click());

    // The picked option unmounts with the menu; focus must land back on the
    // control, not on <body>.
    expect(document.activeElement).toBe(button());
  });

  it("shows a disabled option that cannot be picked, and why under the options, a note per reason", () => {
    act(() =>
      root.render(
        createElement(Dropdown, {
          options: [OPTIONS[0], { ...OPTIONS[1], disabled: true }, { value: "/wt/c", label: "C", disabled: true }],
          value: "/wt/a",
          onChange,
          ariaLabel: "Pick",
          notes: [{ of: ["/wt/c"], words: "Not this one" }, { of: [OPTIONS[1].value], words: "Not now — it is closed" }],
        }),
      ),
    );
    act(() => button().click());
    const refused = [...document.querySelectorAll<HTMLButtonElement>('[role="option"]')][1];
    // Reachable by a keyboard and a reader, refused, and described by why.
    expect(refused.disabled).toBe(false);
    expect(refused.getAttribute("aria-disabled")).toBe("true");
    const note = menu()?.querySelectorAll(".dropdown__note")[1];
    expect(note?.textContent).toBe("Not now — it is closed");
    expect(refused.getAttribute("aria-describedby")).toBe(note?.id);
    expect([...document.querySelectorAll('[role="option"]')][0].hasAttribute("aria-describedby")).toBe(false);
    act(() => refused.click());
    expect(onChange).not.toHaveBeenCalled();
    // No note, no small print.
    act(() => button().click());
    mount();
    act(() => button().click());
    expect(menu()?.querySelector(".dropdown__note")).toBeNull();
  });

  it("grows to the shared cap, or as high as it is told: a menu read whole is bounded by the window alone", () => {
    const render = (maxHeight?: number) => act(() => root.render(createElement(Dropdown, { options: OPTIONS, value: "/wt/a", onChange, ariaLabel: "Pick", maxHeight })));
    render();
    act(() => button().click());
    expect(menu()?.style.maxHeight).toBe("240px");
    act(() => button().click());
    render(Infinity);
    act(() => button().click());
    expect(parseFloat(menu()?.style.maxHeight ?? "")).toBeGreaterThan(240);
  });

  it("names a rich option by its own closed words, and idles without losing its value", () => {
    const rich = [
      { value: "/wt/a", label: "kd/a · 3 files", current: "kd/a" },
      { value: "/repo", label: "Workspace folder" },
    ];
    const render = (disabled: boolean) =>
      act(() => root.render(createElement(Dropdown, { options: rich, value: "/wt/a", onChange, ariaLabel: "Pick", disabled })));
    render(false);
    expect(button().textContent).toBe("kd/a");
    act(() => button().click());
    expect(menu()?.textContent).toContain("kd/a · 3 files");

    // Idling while open closes the menu; the value stays on show.
    render(true);
    expect(menu()).toBeNull();
    expect(button().disabled).toBe(true);
    expect(button().getAttribute("aria-expanded")).toBe("false");
    expect(button().textContent).toBe("kd/a");
    // Enabled again, it stays closed until asked.
    render(false);
    expect(menu()).toBeNull();
  });

  it("opens no listbox when there is nothing to pick", () => {
    mount("/wt/a", []);
    act(() => button().click());

    expect(menu()).toBeNull();
    // An empty option set means there is no listbox to announce or point at.
    expect(button().getAttribute("aria-expanded")).toBe("false");
    expect(button().getAttribute("aria-controls")).toBeNull();
  });

  it("announces the listbox it actually renders", () => {
    mount();
    expect(button().getAttribute("aria-expanded")).toBe("false");
    expect(button().getAttribute("aria-controls")).toBeNull();

    act(() => button().click());
    expect(button().getAttribute("aria-expanded")).toBe("true");
    expect(button().getAttribute("aria-controls")).toBe(present(menu(), "the menu").id);
  });

  describe("from the keyboard", () => {
    const STATUSES = [
      { value: "blocked", label: "Blocked", disabled: true },
      { value: "backlog", label: "Backlog" },
      { value: "review", label: createElement("span", null, createElement("i", { "aria-hidden": true }), "Review") },
      { value: "done", label: "Done" },
    ];
    const focused = () => document.activeElement?.textContent;
    /** The page around it: what no key of an open menu may reach. */
    let heard: string[];
    beforeEach(() => {
      heard = [];
      const hear = (event: KeyboardEvent) => void heard.push(event.key);
      window.addEventListener("keydown", hear);
      onTestFinished(() => window.removeEventListener("keydown", hear));
    });
    const press = (key: string, more: KeyboardEventInit = {}) => {
      const event = new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, ...more });
      act(() => void present(document.activeElement, "the focus").dispatchEvent(event));
      return event;
    };
    const openOn = (value: string) => {
      mount(value, STATUSES);
      act(() => button().click());
    };

    it("opens on the picked option, or on the first when none is", () => {
      openOn("review");
      expect(focused()).toBe("Review");
      act(() => button().click());
      openOn("gone");
      expect(focused()).toBe("Blocked");
    });

    it("asks for the ring on what a key moves to, never on what the mouse opened", () => {
      mount("backlog", STATUSES);
      const focus = vi.spyOn(HTMLElement.prototype, "focus");
      onTestFinished(() => focus.mockRestore());
      const asked = () => focus.mock.calls.map(([options]) => options !== undefined && "focusVisible" in options && options.focusVisible === true);
      act(() => void button().dispatchEvent(new MouseEvent("click", { bubbles: true, detail: 1 })));
      expect(focused()).toBe("Backlog");
      expect(asked()).toEqual([false]);
      press("ArrowDown");
      expect(focused()).toBe("Review");
      expect(asked()).toEqual([false, true]);
    });

    it("walks round the ends, a refused option too, which picks nothing", () => {
      openOn("done");
      const walked = ["ArrowDown", "ArrowUp", "ArrowUp", "Home", "End"].map((key) => {
        expect(press(key).defaultPrevented).toBe(true);
        return focused();
      });
      expect(walked).toEqual(["Blocked", "Done", "Review", "Blocked", "Done"]);
      press("Home");
      act(() => (document.activeElement instanceof HTMLElement ? document.activeElement.click() : undefined));
      expect(onChange).not.toHaveBeenCalled();
      expect(menu()).not.toBeNull();
      expect(heard).toEqual([]);
    });

    it("finds an option by the letters typed, a composed one by its words", () => {
      openOn("done");
      press("r", { code: "KeyR" });
      expect(focused()).toBe("Review");
      press("и", { code: "KeyB" });
      // One search with the letter before it: nothing starts with both.
      expect(focused()).toBe("Review");
      expect(heard).toEqual([]);
    });

    it("leaves Enter and Space to press the option, but the repeat of a held Enter presses nothing", () => {
      openOn("review");
      expect([press("Enter").defaultPrevented, press(" ").defaultPrevented]).toEqual([false, false]);
      expect(press("Enter", { repeat: true }).defaultPrevented).toBe(true);
      expect(menu()).not.toBeNull();
      // Held through a pick, it does not open the menu again.
      press("Escape");
      expect(press("Enter", { repeat: true }).defaultPrevented).toBe(true);
      expect(press("Enter").defaultPrevented).toBe(false);
    });

    it("closes on Escape and on Tab, the focus back on the control, and the next is the page's", () => {
      for (const key of ["Escape", "Tab"]) {
        openOn("review");
        expect(press(key).defaultPrevented).toBe(true);
        expect([menu(), document.activeElement]).toEqual([null, button()]);
        expect(heard).toEqual([]);
        expect(press(key).defaultPrevented).toBe(false);
        expect(heard.splice(0)).toEqual([key]);
      }
      expect(onChange).not.toHaveBeenCalled();
    });

    it("lets a chord through, and no plain key", () => {
      openOn("review");
      press("k", { metaKey: true });
      expect(heard.splice(0)).toEqual(["k"]);
      for (const key of ["j", "k", "F5", "Shift"]) press(key);
      expect(heard).toEqual([]);
    });

    it("gives the focus back when its control scrolls out of view, and leaves it to a press elsewhere", () => {
      openOn("review");
      host.style.overflowY = "hidden";
      act(() => void window.dispatchEvent(new Event("scroll")));
      expect([menu(), document.activeElement]).toEqual([null, button()]);
      host.style.overflowY = "";
      act(() => button().click());
      act(() => void document.body.dispatchEvent(new Event("pointerdown", { bubbles: true })));
      expect(menu()).toBeNull();
      expect(document.activeElement).not.toBe(button());
    });

    it("keeps the focus where it is through a press inside the list, and leaves the list its scrollbar", () => {
      openOn("review");
      const down = (target: Element) => {
        const event = new MouseEvent("mousedown", { bubbles: true, cancelable: true });
        act(() => void target.dispatchEvent(event));
        return event.defaultPrevented;
      };
      const list = present(menu(), "the menu");
      expect([down(present(list.querySelector('[role="option"]'), "an option")), down(list)]).toEqual([true, false]);
      // Pressed there, the list takes the focus itself, and its keys go on.
      // A browser gives it only to what can take one; happy-dom to anything.
      expect(list.getAttribute("tabindex")).toBe("-1");
      act(() => list.focus());
      press("Escape");
      expect([menu(), document.activeElement, heard]).toEqual([null, button(), []]);
    });

    it("keeps the focus in the list when the option holding it is taken away, and leaves it where it went", () => {
      openOn("backlog");
      press("End");
      expect(focused()).toBe("Done");
      mount("backlog", STATUSES.slice(0, 3));
      expect(focused()).toBe("Backlog");
      // The one with the focus stays: nothing moves it.
      press("Home");
      mount("backlog", STATUSES.slice(0, 2));
      expect(focused()).toBe("Blocked");
      press("Escape");
      expect(heard).toEqual([]);
    });
  });

  it("with a search field keeps the keyboard in it: the arrows walk the options left, Enter picks the one stood on", () => {
    const Searched = ({ options }: { options: DropdownOption[] }) => {
      const [text, setText] = useState("");
      const left = options.filter((option) => String(option.label).includes(text));
      return createElement(Dropdown, { options, value: "b1", onChange, ariaLabel: "Pick", search: { text, onText: setText, left, label: "Search", none: "Nothing" } });
    };
    const named = (...names: string[]) => names.map((name) => ({ value: name, label: name }));
    const render = (...names: string[]) => act(() => root.render(createElement(Searched, { options: named(...names) })));
    const field = () => present(menu()?.querySelector("input"), "the search field");
    const standing = () => menu()?.querySelector(".dropdown__option--standing")?.textContent;
    const type = (text: string) =>
      act(() => {
        Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set?.call(field(), text);
        field().dispatchEvent(new Event("input", { bubbles: true }));
      });
    const heard = vi.fn();
    window.addEventListener("keydown", heard);
    onTestFinished(() => window.removeEventListener("keydown", heard));
    const press = (key: string) => {
      const event = new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true });
      act(() => void present(document.activeElement, "the focus").dispatchEvent(event));
      return event.defaultPrevented;
    };

    render("a1", "b1", "b2");
    act(() => button().click());
    expect([document.activeElement, standing()]).toEqual([field(), "b1"]);
    expect(["o", " ", "Home", "End"].map((key) => press(key))).toEqual([false, false, false, false]);

    type("zz");
    expect(menu()?.textContent).toBe("Nothing");
    expect(button().textContent).toBe("b1");
    press("Enter");
    expect(menu()).not.toBeNull();

    type("b");
    expect(standing()).toBe("b1");
    press("ArrowDown");
    // A newer list: the text stays, and so does the option stood on.
    render("b0", "a1", "b1", "b2");
    expect([field().value, standing()]).toEqual(["b", "b2"]);
    press("Enter");
    expect(onChange.mock.calls).toEqual([["b2"]]);
    expect([menu(), document.activeElement]).toEqual([null, button()]);

    act(() => button().click());
    expect(field().value).toBe("");
    press("Escape");
    expect(menu()).toBeNull();
    expect(heard).not.toHaveBeenCalled();
  });

  it("Escape closes and stays local (no bubbling to modal layers)", () => {
    mount();
    act(() => button().click());
    const seen = vi.fn();
    window.addEventListener("keydown", seen);
    act(() => {
      button().dispatchEvent(
        new KeyboardEvent("keydown", { key: "Escape", bubbles: true }),
      );
    });
    window.removeEventListener("keydown", seen);
    expect(menu()).toBeNull();
    expect(seen).not.toHaveBeenCalled();
  });

  it("keeps focus on the trigger after Escape from an option", () => {
    // The half of the going-away discipline that was missing here while a
    // pick already had it: Escape unmounts the focused option just the same,
    // and focus falls to <body> unless it is put back.
    mount();
    act(() => button().click());
    const option = document.querySelectorAll<HTMLButtonElement>(
      '[role="option"]',
    )[1];
    act(() => option.focus());
    act(() => {
      option.dispatchEvent(
        new KeyboardEvent("keydown", { key: "Escape", bubbles: true }),
      );
    });
    expect(menu()).toBeNull();
    expect(document.activeElement).toBe(button());
  });
});

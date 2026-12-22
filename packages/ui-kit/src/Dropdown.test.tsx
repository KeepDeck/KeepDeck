// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { Dropdown } from "./Dropdown";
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

  const mount = (value = "/wt/a", options = OPTIONS) =>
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

  it("shows a disabled option that cannot be picked, and its note under the options", () => {
    act(() =>
      root.render(
        createElement(Dropdown, {
          options: [OPTIONS[0], { ...OPTIONS[1], disabled: true }],
          value: "/wt/a",
          onChange,
          ariaLabel: "Pick",
          note: "Not now — it is closed",
        }),
      ),
    );
    act(() => button().click());
    const refused = [...document.querySelectorAll<HTMLButtonElement>('[role="option"]')][1];
    // Reachable by a keyboard and a reader, refused, and described by why.
    expect(refused.disabled).toBe(false);
    expect(refused.getAttribute("aria-disabled")).toBe("true");
    const note = menu()?.querySelector(".dropdown__note");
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

// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { installResizeObserver, pinListViewport } from "@keepdeck/ui-kit/virtualGeometry.test-support";
import { CommandPalette, type PaletteItem, type PaletteSection } from "./CommandPalette";
import { present } from "@keepdeck/plugin-api/testing";

const SECTIONS: PaletteSection[] = [
  {
    title: "Tasks",
    items: [
      { value: "task-2", key: "task-2", name: "Draft the skill", aside: "To do" },
      { value: "task-3", key: "task-3", name: "Ship the release", aside: "In progress" },
    ],
  },
  { title: "More", items: [{ value: "task-4", key: "task-4", name: "Review the skill", aside: "Backlog" }] },
];

describe("CommandPalette", () => {
  let root: Root;
  let onPick: ReturnType<typeof vi.fn>;
  let onClose: ReturnType<typeof vi.fn>;
  let onText: ReturnType<typeof vi.fn>;
  /** Drawn as a caller draws it: `with` what it says otherwise. */
  const draw = (over: Partial<Parameters<typeof CommandPalette>[0]> = {}) =>
    act(() =>
      root.render(
        createElement(CommandPalette, {
          label: "Blocked by",
          placeholder: "Find a task…",
          text: "",
          onText,
          search: over.text ?? "",
          waiting: null,
          read: true,
          sections: SECTIONS,
          empty: "No task matches",
          note: null,
          several: false,
          onPick,
          onClose,
          ...over,
        }),
      ),
    );
  let restore: () => void = () => {};

  beforeEach(() => {
    installResizeObserver();
    // The list is windowed: the browser's geometry, pinned.
    restore = pinListViewport("palette__list", 400, 640, 34);
    document.body.innerHTML = "<div id='host'></div>";
    root = createRoot(present(document.getElementById("host"), "the host element"));
    onPick = vi.fn();
    onClose = vi.fn();
    onText = vi.fn();
    draw();
  });

  afterEach(() => {
    act(() => root.unmount());
    restore();
  });

  it("requires another choice when the selected task leaves a live section", () => {
    const modes = { current: "Tasks", labels: ["Go to", "Tasks"], select: vi.fn(), cycle: vi.fn(), local: [] };
    draw({ modes });
    key("ArrowDown");
    draw({ modes, sections: [SECTIONS[1]] });
    key("Enter");
    expect(onPick).not.toHaveBeenCalled();
    key("ArrowDown");
    key("Enter");
    expect(onPick).toHaveBeenCalledWith(SECTIONS[1].items[0]);
  });

  it("mounts only the rows in view of a long list, and keeps the highlighted one in view", () => {
    const many: PaletteSection[] = [
      { title: "Tasks", items: Array.from({ length: 500 }, (_, i) => ({ value: `task-${i}`, key: `task-${i}`, name: "Work" })) },
    ];
    // Opened on them: rows drawn before would keep the highlight.
    act(() => root.render(createElement("span")));
    draw({ sections: many });
    expect(document.querySelectorAll(".palette__item").length).toBeLessThan(40);
    key("ArrowUp");
    const list = present(document.querySelector<HTMLElement>(".palette__list"), "the palette list");
    expect(list.scrollTop).toBeGreaterThan(0);
    // The browser tells the list it scrolled; the row is mounted then.
    act(() => list.dispatchEvent(new Event("scroll")));
    // Wrapped to the last row: revealed, so mounted.
    expect(document.querySelector(".palette__item--active .palette__key")?.textContent).toBe("task-499");
    // Named to the field, with its place in the whole list.
    const active = present(document.querySelector<HTMLElement>(".palette__item--active"), "the active palette item");
    expect(field().getAttribute("aria-activedescendant")).toBe(active.id);
    expect([active.getAttribute("aria-posinset"), active.getAttribute("aria-setsize")]).toEqual(["500", "500"]);
    // Scrolled away by hand: the row leaves the page, and the field names nothing.
    act(() => {
      list.scrollTop = 0;
      list.dispatchEvent(new Event("scroll"));
    });
    expect(document.querySelector(".palette__item--active")).toBeNull();
    expect(field().hasAttribute("aria-activedescendant")).toBe(false);
  });

  const field = () => present(document.querySelector<HTMLInputElement>(".palette__field"), "the palette search field");
  const rows = () => [...document.querySelectorAll<HTMLElement>(".palette__item")].map((row) => present(row.querySelector(".palette__name"), "the palette row name").textContent);
  const sections = () => [...document.querySelectorAll(".palette__section")].map((s) => s.textContent);
  const type = (text: string) =>
    act(() => {
      const { set } = present(
        Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value"),
        "the native value descriptor",
      );
      present(set, "the native value setter").call(field(), text);
      field().dispatchEvent(new Event("input", { bubbles: true }));
    });
  const key = (k: string) => act(() => field().dispatchEvent(new KeyboardEvent("keydown", { key: k, bubbles: true })));

  it("opens with its search field focused, every section under it", () => {
    expect(document.activeElement).toBe(field());
    expect(field().placeholder).toBe("Find a task…");
    expect(sections()).toEqual(["Tasks", "More"]);
    expect(rows()).toHaveLength(3);
  });

  it("hands on what is typed, shows what the caller leaves of it, and starts at its first row", () => {
    key("ArrowDown");
    type("skill");
    expect(onText).toHaveBeenCalledWith("skill");
    draw({ text: "skill", sections: [{ title: "Tasks", items: [] }, SECTIONS[1]] });
    expect(field().value).toBe("skill");
    expect([rows(), sections()]).toEqual([["Review the skill"], ["More"]]);
    expect(document.querySelector(".palette__item--active .palette__key")?.textContent).toBe("task-4");
  });

  it("walks every section as one list, and Enter picks and is done", () => {
    key("ArrowDown");
    key("ArrowDown");
    key("Enter");
    expect(onPick).toHaveBeenCalledWith(SECTIONS[1].items[0]);
    expect(onClose).toHaveBeenCalled();
  });

  it("says nothing matches, and then Enter picks nothing", () => {
    draw({ text: "zzz", sections: [] });
    // No list to point the field at.
    expect(field().getAttribute("aria-expanded")).toBe("false");
    expect(field().hasAttribute("aria-controls")).toBe(false);
    expect(document.querySelector(".palette__empty")?.textContent).toBe("No task matches");
    key("Enter");
    expect(onPick).not.toHaveBeenCalled();
  });

  it("closes on Escape, and on a press on the backdrop — not on one inside the panel", () => {
    act(() => present(document.querySelector(".palette"), "the palette").dispatchEvent(new MouseEvent("mousedown", { bubbles: true })));
    expect(onClose).not.toHaveBeenCalled();
    act(() => present(document.querySelector(".palette__backdrop"), "the palette backdrop").dispatchEvent(new MouseEvent("mousedown", { bubbles: true })));
    expect(onClose).toHaveBeenCalledTimes(1);
    act(() => window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })));
    expect(onClose).toHaveBeenCalledTimes(2);
    expect(onPick).not.toHaveBeenCalled();
  });

  it("picks nothing on the Enter that confirms an IME's composition", () => {
    act(() => field().dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, isComposing: true })));
    expect(onPick).not.toHaveBeenCalled();
  });

  it("keeps its rows out of the Tab order, and hands the keyboard back to what opened it", async () => {
    expect([...document.querySelectorAll<HTMLButtonElement>(".palette__item")].every((row) => row.tabIndex === -1)).toBe(true);
    act(() => root.unmount());
    const opener = document.createElement("button");
    document.body.append(opener);
    opener.focus();
    root = createRoot(present(document.getElementById("host"), "the host element"));
    draw();
    expect(document.activeElement).toBe(field());
    act(() => root.render(createElement("span")));
    await Promise.resolve();
    expect(document.activeElement).toBe(opener);
  });

  it("keeps the keyboard on its field through Tab and Shift+Tab — the modal's one stop", () => {
    for (const shiftKey of [false, true]) {
      const tab = new KeyboardEvent("keydown", { key: "Tab", shiftKey, bubbles: true, cancelable: true });
      act(() => field().dispatchEvent(tab));
      expect(tab.defaultPrevented).toBe(true);
      expect(document.activeElement).toBe(field());
    }
    // And the arrows still walk the list from there.
    key("ArrowDown");
    expect(document.querySelector(".palette__item--active .palette__name")?.textContent).toBe("Ship the release");
  });

  it("picks on a click", () => {
    act(() => [...document.querySelectorAll<HTMLButtonElement>(".palette__item")][1].click());
    expect(onPick).toHaveBeenCalledWith(SECTIONS[0].items[1]);
  });

  it("draws what its caller has to say over the field, and nothing there without it", () => {
    expect(document.querySelector(".palette__above")).toBeNull();
    draw({ above: "Link as" });
    const above = present(document.querySelector(".palette__above"), "what is over the field");
    expect([above.textContent, above.nextElementSibling?.className]).toEqual(["Link as", "palette__head"]);
  });

  it("resting, highlights no row: Enter takes none until one is moved to", () => {
    draw({ list: "another", rests: true });
    const active = () => document.querySelector(".palette__item--active")?.textContent ?? null;
    const key = (name: string) => act(() => void present(document.querySelector("input"), "the field").dispatchEvent(new KeyboardEvent("keydown", { key: name, bubbles: true, cancelable: true })));
    expect([active(), document.querySelector("input")?.hasAttribute("aria-activedescendant")]).toEqual([null, false]);
    key("Enter");
    expect(onPick).not.toHaveBeenCalled();
    key("ArrowDown");
    expect(active()).toContain("Draft the skill");
    key("Enter");
    expect(onPick).toHaveBeenCalledTimes(1);
  });

  it("starts the highlight anew in another list of the same text", () => {
    const active = () => document.querySelector(".palette__item--active")?.textContent ?? null;
    const make = { value: "make", name: "Create it" };
    draw({ text: "it", list: "a", sections: [{ title: "", items: [make] }] });
    expect(active()).toBe("Create it");
    const both = [{ title: "", items: [{ value: "task-9", name: "Fit it in" }, make] }];
    draw({ text: "it", list: "a", sections: both });
    expect(active(), "rows that come over it do not take it off").toBe("Create it");
    draw({ text: "it", list: "b", sections: both });
    expect(active()).toBe("Fit it in");
  });

  it("goes back by Tab inside a step, whatever is typed, once for a key held down, and starts on the row left", () => {
    const onBack = vi.fn();
    const onMore = vi.fn();
    const tab = (repeat = false) => act(() => field().dispatchEvent(new KeyboardEvent("keydown", { key: "Tab", repeat, bubbles: true, cancelable: true })));
    const sections = [{ title: "Tasks", items: SECTIONS[0].items.map((item) => ({ ...item, moreDoes: "actions" })) }];
    act(() => root.render(createElement("span")));
    draw({ sections, onMore, startsOn: "task-3" });
    expect(document.querySelector(".palette__item--active .palette__key")?.textContent).toBe("task-3");
    tab();
    expect(onMore).toHaveBeenCalledWith(sections[0].items[1]);
    draw({ sections, onMore, text: "dra", step: { crumbs: ["task-3"], onBack } });
    tab(true);
    tab();
    expect([onBack.mock.calls.length, onMore.mock.calls.length]).toEqual([1, 1]);
  });

  it("closes before it picks, so what the pick opens in its place stays open", () => {
    const done: string[] = [];
    onClose.mockImplementation(() => done.push("closed"));
    onPick.mockImplementation(() => done.push("picked"));
    key("Enter");
    expect(done).toEqual(["closed", "picked"]);
  });

  describe("with rows chosen", () => {
    const chosen = (over: Partial<PaletteItem> = {}): PaletteSection[] => [
      { title: "Now", items: [{ value: "task-1", name: "The first", chosen: true, ...over }] },
      ...SECTIONS,
    ];

    // Opened on these: the rows drawn before would keep the highlight.
    beforeEach(() => act(() => root.render(createElement("span"))));

    it("opens on the first, marked, and a press on it asks nothing when one is chosen", () => {
      draw({ sections: chosen() });
      const active = present(document.querySelector(".palette__item--active"), "the active row");
      expect(active.getAttribute("aria-checked")).toBe("true");
      expect(active.querySelector(".palette__check svg")).not.toBeNull();
      expect(document.querySelectorAll(".palette__check svg")).toHaveLength(1);
      key("Enter");
      expect(onClose).toHaveBeenCalledTimes(1);
      expect(onPick).not.toHaveBeenCalled();
    });

    it("stays open for several, the text kept and selected for the next word", () => {
      draw({ sections: chosen(), several: true, text: "the first" });
      key("Enter");
      expect(onPick).toHaveBeenCalledWith(chosen()[0].items[0]);
      expect(onClose).not.toHaveBeenCalled();
      expect([field().selectionStart, field().selectionEnd]).toEqual([0, 9]);
      // Held down, the key does not take off what it just added.
      act(() => field().dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", repeat: true, bubbles: true })));
      expect(onPick).toHaveBeenCalledTimes(1);
    });

    it("opens, for several, on the first not chosen once the rows are there, and stays on it as it is marked", () => {
      draw({ sections: [], several: true });
      draw({ sections: chosen(), several: true });
      const active = () => document.querySelector(".palette__item--active .palette__name")?.textContent;
      expect(active()).toBe("Draft the skill");
      const [now, tasks, more] = chosen();
      draw({ sections: [now, { ...tasks, items: tasks.items.map((item) => ({ ...item, chosen: true })) }, more], several: true });
      expect(active()).toBe("Draft the skill");
    });

    it("starts on the rows once they are all read, not on those it had before", () => {
      const [now] = chosen();
      draw({ sections: [now], several: true, read: false });
      draw({ sections: chosen(), several: true });
      key("Enter");
      expect(onPick).toHaveBeenCalledWith(SECTIONS[0].items[0]);
    });

    it("does nothing for a press while the rows are an older text's, and starts anew on those of the new one", () => {
      draw({ sections: chosen(), several: true, text: "skills", search: "skill", waiting: "all" });
      key("Enter");
      act(() => present(document.querySelector<HTMLButtonElement>(".palette__item"), "a row").click());
      expect(onPick).not.toHaveBeenCalled();
      draw({ sections: chosen(), several: true, text: "skills" });
      key("Enter");
      expect(onPick).toHaveBeenCalledWith(SECTIONS[0].items[0]);
    });

    it("takes no second press on a row whose pick is on its way", () => {
      draw({ sections: chosen({ busy: true, chosen: false }), several: true });
      key("Enter");
      expect(onPick).not.toHaveBeenCalled();
      expect(document.querySelector(".palette__item--active")?.getAttribute("aria-disabled")).toBe("true");
    });
  });

  describe("with rows that arrive later", () => {
    const active = () => document.querySelector(".palette__item--active .palette__name")?.textContent;
    const late: PaletteSection = { title: "Found", items: Array.from({ length: 5 }, (_, i) => ({ value: `late-${i}`, name: `Late ${i}` })) };

    it("keeps a highlight that was moved on its row, whatever comes over it", () => {
      draw({ text: "skill", waiting: "first", read: false });
      key("ArrowDown");
      expect(active()).toBe("Ship the release");
      draw({ text: "skill", sections: [late, ...SECTIONS] });
      expect(active()).toBe("Ship the release");
      key("Enter");
      expect(onPick).toHaveBeenCalledWith(SECTIONS[0].items[1]);
    });

    it("goes back to the first once its row is gone, and for another text", () => {
      draw({ text: "skill" });
      key("ArrowDown");
      draw({ text: "skill", sections: [late] });
      expect(active()).toBe("Late 0");
      key("ArrowDown");
      draw({ text: "skills", sections: [late] });
      expect(active()).toBe("Late 0");
    });

    it("takes no Enter on the first row before they came, unless it is surely that, and a click at once", () => {
      draw({ text: "skill", waiting: "first", read: false });
      key("Enter");
      expect(onPick).not.toHaveBeenCalled();
      act(() => present(document.querySelector<HTMLButtonElement>(".palette__item"), "a row").click());
      expect(onPick).toHaveBeenCalledTimes(1);
      const exact = { value: "task-9", name: "Exact", sure: true };
      draw({ text: "9", waiting: "first", read: false, sections: [{ title: "Exact match", items: [exact] }] });
      key("Enter");
      expect(onPick).toHaveBeenLastCalledWith(exact);
    });
  });

  it("names its keys, and over them says what the caller has to say", () => {
    const foot = () => [document.querySelector(".palette__note")?.textContent, document.querySelector(".palette__keys")?.textContent];
    expect(foot()).toEqual(["", "↑↓choose↵pickescclose"]);
    draw({ several: true, note: "A link would close a cycle" });
    expect(foot()).toEqual(["A link would close a cycle", "↑↓choose↵add or removeescdone"]);
  });
});

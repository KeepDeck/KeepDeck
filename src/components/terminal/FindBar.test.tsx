// @vitest-environment happy-dom
import { act, createElement, createRef } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import type { FindBarView } from "../../presentation/terminal/findBar";
import { FindBar, type FindBarProps } from "./FindBar";

/** A view as presentation hands it: two toggles, one pressed, a counter,
 * two steps. */
const VIEW: FindBarView = {
  query: "файл",
  toggles: [
    { option: "matchCase", glyph: "Aa", label: "Match case", pressed: false },
    { option: "wholeWord", glyph: "ab", label: "Whole word", pressed: true },
  ],
  counter: { text: "2/7+", tone: "count" },
  steps: [
    { toward: "newer", arrow: "down", label: "Newer match" },
    { toward: "older", arrow: "up", label: "Older match" },
  ],
  canStep: true,
  words: { placeholder: "Find", field: "Find in terminal", close: "Close find" },
};

describe("FindBar — maps its view and emits what the person does", () => {
  let root: Root;
  let props: FindBarProps;

  beforeEach(() => {
    root = createRoot(document.body.appendChild(document.createElement("div")));
    props = { view: VIEW, root: createRef<HTMLDivElement>(), field: createRef<HTMLInputElement>(), onType: vi.fn(), onToggle: vi.fn(), onStep: vi.fn(), onClose: vi.fn(), onKey: vi.fn(), onPress: vi.fn() };
  });

  afterEach(() => {
    act(() => root.unmount());
    document.body.innerHTML = "";
  });

  const render = (over: Partial<FindBarProps> = {}) => act(() => root.render(createElement(FindBar, { ...props, ...over })));
  const button = (title: string) => present(document.querySelector<HTMLButtonElement>(`.find-bar button[title="${title}"]`), title);

  it("shows its field with its query and words, the toggles in order and pressed as told, the counter in its tone, then its steps in order and the close", () => {
    render();
    const field = present(document.querySelector<HTMLInputElement>(".find-bar__input"), "the field");
    expect([field.value, field.placeholder, field.getAttribute("aria-label")]).toEqual(["файл", "Find", "Find in terminal"]);
    expect(props.field.current).toBe(field);
    expect(props.root.current).toBe(document.querySelector(".find-bar"));
    const after = [...present(document.querySelector(".find-bar"), "the bar").children].slice(1).map((child) => child.getAttribute("title") ?? child.getAttribute("aria-label") ?? child.className);
    expect(after).toEqual(["find-bar__counter find-bar__counter--count", "Newer match", "Older match", "Close find"]);
    const toggles = [...document.querySelectorAll(".find-bar__field .find-bar__toggle")].map((toggle) => [toggle.textContent, toggle.getAttribute("title"), toggle.getAttribute("aria-pressed")]);
    expect(toggles).toEqual([
      ["Aa", "Match case", "false"],
      ["ab", "Whole word", "true"],
    ]);
    const counter = present(document.querySelector(".find-bar__counter"), "the counter");
    expect([counter.textContent, counter.className]).toEqual(["2/7+", "find-bar__counter find-bar__counter--count"]);
    expect([button("Older match").disabled, button("Newer match").disabled]).toEqual([false, false]);
  });

  it("shows no counter when the view has none, and its steps disabled when it cannot step", () => {
    render({ view: { ...VIEW, counter: null, canStep: false } });
    expect(document.querySelector(".find-bar__counter")).toBeNull();
    expect([button("Older match").disabled, button("Newer match").disabled]).toEqual([true, true]);
  });

  it("emits a typed query, a toggle, each step, the close, a key anywhere in it and a press on it", () => {
    render();
    const field = present(document.querySelector<HTMLInputElement>(".find-bar__input"), "the field");
    act(() => {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set?.call(field, "файлы");
      field.dispatchEvent(new Event("input", { bubbles: true }));
    });
    act(() => button("Match case").click());
    act(() => button("Older match").click());
    act(() => button("Newer match").click());
    act(() => button("Close find").click());
    act(() => void field.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true })));
    act(() => void button("Match case").dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })));
    act(() => void button("Match case").dispatchEvent(new MouseEvent("mousedown", { bubbles: true })));
    expect(props.onType).toHaveBeenCalledExactlyOnceWith("файлы");
    expect(props.onToggle).toHaveBeenCalledExactlyOnceWith("matchCase");
    expect(vi.mocked(props.onStep).mock.calls).toEqual([["older"], ["newer"]]);
    expect(props.onClose).toHaveBeenCalledOnce();
    expect(vi.mocked(props.onKey).mock.calls.map(([event]) => event.key)).toEqual(["Enter", "Escape"]);
    expect(vi.mocked(props.onPress).mock.calls[0]?.[0].target).toBe(button("Match case"));
  });
});

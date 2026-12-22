// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, describe, expect, it, onTestFinished, vi } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import { SearchField } from "./SearchField";

let root: Root | null = null;
afterEach(() => {
  act(() => root?.unmount());
  root = null;
});

function mount(value: string) {
  const host = document.body.appendChild(document.createElement("div"));
  onTestFinished(() => host.remove());
  root = createRoot(host);
  const onChange = vi.fn();
  const onLeave = vi.fn();
  act(() => root?.render(createElement(SearchField, { value, onChange, onLeave, label: "Search" })));
  const field = present(host.querySelector("input"), "the field");
  field.focus();
  const heard = vi.fn();
  window.addEventListener("keydown", heard);
  onTestFinished(() => window.removeEventListener("keydown", heard));
  const press = (init: KeyboardEventInit) => act(() => void field.dispatchEvent(new KeyboardEvent("keydown", { bubbles: true, cancelable: true, ...init })));
  return { field, onChange, onLeave, heard, press };
}

describe("SearchField", () => {
  it("clears its text by Escape, then lets the keyboard go; the window hears neither", () => {
    const full = mount("limits");
    full.press({ key: "Escape" });
    expect([full.onChange.mock.calls, full.onLeave.mock.calls, full.heard.mock.calls]).toEqual([[[""]], [], []]);
    expect(document.activeElement).toBe(full.field);
    act(() => root?.unmount());
    const empty = mount("");
    empty.press({ key: "Escape" });
    expect([empty.onChange.mock.calls, empty.onLeave.mock.calls, empty.heard.mock.calls]).toEqual([[], [[]], []]);
    expect(document.activeElement).not.toBe(empty.field);
  });

  it("leaves an input method its Escape, and the window every other key", () => {
    const { onChange, heard, press } = mount("limits");
    press({ key: "Escape", isComposing: true });
    // As WebKit says it: the composition is over by then.
    press({ key: "Escape", keyCode: 229 });
    press({ key: "f", metaKey: true });
    expect(onChange).not.toHaveBeenCalled();
    expect(heard).toHaveBeenCalledTimes(3);
  });
});

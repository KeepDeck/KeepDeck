// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import { Checkbox } from "./Checkbox";

it("keeps native label activation and exposes a controlled checked and disabled state", () => {
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  const change = vi.fn();
  const render = (checked: boolean, disabled = false) => act(() => root.render(
    <label><Checkbox checked={checked} disabled={disabled}
      onChange={event => change(event.currentTarget.checked)} />Sign</label>,
  ));
  try {
    render(false);
    const box = present(host.querySelector("input"), "checkbox");
    const label = present(host.querySelector("label"), "label");
    expect(box.type).toBe("checkbox");
    expect(box.classList.contains("kd-checkbox")).toBe(true);
    act(() => label.click());
    expect(change).toHaveBeenCalledExactlyOnceWith(true);
    render(true, true);
    expect(box.checked).toBe(true);
    act(() => box.click());
    expect(change).toHaveBeenCalledTimes(1);
    render(true);
    act(() => box.click());
    expect(change).toHaveBeenLastCalledWith(false);
  } finally {
    act(() => root.unmount());
    host.remove();
  }
});

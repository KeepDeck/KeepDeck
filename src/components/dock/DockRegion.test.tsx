// @vitest-environment happy-dom
import { act, useState } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import { pointerEvent } from "../../ui/dragManager.test-support";
import { STRIP_REVEAL_DWELL_MS, STRIP_REVEAL_GRACE_MS } from "../../presentation/stripReveal";
import { DockRegion } from "./DockRegion";

vi.mock("../../app/runtimeContext", async () =>
  (await import("../../app/runtimeContext.test-support")).runtimePartsModule({
    windowPointer: {
      pointerInWindow: async () => true,
      pointerOnWindow: async () => null,
    },
  }),
);

const display = vi.fn();
function Tools() {
  const [open, pin] = useState(false);
  return (
    <>
    <button className="dock-trigger" onClick={() => pin(!open)} />
    <DockRegion
      control={{ open, onToggle: () => pin(!open) }}
      blocked={false}
      onDisplay={display}
      tabs={() => [{ id: "p:one", label: "One", element: <input /> }]}
      activeTab={null}
      onSelectTab={vi.fn()}
    />
    </>
  );
}

let root: ReturnType<typeof createRoot>;
beforeEach(() => {
  vi.useFakeTimers();
  document.body.innerHTML = "<textarea></textarea><main></main>";
  root = createRoot(present(document.querySelector("main"), "app"));
  act(() => root.render(<Tools />));
});
afterEach(() => {
  act(() => root.unmount());
  vi.useRealTimers();
});

const get = (s: string) => present(document.querySelector<HTMLElement>(s), s);
const move = (s: string) => act(() => { get(s).dispatchEvent(pointerEvent("pointermove")); });
const click = (s: string) => act(() => get(s).click());
const wait = (ms: number) => act(() => { vi.advanceTimersByTime(ms); });
const hover = () => {
  move(".dock-edge");
  wait(STRIP_REVEAL_DWELL_MS);
  move(".dock__bar");
};

it("keeps Tools closed under a stationary pointer until it returns", () => {
  move(".dock-trigger");
  click(".dock-trigger");
  click(".dock-trigger");
  wait(STRIP_REVEAL_DWELL_MS);
  expect(display).toHaveBeenLastCalledWith("hidden");
  move("textarea");
  move(".dock-trigger");
  wait(STRIP_REVEAL_DWELL_MS);
  expect(display).toHaveBeenLastCalledWith("panel");
});

it("keeps a plugin's portaled list inside the preview", () => {
  hover();
  get("input").setAttribute("aria-controls", "choices");
  document.body.insertAdjacentHTML("beforeend", '<div id="choices" role="listbox"><div role="option"></div></div>');
  move("[role=option]");
  wait(STRIP_REVEAL_GRACE_MS);
  expect(display).toHaveBeenLastCalledWith("panel");
  move("textarea");
  wait(STRIP_REVEAL_GRACE_MS);
  expect(display).toHaveBeenLastCalledWith("hidden");
});

it("resizing a preview does not pin it or replace a plugin's document", () => {
  const terminal = get("textarea");
  terminal.focus();
  hover();
  expect(document.activeElement).toBe(terminal);
  const plugin = get("input");
  click(".dock__actions [aria-expanded]");
  expect(display).toHaveBeenLastCalledWith("expanded");
  expect(get(".dock__pin").getAttribute("aria-pressed")).toBe("false");
  click(".dock__pin");
  click(".dock__actions [aria-expanded]");
  move("textarea");
  wait(STRIP_REVEAL_GRACE_MS);
  expect(display).toHaveBeenLastCalledWith("panel");
  move(".dock__bar");
  click(".dock__actions [aria-expanded]");
  click(".dock__pin");
  expect(display).toHaveBeenLastCalledWith("expanded");
  const escape = new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true });
  act(() => { get(".dock__actions [aria-expanded]").dispatchEvent(escape); });
  expect(escape.defaultPrevented).toBe(true);
  expect(display).toHaveBeenLastCalledWith("panel");
  move("textarea");
  wait(STRIP_REVEAL_GRACE_MS);
  expect(display).toHaveBeenLastCalledWith("hidden");
  hover();
  expect(get("input")).toBe(plugin);
});

it("respects keyboard input in a plugin until the user returns to the terminal", () => {
  hover();
  act(() => get("input").focus());
  move("textarea");
  wait(STRIP_REVEAL_GRACE_MS);
  expect(display).toHaveBeenLastCalledWith("panel");
  const escape = new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true });
  act(() => { get("input").dispatchEvent(escape); });
  expect(escape.defaultPrevented).toBe(false);
  act(() => get("textarea").focus());
  wait(STRIP_REVEAL_GRACE_MS);
  expect(display).toHaveBeenLastCalledWith("hidden");
});

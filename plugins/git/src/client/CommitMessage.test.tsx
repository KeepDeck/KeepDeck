// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import { CommitMessage } from "./CommitMessage";
import type { SessionState } from "./session";

const session = { setDraft: vi.fn(), setMessageHeight: vi.fn() };
const initial: SessionState = {
  facts: {
    place: "panel", interactive: true, selectedPaneId: null,
    workspace: { id: "ws", instance: "one", name: "Example", cwd: "/repo", panes: [], teams: [] },
  },
  draft: "", loading: false, watchLost: false,
};
let host: HTMLDivElement;
let root: Root;

beforeEach(() => {
  host = document.body.appendChild(document.createElement("div"));
  root = createRoot(host);
});

afterEach(() => {
  act(() => root.unmount());
  host.remove();
  vi.clearAllMocks();
});

function show(patch: Partial<SessionState> = {}, disabled = false) {
  act(() => root.render(<CommitMessage state={{ ...initial, ...patch }} session={session} disabled={disabled} />));
  const field = present(host.querySelector("textarea"), "message");
  const handle = present(host.querySelector<HTMLElement>('[role="separator"]'), "resize handle");
  return { field, handle };
}

function key(target: HTMLElement, key: string) {
  const event = new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true });
  act(() => { target.dispatchEvent(event); });
  return event;
}

it("keeps a single multiline draft through edits, amendment and a return from another view", () => {
  const { field } = show();
  expect(field.getAttribute("rows")).toBe("6");
  expect(field.style.height).toBe("124px");
  expect(field.hasAttribute("maxlength")).toBe(false);
  const draft = "New title\n\n" + "Very long line ".repeat(200) + "\n\nLast line\n";
  const set = present(Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")?.set, "value setter");
  act(() => {
    set.call(field, draft);
    field.dispatchEvent(new Event("input", { bubbles: true }));
  });
  expect(session.setDraft).toHaveBeenCalledExactlyOnceWith(draft);
  expect(show({ draft, options: { amend: true, sign: false } }).field).toBe(field);
  expect(field.value).toBe(draft);
  expect(key(field, "Backspace").defaultPrevented).toBe(false);
  expect(key(field, "ArrowUp").defaultPrevented).toBe(false);
  expect(session.setMessageHeight).not.toHaveBeenCalled();
  act(() => root.render(null));
  const resumed = show({ draft, messageHeight: 160 }, true);
  expect(resumed.field.value).toBe(draft);
  expect(resumed.field.disabled).toBe(true);
  expect(resumed.field.style.height).toBe("160px");
});

it("resizes from the visible dock height, cancels cleanly and saves only on release", () => {
  const { handle, field } = show({ messageHeight: 256 });
  Object.defineProperty(field, "offsetHeight", { value: 88 });
  Object.assign(handle, { setPointerCapture: vi.fn(), hasPointerCapture: () => true, releasePointerCapture: vi.fn() });
  function pointer(type: string, clientY: number) {
    act(() => { handle.dispatchEvent(new PointerEvent(type, { bubbles: true, pointerId: 7, button: 0, clientY })); });
  }
  pointer("pointerdown", 100);
  pointer("pointermove", 80);
  pointer("pointerup", 80);
  expect(field.style.height).toBe("256px");
  pointer("pointerdown", 100);
  pointer("pointermove", 120);
  expect(field.style.height).toBe("68px");
  key(handle, "Escape");
  expect(field.style.height).toBe("256px");
  pointer("pointerdown", 100);
  pointer("pointermove", 110);
  expect(session.setMessageHeight).not.toHaveBeenCalled();
  pointer("pointerup", 125);
  expect(session.setMessageHeight).toHaveBeenCalledExactlyOnceWith(63);
  expect(session.setDraft).not.toHaveBeenCalled();
});

it("steps by one line with the keyboard, clamps both ends and resets by Enter or double-click", () => {
  const { handle } = show();
  expect(key(handle, "ArrowUp").defaultPrevented).toBe(true);
  expect(session.setMessageHeight).toHaveBeenLastCalledWith(142);
  show({ messageHeight: 470 });
  key(handle, "ArrowUp");
  expect(session.setMessageHeight).toHaveBeenLastCalledWith(480);
  show({ messageHeight: 60 });
  key(handle, "ArrowDown");
  expect(session.setMessageHeight).toHaveBeenLastCalledWith(52);
  key(handle, "Enter");
  expect(session.setMessageHeight).toHaveBeenLastCalledWith(undefined);
  act(() => { handle.dispatchEvent(new MouseEvent("dblclick", { bubbles: true })); });
  expect(session.setMessageHeight).toHaveBeenNthCalledWith(5, undefined);
});

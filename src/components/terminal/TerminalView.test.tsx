// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import { AppRuntimeProvider } from "../../app/runtimeContext";
import type { HoleCalls, TerminalSurface } from "../../app/terminalSurface";
import { createFileOpenManager, TerminalSurfaceProvider } from "../../app/testing";
import type { SessionId } from "../../ipc/generated/lifecycle/SessionId";
import { TerminalView } from "./TerminalView";

/** A surface that keeps the holes it was handed, what each calls on, and
 * what each was told of its input and its form. */
function recordingSurface() {
  const holes: HTMLElement[] = [];
  const calls: HoleCalls[] = [];
  const inputs: boolean[] = [];
  const forms: unknown[] = [];
  const surface: TerminalSurface = {
    hole(element: HTMLElement, _session: SessionId, handed: HoleCalls) {
      holes.push(element);
      calls.push(handed);
      return { search: () => {}, input: (on) => inputs.push(on), form: (form) => forms.push(form), release: () => {} };
    },
  };
  return { surface, holes, calls, inputs, forms };
}

const openUrl = vi.fn(async (_url: string) => {});
const systemOpen = vi.fn(async (_path: string) => {});
const fileOpen = createFileOpenManager(() => [], systemOpen, () => {});

/**
 * A terminal shown where a plugin renders it: the pane's hole, in a box of
 * its own, with a keyboard no pane holds.
 */
describe("TerminalView", () => {
  let host: HTMLElement;
  let root: Root;

  beforeEach(() => {
    host = document.body.appendChild(document.createElement("div"));
    root = createRoot(host);
  });

  afterEach(() => {
    act(() => root.unmount());
    document.body.innerHTML = "";
  });

  const render = (surface: TerminalSurface, input: boolean, cwd = "/wt", autoFocus?: boolean) =>
    act(() =>
      root.render(
        createElement(
          AppRuntimeProvider,
          { runtime: { fileOpen, openReference: () => null, shell: { openUrl, listApplications: async () => [] } } },
          createElement(TerminalSurfaceProvider, { surface }, createElement(TerminalView, { session: 7, input, autoFocus, cwd })),
        ),
      ),
    );
  const textarea = () => present(host.querySelector<HTMLTextAreaElement>(".terminal-view > .terminal-hole > textarea"), "the hole's input");

  it("is the hole of its terminal, in a box of its own, told whether the person's input reaches the program", () => {
    const { surface, holes, inputs } = recordingSurface();
    render(surface, false);
    expect(holes).toEqual([host.querySelector(".terminal-view > .terminal-hole")]);
    expect(inputs[0]).toBe(false);
    render(surface, true);
    expect(inputs[inputs.length - 1]).toBe(true);
    expect(holes).toHaveLength(1);
  });

  it("can accept input without moving focus from another control", () => {
    const { surface, inputs } = recordingSurface();
    const edit = document.body.appendChild(document.createElement("input"));
    edit.focus();
    render(surface, true, "/wt", false);
    expect(inputs[inputs.length - 1]).toBe(true);
    expect(document.activeElement).toBe(edit);
    textarea().focus();
    expect(document.activeElement).toBe(textarea());
  });

  it("is no tile's: its terminal is counted by its box", () => {
    const { surface, forms } = recordingSurface();
    render(surface, true);
    expect(forms.length).toBeGreaterThan(0);
    expect([...new Set(forms)]).toEqual([null]);
  });

  it("takes the keyboard when it starts to take input, shown so or armed, and not when it is read-only", () => {
    const { surface } = recordingSurface();
    render(surface, false);
    expect(document.activeElement).not.toBe(textarea());
    render(surface, true);
    expect(document.activeElement).toBe(textarea());
    // Disarmed, it keeps the keyboard: a read-only view still copies.
    render(surface, false);
    expect(document.activeElement).toBe(textarea());
    act(() => root.unmount());
    root = createRoot(host);
    render(surface, true);
    expect(document.activeElement).toBe(textarea());
  });

  it("gives the keyboard back to its own input when its find bar closes", () => {
    const { surface, calls } = recordingSurface();
    render(surface, false);
    act(() => calls[0]?.find());
    const field = present(host.querySelector<HTMLInputElement>(".terminal-view > .find-bar .find-bar__input"), "the find field");
    expect(document.activeElement).toBe(field);
    act(() => void field.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", code: "Escape", keyCode: 27, bubbles: true, cancelable: true })));
    expect(host.querySelector(".find-bar")).toBeNull();
    expect(document.activeElement).toBe(textarea());
  });

  it("opens a path link relative to its cwd", async () => {
    const { surface, calls } = recordingSurface();
    render(surface, false, "/run/wt");
    await act(async () => calls[0]?.open({ kind: "path", target: "src/a.ts" }, { x: 0, y: 0 }));
    expect(systemOpen).toHaveBeenCalledWith("/run/wt/src/a.ts");
  });
});

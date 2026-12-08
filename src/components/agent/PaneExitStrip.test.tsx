// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { PaneExitView } from "../../presentation/paneExitView";
import { PaneExitStrip } from "./PaneExitStrip";

const VIEW: PaneExitView = {
  title: "Agent exited",
  detail: "exit code 2",
  actions: [
    { act: { kind: "restart", mode: "resume" }, label: "Restart agent", tone: "primary", disabled: false },
    { act: { kind: "restart", mode: "fresh" }, label: "Start new session", tone: "secondary", disabled: true },
  ],
  alerts: ["Restart failed"],
};

/** The strip direct, with its view settled — what it says and offers is
 * paneExitView's to decide; this pins only how it is drawn and what it emits. */
describe("PaneExitStrip", () => {
  let host: HTMLElement;
  let root: Root;

  beforeEach(() => {
    host = document.createElement("div");
    document.body.appendChild(host);
    root = createRoot(host);
  });

  afterEach(() => {
    act(() => root.unmount());
    document.body.innerHTML = "";
  });

  const render = (view: PaneExitView, onAct = vi.fn()) => {
    act(() => root.render(createElement(PaneExitStrip, { view, onAct })));
    return onAct;
  };
  const buttons = () => Array.from(host.querySelectorAll<HTMLButtonElement>(".pane__exit-action"));

  it("says what ended the program, and offers each way back in its tone", () => {
    render(VIEW);
    expect(host.querySelector(".pane__exit-title")?.textContent).toBe("Agent exited");
    expect(host.querySelector(".pane__exit-detail")?.textContent).toBe("exit code 2");
    expect(buttons().map((button) => [button.textContent, button.className, button.disabled])).toEqual([
      ["Restart agent", "pane__exit-action pane__exit-action--primary", false],
      ["Start new session", "pane__exit-action pane__exit-action--secondary", true],
    ]);
    expect(host.querySelector("[role='alert']")?.textContent).toBe("Restart failed");
  });

  it("emits what the pressed button asks for", () => {
    const onAct = render(VIEW);
    act(() => buttons()[0].click());
    expect(onAct).toHaveBeenCalledWith({ kind: "restart", mode: "resume" });
  });

  it("draws no actions where the view offers none", () => {
    render({ ...VIEW, actions: [], alerts: [] });
    expect(host.querySelector(".pane__exit-actions")).toBeNull();
  });
});

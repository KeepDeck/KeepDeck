// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createHintChannel, type HintChannel } from "../app/testing";
import { HINT_SHOWN_MS, hintView, type Hint, type Plaque } from "../presentation/hints";
import { HintHost } from "./HintHost";

const HINT: Hint = { kind: "stageFailed", fault: { kind: "unreachable" } };
/** The plaque of a lead + others around pane-1, which the deck names. */
const PLAQUE: Plaque = { kind: "shaped", workspaceId: "ws-1", team: "team-1", step: { kind: "leadOthers", lead: "pane-1" } };
const nameOf = (workspaceId: string, paneId: string) => (workspaceId === "ws-1" && paneId === "pane-1" ? "lead" : null);

describe("HintHost", () => {
  let root: Root;
  let channel: HintChannel;
  let onUndo: ReturnType<typeof vi.fn<(plaque: Plaque) => void>>;
  beforeEach(() => {
    vi.useFakeTimers();
    document.body.innerHTML = "";
    channel = createHintChannel();
    onUndo = vi.fn<(plaque: Plaque) => void>();
    root = createRoot(document.body.appendChild(document.createElement("div")));
    act(() => root.render(createElement(HintHost, { channel, nameOf, onUndo })));
  });
  afterEach(() => {
    act(() => root.unmount());
    channel.dispose();
    vi.useRealTimers();
  });

  const region = () => document.querySelectorAll('[role="status"]');
  const buttons = () => region()[0].querySelectorAll("button");

  it("stands as an empty live region while no hint is shown", () => {
    expect(region()).toHaveLength(1);
    expect(region()[0].textContent).toBe("");
  });

  it("says the hint shown in it, in the hint's words, with no button", () => {
    act(() => channel.show(HINT));
    expect(region()[0].textContent).toBe(hintView(HINT, nameOf).text);
    expect(buttons()).toHaveLength(0);
  });

  it("says the plaque's change, a pane by the name it is given, and its Undo — whose click asks Undo of the plaque", () => {
    act(() => channel.show(PLAQUE));
    expect(region()[0].textContent).toBe("lead + others ·Undo");
    expect([...buttons()].map((button) => button.textContent)).toEqual(["Undo"]);
    expect(onUndo).not.toHaveBeenCalled();
    act(() => buttons()[0].click());
    expect(onUndo).toHaveBeenCalledExactlyOnceWith(PLAQUE);
  });

  it("takes no focus on a press of the plaque's Undo: the keyboard stays where it was", () => {
    act(() => channel.show(PLAQUE));
    const press = new MouseEvent("mousedown", { bubbles: true, cancelable: true });
    act(() => {
      buttons()[0].dispatchEvent(press);
    });
    expect(press.defaultPrevented).toBe(true);
  });

  it("goes quiet once the hint's time is up, the live region still there", () => {
    act(() => channel.show(HINT));
    act(() => {
      vi.advanceTimersByTime(HINT_SHOWN_MS);
    });
    expect(region()).toHaveLength(1);
    expect(region()[0].textContent).toBe("");
  });
});

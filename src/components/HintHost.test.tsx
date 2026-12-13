// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createHintChannel, type HintChannel } from "../app/testing";
import { HINT_SHOWN_MS, hintText, type Hint } from "../presentation/hints";
import { HintHost } from "./HintHost";

const HINT: Hint = { kind: "stageFailed", fault: { kind: "unreachable" } };

describe("HintHost", () => {
  let root: Root;
  let channel: HintChannel;
  beforeEach(() => {
    vi.useFakeTimers();
    document.body.innerHTML = "";
    channel = createHintChannel();
    root = createRoot(document.body.appendChild(document.createElement("div")));
    act(() => root.render(createElement(HintHost, { channel })));
  });
  afterEach(() => {
    act(() => root.unmount());
    channel.dispose();
    vi.useRealTimers();
  });

  const region = () => document.querySelectorAll('[role="status"]');

  it("stands as an empty live region while no hint is shown", () => {
    expect(region()).toHaveLength(1);
    expect(region()[0].textContent).toBe("");
  });

  it("says the hint shown in it, in the hint's words", () => {
    act(() => channel.show(HINT));
    expect(region()[0].textContent).toBe(hintText(HINT));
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

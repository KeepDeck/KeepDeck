import { afterEach, describe, expect, it, vi } from "vitest";
import { clearOverlayCover, overlayOwners, setOverlayCover, subscribeOverlayCover } from "./overlayCover";

afterEach(() => {
  clearOverlayCover("p");
  clearOverlayCover("q");
});

describe("overlayCover", () => {
  it("reports a change of owners even when the deck stays covered", () => {
    expect(overlayOwners()).toEqual([]);
    setOverlayCover("p", "diff", true);
    expect(overlayOwners()).toEqual(["p"]);
    setOverlayCover("q", "viewer", true);
    expect(overlayOwners()).toEqual(["p", "q"]);
    setOverlayCover("p", "diff", false);
    expect(overlayOwners()).toEqual(["q"]);
    setOverlayCover("q", "viewer", false);
    expect(overlayOwners()).toEqual([]);
  });

  it("publishes only on the first and last overlay of an owner", () => {
    const listener = vi.fn();
    const unsubscribe = subscribeOverlayCover(listener);
    setOverlayCover("p", "diff", true);
    const first = overlayOwners();
    setOverlayCover("p", "diff", true);
    setOverlayCover("p", "viewer", true);
    setOverlayCover("p", "diff", false);
    expect(overlayOwners()).toBe(first);
    expect(listener).toHaveBeenCalledTimes(1);
    setOverlayCover("p", "viewer", false);
    expect(listener).toHaveBeenCalledTimes(2);
    unsubscribe();
  });

  it("forgets every overlay of a retired plugin", () => {
    setOverlayCover("p", "diff", true);
    setOverlayCover("p", "viewer", true);
    setOverlayCover("q", "viewer", true);
    clearOverlayCover("p");
    expect(overlayOwners()).toEqual(["q"]);
    clearOverlayCover("q");
    expect(overlayOwners()).toEqual([]);
  });
});

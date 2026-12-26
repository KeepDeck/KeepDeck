// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { Tooltip } from "./Tooltip";
import { present } from "@keepdeck/plugin-api/testing";
import { elementOf } from "../testing/values.test-support";

let root: Root;
afterEach(() => act(() => root.unmount()));

function render(extra: Record<string, unknown> = {}) {
  const host = document.createElement("div");
  document.body.appendChild(host);
  root = createRoot(host);
  act(() =>
    root.render(
      createElement(Tooltip, {
        tip: "the detail card",
        children: "the anchor",
        ...extra,
      }),
    ),
  );
  return host;
}

const over = (target: Element, type: string) =>
  act(() => {
    target.dispatchEvent(new MouseEvent(type, { bubbles: true }));
  });

describe("Tooltip", () => {
  it("shows the tip while hovered, hides it after", () => {
    const host = render();
    const anchor = present(host.querySelector(".kd-tip__anchor"), "the tooltip anchor");
    expect(document.querySelector('[role="tooltip"]')).toBeNull();
    over(anchor, "mouseover");
    // Portaled to the BODY — a scrolling ancestor must never clip it.
    const tip = present(document.querySelector('[role="tooltip"]'), "the tooltip");
    expect(tip.parentElement).toBe(document.body);
    expect(tip.textContent).toBe("the detail card");
    over(anchor, "mouseout");
    expect(document.querySelector('[role="tooltip"]')).toBeNull();
  });

  it("gets out of the way when the anchor is pressed", () => {
    // The failure this exists for: a menu button's own menu came up BEHIND
    // its explanation. The pointer has not moved, so nothing else was going
    // to dismiss the card, and it covered the thing the press had just asked
    // for.
    const host = render();
    const anchor = present(host.querySelector(".kd-tip__anchor"), "the tooltip anchor");
    over(anchor, "mouseover");
    expect(document.querySelector('[role="tooltip"]')).not.toBeNull();
    act(() => {
      anchor.dispatchEvent(new MouseEvent("pointerdown", { bubbles: true }));
    });
    expect(document.querySelector('[role="tooltip"]')).toBeNull();
  });

  it("keeps ONE tip open — a second anchor steals the spotlight", () => {
    const host = document.createElement("div");
    document.body.appendChild(host);
    root = createRoot(host);
    act(() =>
      root.render(
        createElement(
          "div",
          null,
          createElement(Tooltip, { tip: "first", children: "a" }),
          createElement(Tooltip, { tip: "second", children: "b" }),
        ),
      ),
    );
    const anchors = host.querySelectorAll(".kd-tip__anchor");
    over(anchors[0], "mouseover");
    over(anchors[1], "mouseover"); // the first never saw a mouseout
    const tips = document.querySelectorAll('[role="tooltip"]');
    expect(tips).toHaveLength(1);
    expect(tips[0].textContent).toBe("second");
  });

  it("is not asked for by a pointer that carries something, and is once it comes with nothing", () => {
    const anchor = present(render().querySelector(".kd-tip__anchor"), "the tooltip anchor");
    act(() => void anchor.dispatchEvent(new MouseEvent("mouseover", { bubbles: true, buttons: 1 })));
    expect(document.querySelector('[role="tooltip"]')).toBeNull();
    over(anchor, "mouseout");
    over(anchor, "mouseover");
    expect(document.querySelector('[role="tooltip"]')).not.toBeNull();
  });

  it("goes when its anchor is moved away or hidden under a still pointer, and stays when it shifts in its line", () => {
    const host = render();
    const again = () => act(() => root.render(createElement(Tooltip, { tip: "the detail card", children: "the anchor" })));
    const anchor = elementOf(host, ".kd-tip__anchor", HTMLElement);
    const at = vi.spyOn(anchor, "getBoundingClientRect");
    for (const [now, stays] of [[new DOMRect(420, 60, 100, 20), true], [new DOMRect(400, 350, 100, 20), false], [new DOMRect(0, 0, 0, 0), false]] as const) {
      at.mockReturnValue(new DOMRect(400, 60, 100, 20));
      over(anchor, "mouseover");
      at.mockReturnValue(now);
      again();
      expect(document.querySelector('[role="tooltip"]') !== null).toBe(stays);
      over(anchor, "mouseout");
    }
  });

  it("closes the cursor's tip when the page scrolls under it — it does not ride along", () => {
    const host = render();
    const anchor = present(host.querySelector(".kd-tip__anchor"), "the tooltip anchor");
    over(anchor, "mouseover");
    expect(document.querySelector('[role="tooltip"]')).not.toBeNull();
    act(() => window.dispatchEvent(new Event("scroll")));
    expect(document.querySelector('[role="tooltip"]')).toBeNull();
    // A dialog's own scroller does not bubble its scroll: caught all the same.
    over(anchor, "mouseover");
    expect(document.querySelector('[role="tooltip"]')).not.toBeNull();
    act(() => host.dispatchEvent(new Event("scroll", { bubbles: false })));
    expect(document.querySelector('[role="tooltip"]')).toBeNull();
  });

  it("cancels the cursor's pending tip when the page scrolls before it opens", () => {
    vi.useFakeTimers();
    try {
      const host = render({ delayMs: 450 });
      const anchor = present(host.querySelector(".kd-tip__anchor"), "the tooltip anchor");
      over(anchor, "mouseover");
      act(() => window.dispatchEvent(new Event("scroll")));
      act(() => vi.advanceTimersByTime(500));
      expect(document.querySelector('[role="tooltip"]')).toBeNull();
    } finally {
      vi.useRealTimers();
    }
  });

  it("keeps a focus-held tip through a scroll — the keyboard has not left", () => {
    const host = render({ focusable: true });
    const anchor = elementOf(host, ".kd-tip__anchor", HTMLElement);
    act(() => anchor.focus());
    over(anchor, "mouseover");
    act(() => window.dispatchEvent(new Event("scroll")));
    expect(document.querySelector('[role="tooltip"]')).not.toBeNull();
    act(() => anchor.blur());
  });

  it("lets focus hold the tip through a brushing cursor", () => {
    const host = render({ focusable: true });
    const anchor = elementOf(host, ".kd-tip__anchor", HTMLElement);
    act(() => anchor.focus());
    expect(document.querySelector('[role="tooltip"]')).not.toBeNull();
    over(anchor, "mouseover");
    over(anchor, "mouseout"); // the mouse leaves, the FOCUS stays
    expect(document.querySelector('[role="tooltip"]')).not.toBeNull();
    act(() => anchor.blur());
    expect(document.querySelector('[role="tooltip"]')).toBeNull();
  });

  describe("held: a card the pointer may go to", () => {
    /** The anchor, its card open; the timers are the test's. */
    function held(tip: unknown = createElement("button", { type: "button", id: "in-card" }, "press")) {
      const host = render({ hold: true, tip });
      const anchor = present(host.querySelector(".kd-tip__anchor"), "the tooltip anchor");
      over(anchor, "mouseover");
      return { host, anchor };
    }
    const card = () => document.querySelector(".kd-tip");
    /** The pointer goes from one element to another, as a browser tells it. */
    const moves = (from: Element, to: Element | null) =>
      act(() => {
        from.dispatchEvent(new MouseEvent("mouseout", { bubbles: true, relatedTarget: to }));
        to?.dispatchEvent(new MouseEvent("mouseover", { bubbles: true, relatedTarget: from }));
      });
    const waits = (ms: number) => act(() => void vi.advanceTimersByTime(ms));
    const elsewhere = () => document.body.appendChild(document.createElement("p"));

    beforeEach(() => void vi.useFakeTimers());
    afterEach(() => void vi.useRealTimers());

    it("goes 200 ms after the pointer left, though it goes on over other things", () => {
      const { anchor } = held();
      const [one, other] = [elsewhere(), elsewhere()];
      moves(anchor, one);
      waits(150);
      expect(card()).not.toBeNull();
      moves(one, other);
      waits(49);
      expect(card()).not.toBeNull();
      waits(1);
      expect(card()).toBeNull();
    });

    it("goes as well when the pointer is thrown out of the window", () => {
      const { anchor } = held();
      moves(anchor, null);
      waits(200);
      expect(card()).toBeNull();
    });

    it("stays on the way to the card and while the pointer is in it, and goes once it leaves the card", () => {
      const { anchor } = held();
      const between = elsewhere();
      const inCard = present(document.querySelector("#in-card"), "the button in the card");
      moves(anchor, between);
      waits(150);
      moves(between, inCard);
      waits(5000);
      expect(card()).not.toBeNull();
      moves(inCard, between);
      waits(200);
      expect(card()).toBeNull();
    });

    it("lets a press in it arrive, and goes with the click", () => {
      const pressed = vi.fn();
      held(createElement("button", { type: "button", id: "in-card", onClick: pressed }, "press"));
      const inCard = elementOf(document, "#in-card", HTMLButtonElement);
      act(() => void inCard.dispatchEvent(new MouseEvent("pointerdown", { bubbles: true })));
      expect(card()).not.toBeNull();
      act(() => inCard.click());
      expect(pressed).toHaveBeenCalledOnce();
      expect(card()).toBeNull();
    });

    it("takes Escape for itself, and any other key closes it and goes on", () => {
      const { anchor } = held();
      const under = vi.fn();
      window.addEventListener("keydown", under);
      const press = (key: string) => act(() => void document.body.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true })));
      press("Escape");
      expect(card()).toBeNull();
      expect(under).not.toHaveBeenCalled();
      press("Escape");
      expect(under).toHaveBeenCalledOnce();
      moves(anchor, null);
      over(anchor, "mouseover");
      expect(card()).not.toBeNull();
      // A modifier alone is the start of a shortcut, a screenshot's too.
      for (const key of ["Meta", "Shift", "Alt", "Control"]) press(key);
      expect(card()).not.toBeNull();
      press("k");
      expect(card()).toBeNull();
      expect(under).toHaveBeenCalledTimes(6);
      window.removeEventListener("keydown", under);
    });

    it("does not come up over what a key opened while it was awaited", () => {
      const host = render({ hold: true, delayMs: 400 });
      over(present(host.querySelector(".kd-tip__anchor"), "the tooltip anchor"), "mouseover");
      act(() => void document.body.dispatchEvent(new KeyboardEvent("keydown", { key: "k", metaKey: true, bubbles: true })));
      waits(1000);
      expect(card()).toBeNull();
    });

    it("goes at once when the page scrolls, and not at a scroll of its own", () => {
      const { host } = held();
      act(() => void present(card(), "the card").dispatchEvent(new Event("scroll")));
      expect(card()).not.toBeNull();
      act(() => void host.dispatchEvent(new Event("scroll")));
      expect(card()).toBeNull();
    });

    it("keeps a press in it from what its anchor stands in, and from the keyboard", () => {
      const heard = vi.fn();
      const host = document.body.appendChild(document.createElement("div"));
      root = createRoot(host);
      const all = { onPointerDown: heard, onMouseDown: heard, onClick: heard, onContextMenu: heard };
      act(() => root.render(createElement("div", all, createElement(Tooltip, { hold: true, tip: "words", children: "the anchor" }))));
      over(present(host.querySelector(".kd-tip__anchor"), "the tooltip anchor"), "mouseover");
      const down = new MouseEvent("mousedown", { bubbles: true, cancelable: true });
      act(() => {
        for (const event of [new PointerEvent("pointerdown", { bubbles: true }), down, new MouseEvent("contextmenu", { bubbles: true }), new MouseEvent("click", { bubbles: true })]) present(card(), "the card").dispatchEvent(event);
      });
      expect([heard.mock.calls.length, down.defaultPrevented]).toEqual([0, true]);
    });

    describe("with a button that opens it", () => {
      const NAMES = ["one", "two", "three"];
      const rows = (names: readonly string[]) => createElement("div", null, names.map((name) => createElement("button", { key: name, type: "button" }, name)));
      /** The anchor: another button, then the opener. `shows` renders it with
       * these in the card, or with no card and no opener. */
      function withOpener() {
        const host = document.body.appendChild(document.createElement("div"));
        root = createRoot(host);
        const shows = (names: readonly string[] | null) =>
          act(() =>
            root.render(
              createElement(Tooltip, {
                hold: true,
                tip: names && rows(names),
                children: (opener) => [createElement("button", { key: "first", id: "first", type: "button" }, "first"), names && createElement("button", { key: "opener", id: "opener", type: "button", ...opener }, "+2")],
              }),
            ),
          );
        shows(NAMES);
        return { host, shows, opener: elementOf(host, "#opener", HTMLButtonElement) };
      }
      const on = () => document.activeElement?.textContent;
      const press = (key: string, init: KeyboardEventInit = {}) => {
        const event = new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, ...init });
        act(() => void (document.activeElement ?? document.body).dispatchEvent(event));
        return event;
      };
      /** A press as the pointer makes it: it counts its clicks. */
      const clicks = (target: Element) =>
        act(() => {
          target.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true }));
          target.dispatchEvent(new MouseEvent("click", { bubbles: true, detail: 1 }));
        });

      it("opens at the pointer's press, the keyboard where it was, and a press with it up leaves it up", () => {
        const { opener } = withOpener();
        const typing = document.body.appendChild(document.createElement("input"));
        typing.focus();
        expect(opener.getAttribute("aria-expanded")).toBe("false");
        clicks(opener);
        expect([card() !== null, opener.getAttribute("aria-expanded"), document.activeElement === typing]).toEqual([true, "true", true]);
        act(() => void opener.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true })));
        expect(card(), "between the press and its click").not.toBeNull();
        clicks(opener);
        expect(card()).not.toBeNull();
        // A press that opens a menu instead takes it away.
        act(() => void opener.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, button: 2 })));
        expect(card()).toBeNull();
      });

      it("by a key takes the keyboard in, the arrows and Tab walk it round, and Escape puts it back on the button", () => {
        const { opener } = withOpener();
        opener.focus();
        act(() => opener.click());
        const walked = [on()];
        for (const [key, init] of [["ArrowDown"], ["Tab"], ["Tab"], ["Tab", { shiftKey: true }], ["Home"], ["ArrowUp"]] as const) {
          press(key, init);
          walked.push(on());
        }
        expect(walked).toEqual(["one", "two", "three", "one", "three", "one", "three"]);
        // The pointer passing by takes nothing from the keyboard.
        moves(opener, elsewhere());
        waits(1000);
        expect(card()).not.toBeNull();
        expect(press("Escape").defaultPrevented).toBe(true);
        expect([card(), document.activeElement === opener]).toEqual([null, true]);
      });

      it("goes once the person goes elsewhere, and does not call the keyboard back", () => {
        const { opener } = withOpener();
        const other = document.body.appendChild(document.createElement("input"));
        act(() => opener.click());
        act(() => other.focus());
        expect([card(), document.activeElement === other]).toEqual([null, true]);
      });

      it("goes with its last word, the keyboard on what the anchor still holds, and does not come up again by itself", () => {
        const { host, shows, opener } = withOpener();
        act(() => opener.click());
        shows(null);
        expect([card(), document.activeElement === host.querySelector("#first")]).toEqual([null, true]);
        shows(NAMES);
        expect(card()).toBeNull();
      });
    });
  });
});

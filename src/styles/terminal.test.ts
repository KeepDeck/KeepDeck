// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import { appCss, readStyles, ruleBody } from "./testSupport";

/**
 * What a background workspace costs, read off the shipped cascade: it stays
 * laid out, and nothing in it animates.
 */
const LAYER = (hidden: boolean) => `
  <main class="deck__workspace${hidden ? " deck__workspace--hidden" : ""}">
    <span class="pane__status pane__status--working">Working</span>
  </main>
`;

let sheet: HTMLStyleElement;

beforeEach(() => {
  sheet = document.createElement("style");
  sheet.textContent = appCss;
  document.head.append(sheet);
});

afterEach(() => {
  sheet.remove();
  document.body.innerHTML = "";
});

function render(hidden: boolean) {
  document.body.innerHTML = LAYER(hidden);
  const at = (selector: string) =>
    getComputedStyle(present(document.querySelector<HTMLElement>(selector), selector));
  return {
    layer: at(".deck__workspace"),
    status: at(".pane__status--working"),
  };
}

describe("a background workspace", () => {
  it("stays laid out, so the terminals in it keep the size they would show at", () => {
    const { layer } = render(true);
    expect(layer.visibility).toBe("hidden");
    expect(layer.display).not.toBe("none");
  });

  it("pauses every animation in it, and only in it", () => {
    expect(render(true).status.animationPlayState).toBe("paused");
    expect(render(false).status.animationPlayState).not.toBe("paused");
  });

  it("pauses even an animation set by a more specific shorthand", () => {
    // Every status animation is an `animation:` shorthand, some on two-class
    // selectors (`.minimized.minimized--frame-working`), and a shorthand
    // resets the play state. happy-dom does not expand the shorthand, so that
    // reset cannot be observed above; the declaration has to win by itself.
    const pause = ruleBody(
      readStyles("deck.css"),
      ".deck__workspace--hidden *,\n.deck__workspace--hidden *::before,\n.deck__workspace--hidden *::after",
    );
    expect(pause["animation-play-state"]).toBe("paused !important");
  });
});

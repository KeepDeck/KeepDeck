// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import { appCss } from "./testSupport";

/**
 * The page's half of a native terminal, read off the shipped cascade: the hole
 * the display draws under, and the epoch marker it reads the page's layout by.
 */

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

/** A box that paints nothing — as happy-dom spells it: an unset colour reads
 *  "", a cleared one `none`. */
const paintsNothing = (style: CSSStyleDeclaration) =>
  ["", "none", "transparent"].includes(style.backgroundColor) &&
  ["", "none", "initial"].includes(style.backgroundImage);

const styleOf = (selector: string) =>
  getComputedStyle(present(document.querySelector<HTMLElement>(selector), selector));

describe("the terminal hole", () => {
  beforeEach(() => {
    document.body.innerHTML = `
      <div class="pane__body">
        <div class="terminal-hole"><textarea class="terminal-hole__input"></textarea></div>
      </div>
    `;
  });

  it("takes what the pane's body leaves, in its flow, and paints nothing", () => {
    // In flow, not laid over the body: a strip below it in the same flow must
    // end the terminal above itself, not cover its last lines.
    const hole = styleOf(".terminal-hole");
    expect(hole.position).toBe("relative");
    expect(hole.flexGrow).toBe("1");
    expect([hole.minWidth, hole.minHeight].map(Number.parseFloat)).toEqual([0, 0]);
    expect(paintsNothing(hole)).toBe(true);
  });

  it("keeps its input out of the hole's flow and out of sight", () => {
    const input = styleOf(".terminal-hole__input");
    expect(input.position).toBe("absolute");
    expect([input.width, input.height]).toEqual(["1px", "1px"]);
    expect(input.opacity).toBe("0");
    expect(input.resize).toBe("none");
  });
});

describe("the epoch marker", () => {
  it("sits at the viewport's origin on a layer of its own, and takes no pointer", () => {
    // The display looks for it at the origin and reads the epoch off its
    // transform; a layer of its own is what puts it in the tree it reads.
    document.body.innerHTML = `<div class="terminal-marker"></div>`;
    const marker = styleOf(".terminal-marker");
    expect(marker.position).toBe("fixed");
    expect([marker.left, marker.top]).toEqual(["0px", "0px"]);
    expect(marker.willChange).toBe("transform");
    expect(marker.pointerEvents).toBe("none");
  });
});

// @vitest-environment happy-dom
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import { appCss, readStyles, ruleBody, STYLES_DIR } from "./testSupport";

/**
 * The page's half of a native terminal, read off the shipped cascade: the hole
 * the display draws under, the epoch marker it reads the page's layout by, and
 * the page seen through down to the holes once the display shows below it.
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

/** The page's own first paint (index.html's inline style), which the shipped
 *  sheets have to beat on the body — mounted after them, so only specificity
 *  can. */
const PAGE_STYLE = present(
  /<style>([\s\S]*?)<\/style>/.exec(readFileSync(join(STYLES_DIR, "..", "..", "index.html"), "utf8")),
  "index.html's inline style",
)[1];

/** The path from the root to a hole as App.tsx, DeckStage.tsx and AgentPane.tsx
 *  nest it, with what sits beside it: the exit strip under the hole, the
 *  workspace strip and the bar, a pane on xterm, a stopped pane's card, the
 *  dock. */
const DECK = `
  <div id="root">
    <div class="deck">
      <nav class="strip"></nav>
      <div class="deck__main">
        <header class="deck__bar"></header>
        <div class="deck__body">
          <div class="deck__stage">
            <main class="deck__workspace">
              <div class="deck__gridwrap">
                <div class="deck__grid">
                  <section class="pane" id="holed">
                    <header class="pane__bar"></header>
                    <div class="pane__body">
                      <div class="terminal-hole"><textarea class="terminal-hole__input"></textarea></div>
                      <div class="pane__exit" role="status"></div>
                    </div>
                  </section>
                  <section class="pane pane--frame-selected" id="selected">
                    <header class="pane__bar"></header>
                    <div class="pane__body"><div class="terminal-pane"></div></div>
                  </section>
                  <section class="pane pane--idle" id="stopped">
                    <header class="pane__bar">
                      <div class="pane__identity"></div>
                      <div class="pane__actions"></div>
                    </header>
                    <div class="pane__body"><div class="pane__card"></div></div>
                  </section>
                </div>
              </div>
            </main>
          </div>
          <aside class="dock"></aside>
        </div>
      </div>
    </div>
  </div>
`;

/** Every box from the root to the hole. */
const CHAIN = [
  "html",
  "body",
  "#root",
  ".deck",
  ".deck__main",
  ".deck__body",
  ".deck__stage",
  ".deck__workspace",
  ".deck__gridwrap",
  ".deck__grid",
  "#holed",
  "#holed .pane__body",
  ".terminal-hole",
];

const token = (name: string) =>
  present(new RegExp(`${name}:\\s*([^;]+);`).exec(readStyles("tokens.css")), name)[1];

describe("the page over the terminals", () => {
  let page: HTMLStyleElement;

  beforeEach(() => {
    page = document.createElement("style");
    page.textContent = PAGE_STYLE;
    document.head.append(page);
    document.body.innerHTML = DECK;
  });

  afterEach(() => {
    page.remove();
    delete document.documentElement.dataset.terminals;
  });

  /** The display has said it shows below the page (terminalSurface.ts). */
  const showBelow = () => {
    document.documentElement.dataset.terminals = "below";
  };

  it("paints nothing from the root to a hole once the terminals show below it", () => {
    showBelow();
    expect(CHAIN.filter((selector) => !paintsNothing(styleOf(selector)))).toEqual([]);
  });

  it("stays opaque while nothing shows below it", () => {
    // An opaque WKWebView under a page that paints nothing would show white:
    // until the display says so, the page paints as it always did.
    const at = styleOf;
    const canvas = token("--kd-canvas");
    expect(at("html").backgroundColor).toBe(canvas);
    expect(at("body").backgroundColor).toBe(canvas);
    expect(at(".deck").backgroundColor).toBe(canvas);
    expect(at(".deck__grid").backgroundColor).toBe(canvas);
    expect(at("#holed").backgroundColor).toBe(token("--kd-tile"));
  });

  it("keeps what is not a hole painted, so the window looks the same", () => {
    showBelow();
    const at = styleOf;
    const tile = token("--kd-tile");
    // The pane's header and rim are the tile the pane no longer paints under them.
    expect(at("#holed .pane__bar").backgroundColor).toBe(tile);
    expect(at("#holed").borderTopColor).toBe(tile);
    // The selected ring is opaque — over the canvas a see-through one would
    // come out darker than on the tile it was drawn for.
    expect(at("#selected").borderTopColor).toBe(token("--kd-ring"));
    expect(at("#selected").borderTopColor).toMatch(/^#[0-9a-f]{6}$/i);
    // A stopped pane dims what its header holds, not the header's tile —
    // dimmed whole, the tile would turn to the canvas behind it.
    expect(Number(at("#stopped .pane__bar").opacity || 1)).toBe(1);
    expect(at("#stopped .pane__identity").opacity).toBe("0.55");
    expect(at("#stopped .pane__actions").opacity).toBe("0.55");
    // Bodies that are not holes, the exit strip under a hole, and the chrome
    // around the stage.
    expect(at(".pane__exit").backgroundColor).toBe(tile);
    expect(at(".terminal-pane").backgroundColor).toBe(tile);
    expect(at(".pane__card").backgroundColor).toBe(tile);
    expect(at(".deck__bar").backgroundColor).toBe(token("--kd-canvas"));
    expect(at(".strip").backgroundColor).toBe(token("--kd-strip"));
    expect(at(".dock").backgroundColor).toBe(token("--kd-float"));
  });
});

describe("the pane's rim over the terminals", () => {
  it("glows toward the tile, its own base, not toward what shows under it", () => {
    // A trough mixed toward transparent shows what is under the rim: the
    // canvas, while the pane paints nothing under it. Mixed toward the
    // pane's rim base, it is the trough it was on the tile.
    const troughs = [...readStyles("status.css").matchAll(/@keyframes (status-frame-[\w-]+)\s*\{\s*50%\s*\{\s*border-color:\s*([^;]+);/g)].map(
      ([, name, colour]) => [name, colour] as const,
    );
    expect(troughs.map(([name]) => name)).toEqual(["status-frame-breathe", "status-frame-working", "status-frame-pulse"]);
    for (const [name, colour] of troughs) expect(colour, name).toMatch(/, var\(--kd-rim-base, transparent\)\)$/);
    expect(ruleBody(readStyles("pane.css"), ".pane")["--kd-rim-base"]).toBe("var(--kd-tile)");
  });
});

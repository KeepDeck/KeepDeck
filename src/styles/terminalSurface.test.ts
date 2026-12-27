// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import { appCss, pageCss, paintsNothing, readStyles, ruleBody } from "./testSupport";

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

  it("keeps its input out of the hole's flow, out of sight and out of the pointer's way", () => {
    const input = styleOf(".terminal-hole__input");
    expect(input.position).toBe("absolute");
    expect([input.width, input.height]).toEqual(["1px", "1px"]);
    expect(input.opacity).toBe("0");
    expect(input.resize).toBe("none");
    // Sized to the caret's cell, it would show its own text cursor there.
    expect(input.pointerEvents).toBe("none");
  });
});

describe("the find bar", () => {
  it("floats over the terminal's top right, out of the pane body's flow, so it takes no rows from the hole", () => {
    // In flow, each opening and closing would resize the terminal.
    document.body.innerHTML = `
      <div class="pane__body">
        <div class="terminal-hole"></div>
        <div class="find-bar"></div>
      </div>
    `;
    const bar = styleOf(".find-bar");
    expect(bar.position).toBe("absolute");
    expect([bar.top, bar.right]).toEqual(["10px", "20px"]);
    expect(ruleBody(readStyles("terminal.css"), ".find-bar").width).toBe("min(500px, calc(100% - 40px))");
    expect(styleOf(".pane__body").position).toBe("relative");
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

/** The deck's boxes by their classes, as App.tsx, DeckStage.tsx and
 *  AgentPane.tsx nest them, with what sits beside the hole: the exit strip
 *  under it, the workspace strip and the bar, a selected pane whose body is
 *  no hole, a stopped pane's card, the dock. That the real tree paints nothing from a
 *  pane's body up to the root is DeckStage.test.tsx's, on the tree itself. */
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
                    <div class="pane__body"></div>
                  </section>
                  <section class="pane pane--idle" id="stopped">
                    <header class="pane__bar">
                      <div class="pane__identity"><span class="pane__status pane__status--stopped"></span><span class="pane__title"></span></div>
                      <div class="pane__actions"></div>
                    </header>
                    <div class="pane__body"><div class="pane__card"></div></div>
                  </section>
                </div>
              </div>
            </main>
          </div>
          <aside class="dock dock--floating"><div class="dock__floor"></div><div class="dock__tabs"></div><div class="dock__body"></div></aside>
        </div>
      </div>
    </div>
  </div>
`;

const token = (name: string) =>
  present(new RegExp(`${name}:\\s*([^;]+);`).exec(readStyles("tokens.css")), name)[1];

describe("the page over the terminals", () => {
  let page: HTMLStyleElement;

  beforeEach(() => {
    page = document.createElement("style");
    page.textContent = pageCss;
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
    // dimmed whole, the tile would turn to the canvas behind it. Nor the dot,
    // whose ring says the agent does not run.
    for (const whole of [".pane__bar", ".pane__identity", ".pane__status"]) expect(Number(at(`#stopped ${whole}`).opacity || 1), whole).toBe(1);
    expect(at("#stopped .pane__title").opacity).toBe("0.55");
    expect(at("#stopped .pane__actions").opacity).toBe("0.55");
    // Bodies that are not holes, the exit strip under a hole, and the chrome
    // around the stage.
    expect(at(".pane__exit").backgroundColor).toBe(tile);
    expect(at(".pane__card").backgroundColor).toBe(tile);
    expect(at(".deck__bar").backgroundColor).toBe(token("--kd-canvas"));
    expect(at(".strip").backgroundColor).toBe(token("--kd-strip"));
    // The dock paints its surface on its floor, which the surface cuts
    // where a terminal shows in the dock: the dock itself paints nothing.
    expect(paintsNothing(at(".dock"))).toBe(true);
    expect(at(".dock__floor").backgroundColor).toBe(token("--kd-float"));
    // Laid over the dock's box, under the tabs and the bodies: positioned,
    // they paint over it by tree order.
    expect(at(".dock").position).toBe("absolute");
    expect(at(".dock__floor").position).toBe("absolute");
    expect(at(".dock__floor").pointerEvents).toBe("none");
    expect([at(".dock__tabs").position, at(".dock__body").position]).toEqual(["relative", "relative"]);
  });

  it("keeps the stage and terminal holes stationary when focus enters a sliding dock", () => {
    // The moving panel extends beyond the right edge. Its controls can
    // receive focus before it settles, while the bar is outside the stage.
    expect(styleOf(".deck__body").overflowX).toBe("clip");
    // `hidden` clips too, but leaves a scroll container: a terminal's input
    // stands at its caret, and typing there past the body's edge would
    // scroll the body, and the hole with it. Only `clip` clips without
    // scrolling.
    expect(styleOf(".dock__body").overflow).toBe("clip");
  });
});

describe("the scrims over the terminals", () => {
  // The surface blurs the terminals by the radius each scrim shown computes
  // its backdrop filter at (presentation/terminal/covers.ts): one token both
  // scrims blur the page by, so the terminals blur as the page does.
  it("blur the page by one token", () => {
    expect(token("--kd-scrim-blur")).toBe("2px");
    for (const [file, selector] of [
      ["overlay.css", ".modal-overlay"],
      ["peek.css", ".peek"],
    ] as const) {
      const rule = ruleBody(readStyles(file), selector);
      expect(rule["backdrop-filter"], selector).toBe("blur(var(--kd-scrim-blur))");
      expect(rule["-webkit-backdrop-filter"], selector).toBe("blur(var(--kd-scrim-blur))");
    }
  });

  it("each compute the token's blur, as the surface reads it", () => {
    document.body.innerHTML = `<div class="modal-overlay"></div><div class="peek"></div>`;
    for (const selector of [".modal-overlay", ".peek"]) {
      for (const filter of ["-webkit-backdrop-filter", "backdrop-filter"]) expect(styleOf(selector).getPropertyValue(filter), `${selector} ${filter}`).toBe("blur(2px)");
    }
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

it("styles dock terminal actions without the system button fill", () => {
  const action = ruleBody(readStyles("terminal.css"), ".kd-terminal-caption__action");
  expect(action.background).toBe("transparent");
  expect(action.border).toBe("0");
});

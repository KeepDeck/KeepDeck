import { describe, expect, it } from "vitest";
import { px, readStyles, ruleBody } from "./testSupport";
import { STRIP_MOTION_MS } from "../ui/stripTeamsMotion";
import { SHELL_HEIGHT, SHELL_WIDTH } from "../app/windowPhase";
import { present } from "@keepdeck/plugin-api/testing";

const deck = readStyles("deck.css");

describe("the shell", () => {
  it("stands in the size the window's phase sets on the root, and follows the viewport without it", () => {
    // Without the variables, as before them: the width of the page, the
    // height of the viewport.
    expect(ruleBody(deck, ".deck")).toMatchObject({
      width: `var(${SHELL_WIDTH}, auto)`,
      height: `var(${SHELL_HEIGHT}, 100vh)`,
    });
  });
});

describe("the bar's team", () => {
  it("sheds the branch before the name when the window narrows", () => {
    // Identity first, qualifiers last. A chip does not yield (chip.css), so
    // while the branch is in the row the NAME absorbs every missing pixel.
    // The branch is also the copy the deck can spare: every pane header on
    // the stage works on it.
    const narrow = deck.indexOf("@container deck-bar (max-width: 1100px)");
    expect(narrow, "the branch sheds at no width").toBeGreaterThan(-1);
    expect(ruleBody(deck, ".deck__team-branch", narrow).display).toBe("none");

    // The name has no such rung: it is what the bar exists to say.
    expect(ruleBody(deck, ".deck__team-name").display).toBeUndefined();
  });
});

describe("the bar at the window's floor", () => {
  it("never squeezes the controls: the right zone floors at its content, the words take the rest", () => {
    // At 800px with the team list open the bar has ~550px. Equal `1fr`
    // zones would halve that and push buttons off the edge; the right
    // zone's floor is its content, and only the left — words, which
    // ellipsize — may shrink to nothing.
    const [left, centre, right] = ruleBody(deck, ".deck__bar")["grid-template-columns"].split(/\s+(?![^(]*\))/);
    expect(left).toBe("minmax(0, 1fr)");
    expect(centre).toBe("auto");
    expect(right).toBe("minmax(max-content, 1fr)");
    expect(ruleBody(deck, ".deck__bar-left")["min-width"]).toBe("0");
  });
});

describe("the bar's rungs", () => {
  it("answer to the bar's own width, which the team list changes, never the window's", () => {
    // The same window leaves the bar ~200px less with the list open; a rung
    // keyed to the window sheds too late there and too early without it.
    expect(ruleBody(deck, ".deck__bar").container).toBe("deck-bar / inline-size");
    const usage = readStyles("usage.css");
    for (const css of [deck, usage]) {
      expect(css).not.toMatch(/@media[^{]*max-width/);
    }
    expect(usage).toMatch(/@container deck-bar \(max-width: 700px\)\s*\{\s*\.usage-chip \.usage-window__value/);
  });
});

describe("the usage chips", () => {
  it("sit flush: a chip's own padding is the only space between two accounts", () => {
    const usage = readStyles("usage.css");
    expect(ruleBody(usage, ".usage").gap).toBeUndefined();
    expect(ruleBody(usage, ".usage-chip").padding).toBe("0 7px");
  });

  it("centre each agent's mark in its ring, free of any line box", () => {
    // An inline svg sits on the font's baseline and drifts by its descent.
    const ring = readStyles("progressRing.css");
    expect(ruleBody(ring, ".progress-ring")).toMatchObject({ display: "inline-grid", "place-items": "center" });
    expect(ruleBody(ring, ".progress-ring__mark")).toMatchObject({
      display: "grid",
      "place-items": "center",
      "line-height": "0",
    });
    expect(ruleBody(ring, ".progress-ring__mark svg").display).toBe("block");
  });

  it("centre on whole pixels: the mark fills its box, and ring minus box is even", () => {
    // A half-pixel offset rounds one way or the other per mark — the eye
    // reads that as a mark sitting off-centre.
    const ring = readStyles("progressRing.css");
    const size = (sel: string, prop: string) => px(ruleBody(ring, sel)[prop]);
    for (const prop of ["width", "height"]) {
      const outer = size(".progress-ring", prop);
      const box = size(".progress-ring__mark", prop);
      expect(size(".progress-ring__mark svg", prop), prop).toBe(box);
      expect((outer - box) % 2, prop).toBe(0);
      expect(Number.isInteger(outer) && Number.isInteger(box), prop).toBe(true);
    }
  });

  it("move a ring to a new reading instead of jumping to it", () => {
    // A custom property animates only once registered with a type; it
    // inherits so the painted track follows the value the ring transitions.
    const ring = readStyles("progressRing.css");
    expect(ring).toMatch(/@property --progress-ring-fill\s*\{[^}]*syntax:\s*"<number>"[^}]*inherits:\s*true/);
    // The hue moves with the fill: painted as `color` (currentColor in the
    // track), which animates in every engine, eased the same way.
    expect(ruleBody(ring, ".progress-ring").color).toBe("var(--progress-ring-hue)");
    expect(ruleBody(ring, ".progress-ring").transition).toMatch(/^--progress-ring-fill \d+ms ease-out,\s*color \d+ms ease-out$/);
    expect(ring).toMatch(/prefers-reduced-motion: reduce\)\s*\{\s*\.progress-ring\s*\{\s*transition: none/);
  });
});

describe("the status ring", () => {
  it("is the pie: the sector filled solid in an outline, no band mask", () => {
    const ring = readStyles("progressRing.css");
    // The outline: a whole pixel in the hue.
    const outline = ruleBody(ring, ".progress-ring--pie::before");
    expect(outline.border).toBe("1px solid currentColor");
    expect(outline.mask).toBe("none");
    // The sector: the hue as a plain background, cut to the fill by an
    // alpha mask — never currentColor inside a gradient (WebKit repaints
    // that only when a colour transition ends).
    const sector = ruleBody(ring, ".progress-ring--pie::after");
    expect(sector.mask).toBe("conic-gradient(#000 calc(var(--progress-ring-fill) * 1%), transparent 0)");
    expect(ring).toMatch(/\.progress-ring::after \{\s*background-color: currentColor;/);
    expect(ring).not.toMatch(/gradient\([^;]*currentColor/);
  });

  it("eases to a new rung — fill and hue — and rests under reduced motion", () => {
    const status = readStyles("status.css");
    expect(ruleBody(status, ".progress-ring.status-ring").transition).toMatch(
      /^--progress-ring-fill \d+ms ease-out,\s*color \d+ms ease-out$/,
    );
    expect(ruleBody(status, ".status-ring--barred .status-ring__bar").opacity).toBe("1");
    // Each hue outranks the base's grey: the tones match at its specificity.
    for (const tone of ["working", "waiting", "failed", "done"]) {
      expect(ruleBody(status, `.progress-ring.status-ring--${tone}`)["--progress-ring-hue"]).toBe(`var(--status-${tone})`);
    }
    expect(status).toMatch(/prefers-reduced-motion: reduce\)\s*\{\s*\.progress-ring\.status-ring,\s*\.status-ring__bar,\s*\.status-bar__part\s*\{\s*transition: none/);
  });
});

describe("the status bar", () => {
  it("paints each part exactly its share — never grown or shrunk over the bare track — in the rings' hues, easing", () => {
    const status = readStyles("status.css");
    const part = ruleBody(status, ".status-bar__part");
    expect([part["flex-grow"], part["flex-shrink"]]).toEqual(["0", "0"]);
    expect(part.transition).toMatch(/^flex-basis \d+ms ease-out$/);
    for (const tone of ["working", "waiting", "failed", "done"]) {
      expect(ruleBody(status, `.status-bar__part--${tone}`)["background-color"]).toBe(`var(--status-${tone})`);
    }
  });
});

describe("the chosen plate and the drag's ghost", () => {
  it("a chosen toggle or choice changes its fill, never its edge — so it stands the size of its neighbour", () => {
    const button = readStyles("button.css");
    // The rule that names the checked option (with the pressed toggle).
    const block = present(
      /\.kd-btn--secondary\[aria-checked="true"\][^{]*\{([^}]*)\}/.exec(button),
      "the rule for the checked secondary button",
    )[1];
    expect(block).toMatch(/background-color: var\(--kd-text\);/);
    expect(block).not.toMatch(/border/);
    // A ghost that toggles — the find bar's options — is chosen the same.
    const ghost = present(/\.kd-btn--ghost\[aria-pressed="true"\][^{]*\{([^}]*)\}/.exec(button), "the rule for the pressed ghost button")[1];
    expect(ghost).toBe(block);
  });

  it("the row ghost casts no filter shadow — it wears the float shell", () => {
    const tasks = readStyles("tasks.css");
    expect(ruleBody(tasks, ".tasks__ghost").filter).toBeUndefined();
    expect(readStyles("float.css")).toMatch(/\.tasks__row--ghost,/);
    // As tall as the row it left, the shell's outer ring counted — at
    // least; a title that wraps grows both alike.
    expect(ruleBody(tasks, ".tasks__row")["min-height"]).toBe("34px");
    expect(ruleBody(tasks, ".tasks__row--ghost")["min-height"]).toBe("32px");
  });
});

describe("the bar's height", () => {
  it("is the bar alone: the grid adds no strip of canvas under it", () => {
    // A top padding on the grid is canvas continuing the bar, so the bar
    // reads taller than it is and its controls sit high in it.
    expect(ruleBody(deck, ".deck__bar").height).toBe("30px");
    expect(ruleBody(deck, ".deck__grid").padding).toBe("0 6px 6px");
  });
});

describe("a chip's preview", () => {
  it("stands in the grid's own box, so the frame's lines land where the grid's do", () => {
    const grid = ruleBody(deck, ".deck__grid");
    const preview = ruleBody(deck, ".deck__preview");
    for (const property of ["position", "inset", "padding"]) expect(preview[property], property).toBe(grid[property]);
  });

  it("covers the stage as it stands — opaque, above the grid's own layers — and is never in the pointer's way", () => {
    const preview = ruleBody(deck, ".deck__preview");
    expect(preview["background-color"]).toBe("var(--kd-canvas)");
    // A starting pane's veil and a find bar stand at 1 in the grid.
    expect(ruleBody(readStyles("terminal.css"), ".terminal-pane__launching")["z-index"]).toBe("1");
    expect(ruleBody(readStyles("terminal.css"), ".find-bar")["z-index"]).toBe("1");
    expect(preview["z-index"]).toBe("1");
    expect(preview["pointer-events"]).toBe("none");
  });

  it("marks the agent shown, the tiles that change, and the rest by their rims, in the chrome's tokens", () => {
    expect(ruleBody(deck, ".deck__preview-tile").border).toBe("1px solid var(--kd-seam-strong)");
    expect(ruleBody(deck, ".deck__preview-tile--shown")).toEqual({
      "border-color": "var(--kd-focus)",
      "background-color": "var(--kd-selected)",
    });
    expect(ruleBody(deck, ".deck__preview-tile--changed")).toEqual({ "border-color": "var(--kd-info)" });
    expect(ruleBody(deck, ".deck__preview-name").color).toBe("var(--kd-text)");
  });
});

describe("the breadcrumb", () => {
  it("draws the workspace's name in one box, link or not, so a team opening moves nothing", () => {
    // The name is a span at the cards and a button inside a team; a button
    // with padding the span lacked shifted every crumb after it.
    const base = ruleBody(deck, ".deck__ws-name");
    expect(base).toMatchObject({
      "box-sizing": "border-box",
      display: "inline-block",
      padding: "2px 4px",
      margin: "0 0 0 -4px",
      border: "0",
      "font-size": "var(--kd-font-normal)",
      "line-height": "18px",
    });
    expect(base.height).toBeUndefined();
    const up = ruleBody(deck, "button.deck__ws-name--up");
    for (const prop of ["padding", "margin", "border", "line-height", "font-size", "height"]) {
      expect(up[prop], prop).toBeUndefined();
    }
  });
});

describe("the workspace strip's open column", () => {
  const strip = readStyles("strip.css");

  it("keeps one numeric layer open and shut, so closing animates", () => {
    // A layer that changes on close drops the narrowing column under the
    // stage — and `auto` ↔ a number is not interpolated, so no transition
    // delay can save it. The layer is set once, on the column itself.
    const col = ruleBody(strip, ".strip__col");
    expect(col["z-index"]).toMatch(/^\d+$/);
    expect(ruleBody(strip, ".strip--revealed .strip__col")["z-index"]).toBeUndefined();
    expect(col.transition).toMatch(/\bwidth\b/);
  });

  it("uncovers names by its edge on open, and fades them as a close begins", () => {
    // Open: the edge alone — no fade-in, which runs on each element's own
    // clock and let a just-dragged mark's name lag behind the rest.
    expect(ruleBody(strip, ".strip__col").overflow).toBe("hidden");
    const name = ruleBody(strip, ".strip__name");
    expect(name.opacity).toBeUndefined();
    expect(name.transition).toBeUndefined();
    const shown = ruleBody(strip, ".strip--revealed .strip__teams");
    expect(shown.opacity).toBe("1");
    expect(shown.transition).toBeUndefined();
    // Close: faded out well inside the close, not cut late by the edge.
    const hidden = ruleBody(strip, ".strip:not(.strip--revealed) .strip__teams");
    expect(hidden.opacity).toBe("0");
    const fade = Number(/opacity (\d+)ms/.exec(hidden.transition ?? "")?.[1]);
    expect(fade).toBeGreaterThan(0);
    expect(fade).toBeLessThan(STRIP_MOTION_MS);
  });

  it("rings a keyboard-focused mark with the house focus ring, inside the clip", () => {
    const focus = ruleBody(strip, ".strip__mark:focus-visible");
    expect(focus.outline).toBe("1px solid var(--kd-focus)");
    // Inset: the column clips (overflow hidden), so an outset ring is cut.
    expect(focus["outline-offset"]).toBe("-1px");
  });

  it("runs every strip motion on the one clock and curve", () => {
    // The column's shadow and the chevron's turn too — a literal left
    // behind drifts the moment the clock changes.
    const curve = `${STRIP_MOTION_MS}ms cubic-bezier(0.33, 1, 0.68, 1)`;
    expect(ruleBody(strip, ".strip__col").transition).toContain(`box-shadow ${curve}`);
    // The chevron is the house's (base.css .kd-chevron), on this clock too.
    expect(ruleBody(readStyles("base.css"), ".kd-chevron").transition).toBe("transform var(--kd-disclosure-motion)");
    expect(readStyles("tokens.css")).toContain(`--kd-disclosure-motion: ${curve};`);
  });

  it("widens on the clock its team lists move on, so the edge and a list arrive together", () => {
    const transition = ruleBody(strip, ".strip__col").transition;
    // Same duration AND the same curve: the lists move on 1 − (1 − x)³.
    expect(transition).toMatch(new RegExp(`width ${STRIP_MOTION_MS}ms cubic-bezier\\(0\\.33, 1, 0\\.68, 1\\)`));
  });

  it("cuts a team list's rows at the height its motion drives, its room inside", () => {
    // The motion sets the list's height; rows past it must be clipped, not
    // painted over the marks below, and no margin may sit outside the box.
    const teams = ruleBody(strip, ".strip__teams");
    expect(teams.overflow).toBe("hidden");
    // No padding or margin on the driven box: its own padding would hold a
    // "0" height at 4px (a twitch on every mount and fold end), and a
    // margin sits outside the motion. The room is the last row's, inside.
    expect(teams.padding).toBe("0");
    expect(teams.margin).toBe("0");
    expect(ruleBody(strip, ".strip__teams > li:last-child")["padding-bottom"]).toBe("4px");
  });

  it("rests the chevron's turn under reduced motion, with the strip's other motion", () => {
    expect(readStyles("base.css")).toMatch(/prefers-reduced-motion: reduce\)\s*\{[^}]*\.kd-chevron[^}]*transition: none/);
  });

  it("leaves a workspace's group unpositioned, so the reorder measures through the list", () => {
    // collectMarkRects reads each group's offsetTop, which counts from its
    // offsetParent. A positioned group would silently become that parent
    // for its children — and a positioned wrapper ANYWHERE between the list
    // and the group would move the reorder's whole frame.
    expect(ruleBody(strip, ".strip__group").position).toBeUndefined();
    expect(ruleBody(strip, ".strip__marks").position).toBe("relative");
  });

  it("hides every name wholly behind the shut edge", () => {
    // The name starts at the mark's inset plus its own offset; any of it
    // inside the shut column shows as a sliver beside every mark.
    const col = ruleBody(strip, ".strip__col");
    const inset = px(col.padding.split(/\s+/)[3]);
    const nameStart = inset + px(ruleBody(strip, ".strip__name").left);
    expect(nameStart).toBeGreaterThanOrEqual(px(col.width));
  });
});

/** A length in px, its sign kept; a bare 0 is none. */
const length = (value: string) => (value === "0" ? 0 : Number(/^(-?\d+(?:\.\d+)?)px$/.exec(value)?.[1]));
/** The gap the grid lays between two tiles. */
const gap = length(ruleBody(deck, ".deck__grid").gap);

describe("a divider's handle", () => {
  it("catches a press in a zone 10px deep, centred in the gap between two tiles", () => {
    // Its place along the lines is the frame's (dividerStyle): its line is
    // where the part before it ends, the gap past it. The margin centres the
    // zone in the gap, whatever the gap.
    expect(ruleBody(deck, ".deck__divider")).toMatchObject({ position: "absolute", display: "flex" });
    const across = ruleBody(deck, ".deck__divider--across");
    expect(length(across.width)).toBe(10);
    expect(length(across["margin-left"]) + length(across.width) / 2).toBe(gap / 2);
    const down = ruleBody(deck, ".deck__divider--down");
    expect(length(down.height)).toBe(10);
    expect(length(down["margin-top"]) + length(down.height) / 2).toBe(gap / 2);
  });

  it("stands over the tiles' rims it reaches, and says which way it drags", () => {
    expect(Number(ruleBody(deck, ".deck__divider")["z-index"])).toBeGreaterThanOrEqual(1);
    expect(ruleBody(deck, ".deck__divider--across").cursor).toBe("col-resize");
    expect(ruleBody(deck, ".deck__divider--down").cursor).toBe("row-resize");
  });

  it("shows its dots only under the pointer and while it is pressed, along its line", () => {
    expect(ruleBody(deck, ".deck__divider-zone")).toMatchObject({ flex: "1", opacity: "0" });
    expect(ruleBody(deck, ".deck__divider:hover .deck__divider-zone,\n.deck__divider:active .deck__divider-zone").opacity).toBe("1");
    expect(ruleBody(deck, ".deck__divider--across .deck__divider-zone")["flex-direction"]).toBe("column");
    expect(ruleBody(deck, ".deck__divider-dot")["background-color"]).toBe("var(--kd-text-3)");
  });
});

describe("a corner's handle", () => {
  const corner = ruleBody(deck, ".deck__corner");

  it("catches a press in a square twice a divider's depth, centred in the square the two gaps share", () => {
    // Its place is the frame's (cornerPlaces): on the line of each boundary,
    // the gaps past them. A point is a smaller target than a line, so its
    // zone is twice a divider's depth; the margin centres it in their square.
    expect(corner).toMatchObject({ position: "absolute", display: "flex" });
    const [top, right, bottom, left] = corner.margin.split(/\s+/).map(length);
    expect([right, bottom]).toEqual([0, 0]);
    const depth = length(ruleBody(deck, ".deck__divider--across").width);
    expect(length(corner.width)).toBe(2 * depth);
    expect(left + length(corner.width) / 2).toBe(gap / 2);
    expect(length(corner.height)).toBe(2 * depth);
    expect(top + length(corner.height) / 2).toBe(gap / 2);
    expect(ruleBody(deck, ".deck__corner-zone").flex).toBe("1");
  });

  it("stands over the dividers' handles it crosses, and says it drags every way", () => {
    expect(Number(corner["z-index"])).toBeGreaterThan(Number(ruleBody(deck, ".deck__divider")["z-index"]));
    expect(corner.cursor).toBe("move");
  });
});

describe("a divider's gesture on the tiles", () => {
  it("stands in the grid's own box, over its layers, and is never in the pointer's way", () => {
    const grid = ruleBody(deck, ".deck__grid");
    const layer = ruleBody(deck, ".deck__gesture");
    for (const property of ["position", "inset"]) expect(layer[property], property).toBe(grid[property]);
    expect(layer["z-index"]).toBe("1");
    expect(layer["pointer-events"]).toBe("none");
  });

  it("darkens a tile a release would minimize, by its label's word", () => {
    expect(ruleBody(deck, ".deck__gesture-tile:has(> .deck__gesture-label[data-dim])")["background-color"]).toBe("var(--kd-scrim)");
    expect(ruleBody(deck, ".deck__gesture-tile")).toMatchObject({ position: "absolute", "border-radius": "var(--kd-radius-tile)" });
  });

  it("writes a label's lines as lines, readable over a terminal, and drops one that says nothing", () => {
    expect(ruleBody(deck, ".deck__gesture-label")).toMatchObject({
      "white-space": "pre-line",
      "background-color": "var(--kd-float)",
      color: "var(--kd-text)",
      "font-size": "var(--kd-font-small)",
    });
    expect(ruleBody(deck, ".deck__gesture-label:empty").display).toBe("none");
  });
});

describe("a move's preview", () => {
  it("stands in the grid's own box with no padding — its rects count from the box's corner — over its layers, never in the pointer's way", () => {
    const grid = ruleBody(deck, ".deck__grid");
    const layer = ruleBody(deck, ".deck__drop");
    for (const property of ["position", "inset"]) expect(layer[property], property).toBe(grid[property]);
    expect(layer.padding).toBeUndefined();
    // A starting pane's veil and a find bar stand at 1 in the grid.
    expect(ruleBody(readStyles("terminal.css"), ".terminal-pane__launching")["z-index"]).toBe("1");
    expect(layer["z-index"]).toBe("1");
    expect(layer["pointer-events"]).toBe("none");
  });

  it("darkens the tile moved with a layer of its own, the scrim, rounded as a tile", () => {
    expect(ruleBody(deck, ".deck__drop-dim")).toEqual({
      position: "absolute",
      "border-radius": "var(--kd-radius-tile)",
      "background-color": "var(--kd-scrim)",
    });
  });

  it("frames each tile it marks in one box, 2 px and rounded as a tile", () => {
    expect(ruleBody(deck, ".deck__drop-tile")).toMatchObject({
      position: "absolute",
      "box-sizing": "border-box",
      "border-width": "2px",
      "border-style": "solid",
      "border-radius": "var(--kd-radius-tile)",
    });
  });

  it("outlines a tile laid anew in the working hue, seen through at the tint's share so the terminal under it reads", () => {
    expect(ruleBody(deck, ".deck__drop-tile--lands")).toEqual({
      "border-color": "var(--kd-working)",
      "background-color": "color-mix(in srgb, var(--kd-working) var(--kd-tint-share), transparent)",
    });
  });

  it("frames a target with no room in the warning's line, with no fill", () => {
    expect(ruleBody(deck, ".deck__drop-tile--noroom")).toEqual({ "border-color": "var(--kd-warn-line)" });
  });

  it("names a tile on a pill readable over a terminal; the moved one's rimmed in the working line, no room's in the warning", () => {
    expect(ruleBody(deck, ".deck__drop-label")).toMatchObject({
      "text-overflow": "ellipsis",
      "white-space": "nowrap",
      border: "1px solid var(--kd-seam)",
      "background-color": "var(--kd-float)",
      color: "var(--kd-text)",
      "font-size": "var(--kd-font-small)",
    });
    expect(ruleBody(deck, ".deck__drop-label--source")).toEqual({ "border-color": "var(--kd-working-line)" });
    expect(ruleBody(deck, ".deck__drop-label--noroom")).toEqual({
      "border-color": "var(--kd-warn-line)",
      "background-color": "var(--kd-warn-tint)",
      color: "var(--kd-warn)",
    });
  });
});

describe("a move's chip", () => {
  it("stands at the window's corner for the wiring's transform to take it beside the pointer, never in the pointer's way", () => {
    expect(ruleBody(deck, ".deck__move-chip")).toMatchObject({
      position: "fixed",
      top: "0",
      left: "0",
      "pointer-events": "none",
    });
  });

  it("stands above every layer of the stage", () => {
    const chip = Number(ruleBody(deck, ".deck__move-chip")["z-index"]);
    for (const layer of [".deck__corner", ".deck__divider", ".deck__gesture", ".deck__preview", ".deck__drop"]) {
      expect(chip, layer).toBeGreaterThan(Number(ruleBody(deck, layer)["z-index"]));
    }
  });

  it("names the tile on a pill of a control's radius in the small type, a long name cut short at 200px", () => {
    expect(ruleBody(deck, ".deck__move-chip")).toMatchObject({
      "max-width": "200px",
      overflow: "hidden",
      "text-overflow": "ellipsis",
      "white-space": "nowrap",
      "border-radius": "var(--kd-radius-control)",
      "font-size": "var(--kd-font-small)",
    });
  });
});

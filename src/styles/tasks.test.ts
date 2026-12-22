// @vitest-environment happy-dom
import { afterEach, describe, expect, it } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import { LIST_HEAD_ESTIMATE_PX } from "../presentation/tasks";
import { appCss, readStyles, ruleBody } from "./testSupport";

/** Every class that holds prose a person, an agent or the backend wrote —
 * a refusal or a failed read can carry a path as long as any brief. */
const PROSE = [
  "tasks__body",
  "tasks__comment-body",
  "tasks__log-text",
  "tasks__error",
  "tasks__notice",
  "tasks__field-refusal",
  "tasks__placeholder-title",
  "tasks__row-title",
  "tasks__detail-title",
];

function mount(className: string): HTMLElement {
  if (!document.head.querySelector("style")) {
    const source = document.createElement("style");
    source.textContent = appCss;
    document.head.append(source);
  }
  const el = document.createElement("span");
  el.className = className;
  document.body.append(el);
  return el;
}

afterEach(() => {
  document.body.innerHTML = "";
  document.head.innerHTML = "";
});

it("leaves the comment field the height measured for its text: nothing in its column sets another", () => {
  const field = ruleBody(readStyles("tasks.css"), ".tasks__comment-input");
  expect([field.flex, field.height]).toEqual(["none", undefined]);
});

describe("Tasks text never widens its box", () => {
  it.each(PROSE)("%s breaks a long unbroken run instead of overflowing", (className) => {
    // A path or a constant with no spaces spilled a card past its column
    // and gave the task panel a horizontal scroll. break-word, not
    // anywhere: anywhere let a flex item collapse to one letter wide.
    expect(getComputedStyle(mount(className)).overflowWrap).toBe("break-word");
  });

  it("one line, then an ellipsis: .kd-one-line never wraps and may shrink", () => {
    const style = getComputedStyle(mount("kd-one-line"));
    expect(style.whiteSpace).toBe("nowrap");
    expect(style.textOverflow).toBe("ellipsis");
    expect(Number.parseFloat(style.minWidth)).toBe(0);
  });

  it("the task panel's artifact row no longer cuts to one line", () => {
    // It clamps to two lines through .kd-two-lines inside it; a nowrap
    // here would cut it to one again.
    const row = mount("tasks__artifact");
    const link = document.createElement("button");
    link.className = "tasks__link";
    row.append(link);
    expect(getComputedStyle(link).whiteSpace).not.toBe("nowrap");
  });

  it("lays the open task out in two columns by its own width, not by the Expand class", () => {
    // The class flips at once while the width eases; the layout must turn
    // with the width, or the column stands in a 440px card mid-ease.
    const css = readStyles("tasks.css");
    expect(css).toMatch(/\.tasks__detail \{\s*container-type: inline-size;\s*\}/);
    const wide = css.slice(css.indexOf("@container (min-width: 720px)"));
    expect(wide).toMatch(/^@container \(min-width: 720px\)\s*\{\s*\.tasks__card-story \{[^}]*display: grid;\s*grid-template-columns: minmax\(0, 1fr\) 300px;/);
    // The text on the left, the properties on the right.
    expect(wide).toMatch(/\.tasks__card-text \{\s*grid-area: 1 \/ 1;/);
    expect(wide).toMatch(/\.tasks__card-props \{\s*grid-area: 1 \/ 2;/);
    expect(css).not.toMatch(/\.tasks__detail--wide \.tasks__card-story/);
  });

  it("draws the narrow card's parts in one column: the key line, the brief, the other properties, an epic's tasks", () => {
    const css = readStyles("tasks.css");
    expect(css).toMatch(/\.tasks__card-props,\s*\.tasks__card-text \{\s*display: contents;/);
    const order = (part: string) => Number(ruleBody(css, part).order);
    expect([".tasks__card-text > .tasks__detail-main", ".tasks__card-props > .tasks__props", ".tasks__card-text > .tasks__epic"].map(order)).toEqual([1, 2, 3]);
  });

  it("sizes a property's row by its content, which WebKit does not do for an auto row in a card whose width eases", () => {
    expect(ruleBody(readStyles("tasks.css"), ".tasks__props")["grid-auto-rows"]).toBe("min-content");
  });

  it("leaves a fold's motion to the list — no CSS transition or entrance on a row", () => {
    // The list paints a fold itself (ui-kit useFoldMotion): a transition
    // here would move only the rows that happened to be mounted.
    const css = readStyles("tasks.css");
    expect(css).not.toMatch(/\.tasks__list-item[^{]*\{[^}]*(transition|animation)/);
    expect(css).not.toMatch(/data-easing|data-arriving/);
  });

  it("lays a key's chip out inline all through: a flex box in a text is a block, and a copy breaks the line at it", () => {
    const css = readStyles("tasks.css");
    expect([".tasks__ref-place", ".tasks__ref", ".tasks__ref-ring"].map((part) => ruleBody(css, part).display)).toEqual(["inline", "inline-block", "inline-block"]);
  });

  it("a list row's title wraps — the whole title, the row growing with it", () => {
    expect(getComputedStyle(mount("tasks__row-title")).whiteSpace).not.toBe("nowrap");
    const row = readStyles("tasks.css");
    expect(ruleBody(row, ".tasks__row").height).toBeUndefined();
    // What stands beside a wrapped title keeps to its first line.
    expect(ruleBody(row, ".tasks__row")["align-items"]).toBe("flex-start");
    expect(ruleBody(row, ".tasks__row-open")["align-items"]).toBe("flex-start");
  });

  it("every row leads with one gutter, the headings' chevrons standing in its width — so every row's columns share one line", () => {
    const css = readStyles("tasks.css");
    const measures = ruleBody(css, ".tasks");
    expect([measures["--tasks-row-pad"], measures["--tasks-row-line"], measures["--tasks-row-lead"]]).toEqual(["7px", "18px", "16px"]);
    const row = ruleBody(css, ".tasks__row");
    expect([row.padding, row["line-height"]]).toEqual(["var(--tasks-row-pad) 12px", "var(--tasks-row-line)"]);
    const lead = ruleBody(css, ".tasks__row-lead");
    expect([lead.width, lead.height, lead.flex, lead.position]).toEqual(["var(--tasks-row-lead)", "var(--tasks-row-line)", "none", "relative"]);
    expect(ruleBody(css, ".tasks__group .kd-chevron").width).toBe(lead.width);
    // Nothing a row leads with may take a width of its own: the old fold and step in are gone.
    expect(css).not.toMatch(/tasks__row-indent/);
    expect(css).not.toMatch(/\.tasks__row-fold\s*\{[^}]*\bwidth:/);
  });

  it("draws the guide from the row's own measures: down its centre, through its padding and seam, a tick to its first line", () => {
    const css = readStyles("tasks.css");
    // The whole row, however many lines its title wraps to.
    expect(ruleBody(css, ".tasks__row-lead--guide")["align-self"]).toBe("stretch");
    expect(ruleBody(css, ".tasks__row-lead--guide::before,\n.tasks__row-lead--guide::after").left).toBe("calc((var(--tasks-row-lead) - 1px) / 2)");
    const line = ruleBody(css, ".tasks__row-lead--guide::before");
    // Up through the row's top padding, down through its bottom padding and its 1px seam: the rows' guides join.
    expect([line.top, line.bottom]).toEqual(["calc(-1 * var(--tasks-row-pad))", "calc(-1 * var(--tasks-row-pad) - 1px)"]);
    // The last task's stops at the tick, on the middle of its first line.
    expect(ruleBody(css, ".tasks__row-lead--end::before").height).toBe("calc(var(--tasks-row-pad) + var(--tasks-row-line) / 2)");
    // The tick's own rule — the last for the selector, after the pieces' shared ones.
    const tick = ruleBody(css, ".tasks__row-lead--guide::after", css.lastIndexOf("\n.tasks__row-lead--guide::after {"));
    expect([tick.top, tick.width]).toEqual(["calc(var(--tasks-row-line) / 2)", "calc(var(--tasks-row-lead) / 2 - 1px)"]);
  });

  it("the open row is marked by a bar in a readable ink, not by its fill alone", () => {
    expect(ruleBody(readStyles("tasks.css"), ".tasks__row--open")["box-shadow"]).toBe("inset 2px 0 0 var(--kd-text-3)");
  });

  it("the small controls of the card are pressed on 24px, a tag's × clear of the words before it", () => {
    const base = readStyles("base.css");
    expect(base).toMatch(/\.ui-remove::after \{[^}]*inset: calc\(\(var\(--ui-remove-size\) - 24px\) \/ 2\);/);
    expect(ruleBody(base, ".ui-remove").position).toBe("relative");
    // 4px of the press area lies outside the 16px box; the margin holds it and the tag's gap stays free.
    const inTag = ruleBody(base, ".ui-remove--sm");
    expect([inTag["--ui-remove-size"], inTag.margin]).toEqual(["16px", "0 2px 0 4px"]);
    const { width, height } = ruleBody(readStyles("tasks.css"), ".tasks__add");
    expect([width, height]).toEqual(["24px", "24px"]);
  });

  it("a tag in a row is the line's height with its border, so a row with one is no taller than one without", () => {
    expect(ruleBody(readStyles("tasks.css"), ".tasks__row .kd-tag")["line-height"]).toBe("calc(var(--tasks-row-line) - 2px)");
  });

  it("a row's own control keeps the width its title is read in, and the labels alone give way to it", () => {
    const css = readStyles("tasks.css");
    expect(ruleBody(css, ".tasks")["--tasks-row-open"]).toBe("min(450px, 100% - 420px)");
    expect(ruleBody(css, ".tasks__row-open")["min-width"]).toBe("var(--tasks-row-open)");
    // Every box down to the label's words shrinks (they are .kd-one-line).
    for (const [rule, shrinks] of [[".tasks__row-labels", "0 100000 auto"], [".tasks__row-label", "0 1 auto"]]) {
      const { flex, "min-width": min } = ruleBody(css, rule);
      expect([flex, min], rule).toEqual([shrinks, "0"]);
    }
    expect(ruleBody(css, ".tasks__row-labels").overflow).toBe("hidden");
    // What holds the task stands whole; who has it gives way after the labels.
    expect(ruleBody(css, ".tasks__row-control").flex).toBe("none");
    expect(ruleBody(css, ".tasks__row-who").flex).toBe("0 1 auto");
    expect(ruleBody(css, ".tasks__epic-task .tasks__row-who")["max-width"]).toBe("33%");
  });

  it("a row too narrow for all an epic can carry leaves the spare parts out, asked of the row itself", () => {
    // 450px of title and what an epic with both signs sets beside it (522px).
    const css = readStyles("tasks.css");
    expect(ruleBody(css, ".tasks__row").container).toBe("tasks-row / inline-size");
    expect(css).toMatch(/@container tasks-row \(max-width: 972px\) \{\s*\.tasks__row-spare \{\s*display: none;\s*\}\s*\}/);
  });

  it("a closed row says everything in the quiet ink, never fainter than a person can read, and a shade brighter on a lighter ground", () => {
    const css = readStyles("tasks.css");
    expect(ruleBody(css, ".tasks__row")["--tasks-row-quiet"]).toBe("var(--kd-text-3)");
    for (const lighter of [".tasks__row:hover", ".tasks__row--open"]) expect(ruleBody(css, lighter)["--tasks-row-quiet"], lighter).toBe("var(--kd-text-2)");
    const quiet = css.match(/([^{}]*)\{\s*color: var\(--tasks-row-quiet\);\s*\}/)?.[1] ?? "";
    for (const part of ["title", "who", "label"]) expect(quiet).toContain(`.tasks__row--closed .tasks__row-${part}`);
    // A resolved blocker's sign too, over its own rule, which stands later.
    expect(quiet).toContain(".tasks__row .kd-tag.tasks__tag--resolved");
    // The id and the age wear it on every row, and the priority's bars on a closed one.
    expect([ruleBody(css, ".tasks__row-id").color, ruleBody(css, ".tasks__row-age").color]).toEqual(["var(--tasks-row-quiet, var(--kd-text-3))", "var(--tasks-row-quiet)"]);
    expect(ruleBody(css, ".tasks__row--closed")["--tasks-priority"]).toBe("var(--tasks-row-quiet)");
  });

  it("a narrow row folds the labels past the first and shows their count, a wide one all of them", () => {
    const css = readStyles("tasks.css");
    expect(css).toMatch(/\.tasks__row-more,\s*\.kd-tag\.tasks__row-more \{\s*display: none;/);
    expect(css).toMatch(/@container tasks-row \(max-width: 1100px\) \{\s*\.tasks__row-label--more \{\s*display: none;\s*\}\s*\.tasks__row-more,\s*\.kd-tag\.tasks__row-more \{\s*display: inline-flex;/);
  });

  it("a row too narrow for the team's column has the name under the title, in the title's own", () => {
    const css = readStyles("tasks.css");
    const narrow = css.slice(css.indexOf("@container tasks-row (max-width: 900px)"));
    expect(narrow).toMatch(/^@container tasks-row \(max-width: 900px\) \{\s*\.tasks__row-open:has\(> \.tasks__row-team\) \{\s*display: grid;/);
    expect(narrow).toMatch(/\.tasks__row-team \{\s*grid-area: 2 \/ -2 \/ 3 \/ -1;/);
  });

  it("what is picked in the card and the form is read whole, the arrow and an epic's × at its first line", () => {
    const css = readStyles("tasks.css");
    const words = ruleBody(css, ".tasks__detail .dropdown__label");
    expect([words["white-space"], words.overflow, words["overflow-wrap"]]).toEqual(["normal", "visible", "anywhere"]);
    for (const line of [".tasks__detail .dropdown__button", ".tasks__epic-pick", ".tasks__chips > .kd-tag"]) expect(ruleBody(css, line)["align-items"], line).toBe("flex-start");
  });

  it("a tag of the open task is never wider than its row, and its words wrap", () => {
    const row = mount("tasks__chips");
    const tag = document.createElement("span");
    tag.className = "kd-tag kd-tag--outline tasks__tag--artifact";
    const link = document.createElement("button");
    link.className = "tasks__link";
    const words = document.createElement("span");
    link.append(words);
    tag.append(link);
    row.append(tag);
    for (const box of [tag, link]) {
      const style = getComputedStyle(box);
      expect([Number.parseFloat(style.minWidth), style.maxWidth], box.className).toEqual([0, "100%"]);
    }
    expect(getComputedStyle(words).whiteSpace).toBe("normal");
  });

  it("a task's id never breaks in two, in a column that fits task-99999 — a row's and an epic's list's alike", () => {
    const id = getComputedStyle(mount("tasks__row-id"));
    expect([id.whiteSpace, id.minWidth]).toEqual(["nowrap", `${"task-99999".length}ch`]);
  });

  it("a row's age stays on one line", () => {
    expect(getComputedStyle(mount("tasks__row-age")).whiteSpace).toBe("nowrap");
  });

  it("the open task grows to Expand and shrinks to Collapse — between two widths, eased", () => {
    // An auto width (or left: 0) does not transition: the card jumped.
    const card = getComputedStyle(mount("tasks__detail"));
    expect(card.transition).toContain("width");
    expect(getComputedStyle(mount("tasks__detail tasks__detail--wide")).width).toBe("calc(100% - 24px)");
  });

  it("a list heading stands as tall as the list guesses and the pinned one covers", () => {
    // The reveal's padding under the pinned heading is LIST_HEAD_ESTIMATE_PX:
    // a heading of another height would hide a row's top or leave a gap.
    expect(getComputedStyle(mount("tasks__group")).height).toBe(`${LIST_HEAD_ESTIMATE_PX}px`);
  });

  it("a pinned heading ruled out as a drop dims its words, not itself — rows never show through", () => {
    const pinned = mount("tasks__list-pinned");
    const heading = document.createElement("button");
    heading.className = "tasks__group tasks__drop--no";
    const label = document.createElement("span");
    heading.append(label);
    pinned.append(heading);
    expect(getComputedStyle(heading).opacity).toBe("1");
    expect(getComputedStyle(label).opacity).toBe("0.45");
  });

  it("an inline offer is quiet: the quiet ink wins over the inline variant's", () => {
    // The open task's "Attach an artifact" is both; at equal specificity
    // the later rule wins, and the inline one used to be later.
    const button = (classes: string) => {
      const field = mount(classes);
      const el = document.createElement("button");
      el.className = "dropdown__button";
      field.append(el);
      return getComputedStyle(el).color;
    };
    expect(button("dropdown dropdown--inline dropdown--quiet")).toBe(button("dropdown dropdown--quiet"));
    expect(button("dropdown dropdown--inline dropdown--quiet")).not.toBe(button("dropdown dropdown--inline"));
  });

  it("an inline value too long for its line ends in an ellipsis — an epic's title never pushes its × off the card", () => {
    // As a flex item it shrinks too: a long value held it wide and pushed the epic's × off the card.
    expect(ruleBody(readStyles("form.css"), ".dropdown--inline")["min-width"]).toBe("0");
    const label = ruleBody(readStyles("form.css"), ".dropdown--inline .dropdown__label");
    // Shrinks to the line, and only then: as wide as its words while they fit.
    expect([label.flex, label["min-width"]]).toEqual(["0 1 auto", "0"]);
    expect(label["white-space"]).toBeUndefined();
    const line = ruleBody(readStyles("form.css"), ".dropdown__label");
    expect([line["white-space"], line.overflow, line["text-overflow"]]).toEqual(["nowrap", "hidden", "ellipsis"]);
    // What stands after it does not shrink: the word of a closed epic, and the ×.
    expect(ruleBody(readStyles("tasks.css"), ".tasks__epic-closed").flex).toBe("none");
    // Hung left by an offset: a negative margin took its width off the line and wrapped "Low".
    const button = ruleBody(readStyles("form.css"), ".dropdown--inline .dropdown__button");
    expect([button.left, button["margin-left"]]).toEqual(["-6px", undefined]);
    // The same value with nothing to pick is the picker's box, one rule for both: the Epic field
    // that turns from one into the other moves neither its words (the border's 1px) nor its line.
    const box = ruleBody(readStyles("form.css"), ".dropdown--inline .dropdown__button,\n.dropdown-text");
    expect([box.border, box["line-height"], box["font-size"], box.color]).toEqual(["1px solid transparent", "22px", "var(--kd-font-normal)", "var(--kd-text)"]);
    expect([button.border, button["line-height"]]).toEqual([undefined, undefined]);
    // A status with its ring is one line high like any other value: on the baseline it grew its line by 4px.
    const status = ruleBody(readStyles("tasks.css"), ".tasks__status-choice");
    expect([status.height, status["vertical-align"]]).toEqual(["22px", "top"]);
    // And in the menu: an option longer than its list wraps, never cut — a field's list or a content-sized one at its limit.
    const option = ruleBody(readStyles("form.css"), ".dropdown__option");
    expect([option["white-space"], option["overflow-wrap"], option["text-overflow"]]).toEqual(["normal", "break-word", undefined]);
  });
});

describe("a row's own controls", () => {
  it("take no pointer while a row is dragged over them, and the row itself does", () => {
    const row = '<div class="tasks__row"><span class="tasks__row-control"></span></div>';
    const taken = (stage: string) => {
      const host = mount(stage);
      host.innerHTML = row;
      return [".tasks__row", ".tasks__row-control"].map((selector) => getComputedStyle(present(host.querySelector(selector), selector)).pointerEvents === "none");
    };
    expect(taken("tasks")).toEqual([false, false]);
    expect(taken("tasks tasks--dragging")).toEqual([false, true]);
  });
});

describe("the list group a dragged task will land in", () => {
  const item = (className: string, parent: HTMLElement = document.body) => {
    mount("");
    const el = document.createElement("div");
    el.className = className;
    parent.append(el);
    return el;
  };

  it("is on the ok tint whole — its rows, the row under the pointer, and the pinned heading", () => {
    const tint = getComputedStyle(item("tasks__row tasks__drop--over tasks__drop-edge--middle")).backgroundColor;
    expect(tint).not.toBe(getComputedStyle(item("tasks__row")).backgroundColor);
    const pinned = mount("tasks__list-pinned");
    expect(getComputedStyle(item("tasks__group tasks__drop--over tasks__drop-edge--top", pinned)).backgroundColor).toBe(tint);
    // The row the pointer is on is hovered too: the tint must not give way
    // to the hover's grey, a gap in the landing place.
    const css = readStyles("tasks.css");
    expect(css).toMatch(/\.tasks__row\.tasks__drop--over:hover\s*\{[^}]*background-color:\s*var\(--kd-ok-tint\)/);
  });

  it("is framed by its items' own edges: the heading opens it, the last row closes it, over each item's seam", () => {
    // happy-dom computes no ::after, so the frame is read from the source:
    // which edges draw the frame's top line, and which its bottom.
    const css = readStyles("tasks.css");
    const drawing = (side: "top" | "bottom") =>
      [...css.matchAll(/([^{}]+)\{[^{}]*border-(top|bottom)-width:\s*1px/g)]
        .filter((rule) => rule[2] === side)
        .flatMap((rule) => [...rule[1].matchAll(/tasks__drop-edge--(\w+)::after/g)].map((edge) => edge[1]))
        .sort();
    expect(drawing("top")).toEqual(["top", "whole"]);
    expect(drawing("bottom")).toEqual(["bottom", "whole"]);
    // At rest a piece draws only its sides — down over the item's 1px
    // bottom seam, so the sides run unbroken.
    expect(css).toMatch(/\.tasks__drop--over::after\s*\{\s*content:\s*"";/);
    const piece = ruleBody(css.replace('content: "";', ""), ".tasks__drop--over::after");
    expect(piece).toEqual({
      position: "absolute",
      inset: "0 0 -1px",
      border: "1px solid var(--kd-ok-strong)",
      "border-top-width": "0",
      "border-bottom-width": "0",
      // Laid over the row, it must never take the drop's pointer.
      "pointer-events": "none",
    });
  });

  it("marks only the landing place: a group the task may go to but is not over wears nothing", () => {
    expect(readStyles("tasks.css")).not.toMatch(/tasks__drop--ok/);
    // Nor any stripe on a heading or a row that is not the landing place.
    for (const className of ["tasks__group", "tasks__row"]) {
      expect(getComputedStyle(item(className)).boxShadow, className).toMatch(/^(none)?$/);
    }
  });
});

it("lets the names in the head give way in the least window, and Back… keep its word", () => {
  const css = readStyles("tasks.css");
  // Its own rule, after the one it shares with the workspace's name.
  expect(ruleBody(css, ".tasks__back", css.indexOf("flex: 0 100000 auto"))["min-width"]).toBe("60px");
  expect(css).toMatch(/\.tasks__toolbar > \.dropdown,[^{]*\{[^}]*min-width: 0;/);
});

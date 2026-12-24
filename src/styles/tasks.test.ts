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
    expect(css).toMatch(/\.tasks__detail \{\s*container-type: size;\s*\}/);
    const wide = css.slice(css.indexOf("@container (min-width: 720px)"));
    expect(wide).toMatch(/^@container \(min-width: 720px\)\s*\{(?:[^{}]*\{[^}]*\})*?\s*\.tasks__card-story \{[^}]*display: grid;\s*grid-template-columns: minmax\(0, 1fr\) 300px;/);
    // The text on the left, the properties on the right.
    expect(wide).toMatch(/\.tasks__card-text \{\s*grid-area: 1 \/ 1;/);
    expect(wide).toMatch(/\.tasks__card-props \{\s*grid-area: 1 \/ 2;/);
    expect(css).not.toMatch(/\.tasks__detail--wide \.tasks__card-story/);
  });

  it("draws the narrow card's story in one column: the brief, then the other properties", () => {
    const css = readStyles("tasks.css");
    expect(css).toMatch(/\.tasks__card-props,\s*\.tasks__card-text \{\s*display: contents;/);
    const order = (part: string) => Number(ruleBody(css, part).order);
    expect([".tasks__card-text > .tasks__detail-main", ".tasks__card-props > .tasks__props"].map(order)).toEqual([1, 2]);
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

  it("a heading's ring stands on the vertical of its rows' rings", () => {
    const css = readStyles("tasks.css");
    const px = (rule: string, name: string) => Number.parseInt(ruleBody(css, rule)[name] ?? "", 10);
    // Both start at the same 12px: the chevron and its gap are the priority and its.
    expect([ruleBody(css, ".tasks__row").padding, ruleBody(css, ".tasks__group").padding]).toEqual(["var(--tasks-row-pad) 12px", "0 12px"]);
    expect(px(".tasks__group .kd-chevron", "width") + px(".tasks__group", "gap")).toBe(px(".tasks__row-mark", "width") + px(".tasks__row-open", "gap"));
  });

  it("the heading of a piece of work is whole, on as many lines as it takes", () => {
    const work = getComputedStyle(mount("tasks__work"));
    expect([work.whiteSpace === "nowrap", work.overflowWrap, work.height]).toEqual([false, "anywhere", ""]);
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

  it("the labels, what a task waits on and its subtasks' bar stand beside the title while they fit and else on lines of their own under it, where the title starts", () => {
    const css = readStyles("tasks.css");
    const main = ruleBody(css, ".tasks__row-main");
    expect([main["flex-wrap"], main["min-width"], main["padding-left"]]).toEqual(["wrap", "0", "var(--tasks-row-text)"]);
    const open = ruleBody(css, ".tasks__row-open");
    expect([open.flex, open["min-width"], open["margin-left"]]).toEqual(["1 1 auto", "0", "calc(-1 * var(--tasks-row-text))"]);
    const extras = ruleBody(css, ".tasks__row-extras");
    expect([extras.flex, extras["flex-wrap"], extras["min-width"]]).toEqual(["0 1 auto", "wrap", "0"]);
    // A sign is as narrow as its place, not held to a width of its own.
    const signs = ruleBody(css, ".tasks__row-signs");
    expect([signs["min-width"], signs["max-width"]]).toEqual(["0", undefined]);
    // The title starts after the priority, the ring, the key and the gaps after each.
    const px = (rule: string, name: string) => ruleBody(css, rule)[name];
    expect(ruleBody(css, ".tasks")["--tasks-row-text"]).toBe(`calc(${px(".tasks__row-mark", "width")} + 12px + var(--tasks-row-key) + 3 * ${px(".tasks__row-open", "gap")})`);
    expect(ruleBody(css, ".tasks__row .tasks__row-id")["min-width"]).toBe("var(--tasks-row-key)");
  });

  it("nothing in a row is cut or wider than it: a long label, sign, name and excerpt wrap", () => {
    const css = readStyles("tasks.css");
    for (const part of [".tasks__row > .tasks__row-who", ".tasks__row-found", ".tasks__row-team"]) expect(ruleBody(css, part)["overflow-wrap"], part).toBe("anywhere");
    expect(css).toMatch(/\.tasks__row-label,\s*\.tasks__row-signs \.kd-tag \{[^}]*max-width: 100%;[^}]*white-space: normal;\s*overflow-wrap: anywhere;/);
    expect(ruleBody(css, ".tasks__row > .tasks__row-who")["white-space"]).toBe("normal");
    // The excerpt is as wide as its title and moves no label.
    const found = ruleBody(css, ".tasks__row-found");
    expect([found.width, found["min-width"]]).toEqual(["0", "100%"]);
  });

  it("what every row has, who and the age, keeps a column in a list of 900px — asked of the list and not the window, for the row in flight too — and what few have keeps none", () => {
    const css = readStyles("tasks.css");
    expect(css).toMatch(/\.tasks__list-item,\s*\.tasks__ghost \{\s*container: tasks-row \/ inline-size;/);
    const wide = css.slice(css.indexOf("@container tasks-row (min-width: 900px)"));
    expect(wide).toMatch(/^@container tasks-row \(min-width: 900px\) \{\s*\.tasks__row > \.tasks__row-who \{\s*width: 98px;\s*\}\s*\.tasks__row > \.tasks__row-who--none \{\s*width: 1ch;\s*margin-right: calc\(98px - 1ch\);\s*\}\s*\.tasks__row > \.tasks__row-age \{\s*width: 30px;\s*\}\s*\}/);
    // The rest of the line is the title's at every width.
    expect([ruleBody(css, ".tasks__row").display, ruleBody(css, ".tasks__row-main").flex]).toEqual(["flex", "1"]);
    for (const part of [".tasks__row-control", ".tasks__subtasks"]) expect([ruleBody(css, part).flex, ruleBody(css, part).width], part).toEqual(["none", undefined]);
  });

  it("the new-task form keeps the card's distance from the dialog's edges, and its fields one distance from each other", () => {
    const css = readStyles("tasks.css");
    expect([ruleBody(css, ".tasks__compose").width, ruleBody(css, ".tasks__compose-body > .form__types")["margin-bottom"]]).toEqual(["min(540px, calc(100% - 24px))", "0"]);
  });

  it("a press anywhere on the row is its own control's, under what is a control or has a tip", () => {
    const css = readStyles("tasks.css");
    expect(css).toMatch(/button\.tasks__row-open::before \{[^}]*position: absolute;\s*inset: 0;/);
    expect([ruleBody(css, ".tasks__row").position, ruleBody(css, ".tasks__row-open").position]).toEqual(["relative", undefined]);
    const above = css.match(/([^{}]*)\{\s*position: relative;\s*\}/)?.[1] ?? "";
    for (const part of [".tasks__row-mark", ".tasks__row .status-ring-box", ".tasks__row-label", ".tasks__row-signs", ".tasks__subtasks", ".tasks__row-who--none", ".team-dot", ".tasks__row-age"]) expect(above).toContain(part);
  });

  it("a closed row says everything in the quiet ink, never fainter than a person can read, and a shade brighter on a lighter ground", () => {
    const css = readStyles("tasks.css");
    expect(ruleBody(css, ".tasks__row")["--tasks-row-quiet"]).toBe("var(--kd-text-3)");
    for (const lighter of [".tasks__row:hover", ".tasks__row--open"]) expect(ruleBody(css, lighter)["--tasks-row-quiet"], lighter).toBe("var(--kd-text-2)");
    const quiet = css.match(/([^{}]*)\{\s*color: var\(--tasks-row-quiet\);\s*\}/)?.[1] ?? "";
    for (const part of ["title", "who", "label"]) expect(quiet).toContain(`.tasks__row--closed .tasks__row-${part}`);
    // The id and the age wear it on every row, and the priority's bars on a closed one.
    expect([ruleBody(css, ".tasks__row-id").color, ruleBody(css, ".tasks__row-age").color]).toEqual(["var(--tasks-row-quiet, var(--kd-text-3))", "var(--tasks-row-quiet)"]);
    expect(ruleBody(css, ".tasks__row--closed")["--tasks-priority"]).toBe("var(--tasks-row-quiet)");
  });

  it("the mark of a task with others under it is violet on every row, a closed one too", () => {
    const css = readStyles("tasks.css");
    const mark = ruleBody(css, ".kd-tag.tasks__epic-chip");
    expect([mark.color, mark["border-color"]]).toEqual(["var(--kd-epic)", "var(--kd-epic-line)"]);
    expect(css).not.toMatch(/\.tasks__row--closed[^,{]*\.tasks__epic-chip/);
  });

  it("what is picked in the card and the form is read whole, the arrow and a tag's × at its first line", () => {
    const css = readStyles("tasks.css");
    const words = ruleBody(css, ".tasks__detail .dropdown__label");
    expect([words["white-space"], words.overflow, words["overflow-wrap"]]).toEqual(["normal", "visible", "anywhere"]);
    for (const line of [".tasks__detail .dropdown__button", ".tasks__chips > .kd-tag"]) expect(ruleBody(css, line)["align-items"], line).toBe("flex-start");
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

  it("a struck id has its line at the middle of its digits, in its own ink, and not where the font puts one", () => {
    const struck = ruleBody(readStyles("tasks.css"), ".tasks__link-row--resolved .tasks__row-id");
    expect([struck.background, struck["text-decoration"]]).toEqual(["linear-gradient(currentColor, currentColor) center / 100% 1px no-repeat", undefined]);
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
    for (const [layer, className] of [["tasks__list-pinned", "tasks__group"], ["tasks__work-pinned", "tasks__work"]]) {
      const heading = document.createElement("button");
      heading.className = `${className} tasks__drop--no`;
      const label = document.createElement("span");
      heading.append(label);
      mount(layer).append(heading);
      expect([getComputedStyle(heading).opacity, getComputedStyle(label).opacity], className).toEqual(["1", "0.45"]);
    }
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

  it("an inline value too long for its line ends in an ellipsis", () => {
    // As a flex item it shrinks too: a long value held it wide and pushed what stands after it off the line.
    expect(ruleBody(readStyles("form.css"), ".dropdown--inline")["min-width"]).toBe("0");
    const label = ruleBody(readStyles("form.css"), ".dropdown--inline .dropdown__label");
    // Shrinks to the line, and only then: as wide as its words while they fit.
    expect([label.flex, label["min-width"]]).toEqual(["0 1 auto", "0"]);
    expect(label["white-space"]).toBeUndefined();
    const line = ruleBody(readStyles("form.css"), ".dropdown__label");
    expect([line["white-space"], line.overflow, line["text-overflow"]]).toEqual(["nowrap", "hidden", "ellipsis"]);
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

describe("what has a tip of its own in the list", () => {
  it("takes no pointer while a row is dragged over it, and the row and the heading themselves do", () => {
    const row = '<div class="tasks__row"><span class="tasks__row-control"></span></div><div class="tasks__group-box"><span class="tasks__work-words"></span></div>';
    const taken = (stage: string) => {
      const host = mount(stage);
      host.innerHTML = row;
      return [".tasks__row", ".tasks__group-box", ".tasks__row-control", ".tasks__work-words"].map((selector) => getComputedStyle(present(host.querySelector(selector), selector)).pointerEvents === "none");
    };
    expect(taken("tasks")).toEqual([false, false, false, false]);
    expect(taken("tasks tasks--dragging")).toEqual([false, false, true, true]);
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
    const work = mount("tasks__work-pinned");
    expect([item("tasks__work tasks__drop--over"), item("tasks__work tasks__drop--over", work)].map((el) => getComputedStyle(el).backgroundColor)).toEqual([tint, tint]);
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

it("takes what has no room in the head to the next line whole, and ends where the open card would start, card or no card", () => {
  const css = readStyles("tasks.css");
  // Its own rule, after the one it shares with the head's right part.
  const lead = ruleBody(css, ".tasks__head-lead", css.indexOf(".tasks__head-lead,") + 60);
  expect([lead["flex-wrap"], lead["max-width"]]).toEqual(["wrap", "calc(100% - var(--tasks-card) + 4px)"]);
  expect(ruleBody(css, ".tasks__head-lead > *")["max-width"]).toBe("100%");
  // Longer than a whole line, a name takes more of them.
  expect(css).toMatch(/\.tasks__head-lead \.kd-one-line,\s*\.tasks__head-lead \.dropdown__label,[^{]*\{\s*overflow: visible;\s*overflow-wrap: anywhere;\s*white-space: normal;/);
  // Nothing in the head asks whether a card is open.
  expect(css).not.toContain("beside-card");
  // The first line stands where it did when there is a second.
  expect([ruleBody(css, ".tasks__head")["align-items"], ruleBody(css, ".tasks__head-trail", css.indexOf(".tasks__head-lead > *")).height]).toEqual(["flex-start", "28px"]);
  expect(css).toMatch(/\.tasks__title,\s*\.tasks__place \{\s*line-height: 28px;/);
  expect(ruleBody(css, ".tasks__head-lead > .tasks__search")["min-width"]).toBe("120px");
});

describe("the list by parent", () => {
  it("stands a level 14px in from the one over it, and has two such steps at most", () => {
    const css = readStyles("tasks.css");
    const inAt = [".tasks__branch", ".tasks__branch--1", ".tasks__branch--2"].map((level) => ruleBody(css, level)["--tasks-branch-in"]);
    expect(inAt).toEqual(["0px", "14px", "28px"]);
    expect(css).not.toContain(".tasks__branch--3");
    expect(ruleBody(css, ".tasks__branch")["padding-left"]).toBe("calc(28px + var(--tasks-branch-in))");
  });

  it("has the chevron over the row's press, in the room before the row", () => {
    const lead = ruleBody(readStyles("tasks.css"), ".tasks__row-lead");
    expect([lead.position, lead["z-index"], lead.left, lead.width]).toEqual(["absolute", "1", "calc(4px + var(--tasks-branch-in))", "22px"]);
  });

  it("says the whole title of the task a level up", () => {
    const up = ruleBody(readStyles("tasks.css"), ".tasks__top-up");
    expect([up["white-space"], up["overflow-wrap"], up.height]).toEqual(["normal", "anywhere", "auto"]);
  });
});

describe("the state of a task's agent as the way to its pane", () => {
  const css = readStyles("tasks.css");
  const way = ".tasks__holder-line .kd-btn";

  it("stands where the plain one does, no higher for being a button, its arrow whole beside words of two lines", () => {
    const { "margin-left": out, "padding-left": room, "text-align": align } = ruleBody(css, way);
    expect([out, room, align]).toEqual(["-6px", "6px", "left"]);
    expect(ruleBody(readStyles("button.css"), ".kd-btn--ghost").padding).toBe("4px");
    expect(ruleBody(css, `${way} .tasks__holder-state`).margin).toBe("-4px 0");
    expect(ruleBody(css, `${way} > svg`).flex).toBe("none");
  });

  it("is read while it leads nowhere: its arrow alone is dimmed", () => {
    expect([ruleBody(css, `${way}:disabled`).opacity, ruleBody(css, `${way}:disabled > svg`).opacity]).toEqual(["1", "0.5"]);
  });
});

describe("a box the app gives the keyboard", () => {
  it("draws no ring, but the card's body, which is a stop of Tab: its own rule outweighs", () => {
    expect(ruleBody(readStyles("base.css"), ":where([data-handoff])")).toEqual({ outline: "none" });
    expect(ruleBody(readStyles("tasks.css"), ".tasks__detail-body:focus-visible").outline).toBe("1px solid var(--kd-focus)");
    // Every other box of a handoff leaves it to that one rule.
    expect(appCss).not.toMatch(/\.(tasks__list|tasks__box-list|browser__list)(:focus|:focus-visible)?\s*[,{][^}]*outline/);
  });
});

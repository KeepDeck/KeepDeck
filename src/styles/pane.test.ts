// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { AgentPaneHeader } from "../components/agent/AgentPaneHeader";
import { PaneExitStrip } from "../components/agent/PaneExitStrip";
import { MinimizedItem } from "../components/deck/MinimizedItem";
import { AppRuntimeProvider } from "../app/runtimeContext";
import { createAgentStatusTracker } from "../app/agentStatusTracker";
import { appCss, px, readStyles, ruleBody } from "./testSupport";
import { paneHeaderView, type KeyboardMark } from "../presentation/paneHeaderView";
import { paneStartView } from "../presentation/sessionStartView";
import { present } from "@keepdeck/plugin-api/testing";
import { instanceOf } from "../testing/values.test-support";

/**
 * The pane's own wrappers, hand-written: mounting the real `AgentPane` costs
 * the module mocks its test file needs (terminal, PTY registry), and this file
 * is about the cascade, not the component. The nesting below is not taken on
 * trust — `AgentPane.test.tsx` asserts that a stopped pane really renders
 * `.pane > .pane__body > .pane__card`, so this fixture cannot quietly outlive
 * the markup it stands in for.
 *
 * The HEADER and the minimized stand-in are not faked at all. They were, and
 * the fake drifted: it dressed the close button in a class the real one never
 * wears. Both render from the shipped components below.
 */
const STOPPED_BODY = `
  <div class="pane pane--idle" data-pane-id="p1">
    <div class="pane__body">
      <div class="pane__card" role="status">
        <span class="pane__exit-title">Stopped</span>
        <span
          class="pane__exit-sub pane__card-path pane__idle-session kd-selectable"
          title="019fbfec-5889-7533-a7b4-6cbb3f2f0f21"
        >Resume session: <span class="pane__idle-session-id">019fbfec-5889-7533-a7b4-6cbb3f2f0f21</span></span>
        <button type="button" class="pane__card-action">Resume</button>
      </div>
    </div>
  </div>
`;

const LONG_BRANCH = "fix/a-deliberately-long-branch-name";

let sheet: HTMLStyleElement;
let root: Root;
let host: HTMLElement;

beforeEach(() => {
  sheet = document.createElement("style");
  sheet.textContent = appCss;
  document.head.append(sheet);
  document.body.innerHTML = "<div id='host'></div>";
  host = present(document.getElementById("host"), "the host element");
  root = createRoot(host);
});

afterEach(() => {
  act(() => root.unmount());
  sheet.remove();
  document.body.innerHTML = "";
});

/** The shipped pane header, with every badge the cluster can hold, its
 * title marked `mark`. */
function renderHeader(mark: KeyboardMark = "plain"): void {
  act(() =>
    root.render(
      createElement(AgentPaneHeader, {
        paneId: "pane-1",
        title: "A deliberately long agent title that has to yield",
        start: paneStartView({}, "/repo"),
        keyboardFocusEnabled: true,
        focused: false,
        solo: false,
        view: paneHeaderView({
          activity: {
            tone: "failed",
            label: "A failure a CLI named at deliberate length",
            sentence: "failed",
            at: 1_754_000_000_000,
          },
          reach: { kind: "running" },
          now: 1_754_000_000_000,
          ctxPct: 100,
          paneLive: true,
          team: { name: "platform", role: "reviewer-1" },
          showTeamName: true,
        }),
        yolo: true,
        task: { id: "task-1231", ring: { fill: 50, tone: "working", label: "In progress" }, more: { text: "+2", label: "" }, box: null, progress: null, tip: [], label: "" },
        onOpenTask: () => {},
        onGiveBack: () => {},
        mark,
        minimize: null,
        keep: false,
        onRename: () => {},
        onMinimize: () => {},
        onKeep: () => {},
        onToggleFocus: () => {},
        onClose: () => {},
        onSelect: () => {},
        onGrab: () => {},
      }),
    ),
  );
}

/** The shipped minimized stand-in, in its tray-chip form. */
function renderStandIn(): void {
  act(() =>
    root.render(
      createElement(
        AppRuntimeProvider,
        {
          runtime: {
            statusTracker: createAgentStatusTracker(),
          },
        },
        createElement(MinimizedItem, {
          paneId: "pane-1",
          title: "A deliberately long agent title that has to yield",
          gitBadge: { label: LONG_BRANCH, title: LONG_BRANCH },
          yolo: { launched: true, asked: true },
          label: "Restore the agent",
          active: true,
          onClick: () => {},
        }),
      ),
    ),
  );
}

const styleOf = (selector: string) => {
  const element = document.querySelector(selector);
  expect(element, `no element matched ${selector}`).not.toBeNull();
  return getComputedStyle(instanceOf(element, HTMLElement, "element"));
};

function mountBody(): void {
  host.innerHTML = STOPPED_BODY;
}

describe("pane layout", () => {
  it("lets a status card shrink to the pane, so its longest line ellipsizes inside it", () => {
    // The bug this pins: `.pane__card` had no `min-width`, so its automatic
    // minimum was its min-content width — and its widest line is a session id
    // set in `white-space: nowrap`, which contributes its full width. The card
    // floored at the id and grew past a third-width pane, painting its opaque
    // background over the neighbour and over the docked dock beside the deck.
    //
    // The two halves are asserted together because neither is worth anything
    // alone. `max-width: 80%` resolves against the CARD, so while this very
    // line floored the card the percentage meant 80% of the overflow — the ids
    // were cut mid-uuid, past the pane edge, with no ellipsis in sight. And one
    // `auto` anywhere in the chain restores that floor, which no layout engine
    // available here would notice.
    mountBody();

    for (const selector of [".pane", ".pane__body", ".pane__card"]) {
      expect(
        Number.parseFloat(styleOf(selector).minWidth),
        `${selector} keeps a min-content floor`,
      ).toBe(0);
    }

    const line = styleOf(".pane__idle-session");
    expect(line.maxWidth).toBe("80%");
    expect(line.overflow).toBe("hidden");
    expect(line.textOverflow).toBe("ellipsis");
    expect(line.whiteSpace).toBe("nowrap");
  });

  it("lets a status card keep to the pane's height down the body's column", () => {
    // The body is a column (the exit strip follows what fills it), so a
    // card's automatic floor is now its content's HEIGHT: a card taller than
    // a short pane would grow past the pane's foot instead of centring in it.
    mountBody();

    expect(Number.parseFloat(styleOf(".pane__card").minHeight)).toBe(0);
  });

  it("puts the exit strip under what fills the body, in its flow", () => {
    // Under the terminal, not over it: the terminal ends above the strip, so
    // its last output stays in view and scrollable.
    act(() =>
      root.render(
        createElement(
          "div",
          { className: "pane__body" },
          createElement("div", { className: "terminal-hole" }),
          createElement(PaneExitStrip, {
            view: {
              title: "Agent exited",
              detail: "exit code 1",
              actions: [{ act: { kind: "restart", mode: "fresh" }, label: "Restart agent", tone: "primary", disabled: false }],
              alerts: [],
            },
            onAct: () => {},
          }),
        ),
      ),
    );

    expect(styleOf(".pane__body").flexDirection).toBe("column");
    expect(styleOf(".terminal-hole").flexGrow).toBe("1");
    const strip = styleOf(".pane__exit");
    // Unset reads "" here: the strip is not lifted out of the body's flow.
    expect(["", "static"]).toContain(strip.position);
    expect(strip.flexShrink).toBe("0");
    expect(strip.flexGrow).toBe("0");
    // What ended it gives way, on one line, before the strip outgrows the pane.
    const detail = styleOf(".pane__exit-detail");
    expect([detail.minWidth, detail.whiteSpace, detail.textOverflow]).toEqual(["0", "nowrap", "ellipsis"]);
  });

  it("stops a pane painting past its own edge, without making it scrollable", () => {
    // The floor behind the fix above rather than a restatement of it: sizing
    // decides what SHOULD fit, this decides what happens when something
    // doesn't: a card that outsizes its pane would paint over the tile next
    // door.
    //
    // `hidden` would satisfy the first half and break the terminal: it makes
    // the pane a scroll container, and the hole's textarea, which takes the
    // keystrokes, stands at the caret's cell, so focusing it at an edge could
    // scroll the tile, and its terminal's hole with it. Only `clip` clips
    // without scrolling.
    mountBody();

    expect(styleOf(".pane").overflow).toBe("clip");
  });
});

describe("pane header", () => {
  it("yields the title, never the badge and control cluster", () => {
    // Flexbox shares a shortfall across EVERY shrinkable item, so the cluster
    // shrank alongside the title — and could not pass the pressure on, since
    // its buttons are all flex-none. They overflowed its box and the bar's
    // clip cut maximize and close: exactly the two the collapse cascade
    // promises never to hide. Shedding controls is the cascade's job at its
    // own breakpoints, not something a shortfall gets to improvise.
    renderHeader();

    expect(styleOf(".pane__identity").flexShrink).toBe("1");
    expect(styleOf(".pane__actions").flexShrink).toBe("0");
  });

  it("stays under the app bar and still holds its window controls", () => {
    const paneCss = readStyles("pane.css");
    const header = px(ruleBody(paneCss, ".pane__bar").height);
    expect(header).toBeLessThan(px(ruleBody(readStyles("deck.css"), ".deck__bar").height));
    expect(header).toBeGreaterThan(px(ruleBody(paneCss, ".pane__action").height));
  });

  it("centres every window-control glyph on whole pixels", () => {
    // Even box, even glyph: an odd one in an even box sits half a pixel off
    // and renders soft. The ✕ and the arrows are one family and match.
    const paneCss = readStyles("pane.css");
    const baseCss = readStyles("base.css");
    const sites: [string, string][] = [
      [paneCss, ".pane__action"],
      [baseCss, ".ui-close"],
    ];
    for (const [css, selector] of sites) {
      const box = px(ruleBody(css, selector).width);
      const glyph = px(ruleBody(css, `${selector} svg`).width);
      expect((box - glyph) % 2, selector).toBe(0);
      expect(box, selector).toBe(px(ruleBody(paneCss, ".pane__action").width));
    }
  });

  it("sheds the task, context and role, then the state word, before the cluster outgrows the bar", () => {
    // The promise the ladder states in words — maximize and close never hide —
    // and the arithmetic that has to hold for it to be true. Nothing in the
    // cluster shrinks, so whatever it still carries when the bar runs out is
    // what the bar's clip cuts, from the right, where those two buttons are.
    // Read out of the source rather than restated, so widening a control
    // without widening its rung fails instead of shipping.
    const paneCss = readStyles("pane.css");
    const gap = px(ruleBody(paneCss, ".pane__actions").gap);
    const button = px(ruleBody(paneCss, ".pane__action").width);
    const close = px(ruleBody(readStyles("base.css"), ".ui-close").width);
    const state = px(ruleBody(paneCss, ".pane__state")["max-width"]);
    const yolo = px(ruleBody(readStyles("badges.css"), ".yolo-mark").width);
    const ctx = px(ruleBody(paneCss, ".pane__ctx").width);
    const barGap = px(ruleBody(paneCss, ".pane__bar").gap);
    // What the identity keeps with its title and role ellipsized away.
    const idGap = px(ruleBody(paneCss, ".pane__identity").gap);
    const identity =
      px(ruleBody(paneCss, ".pane__status").width) +
      px(ruleBody(paneCss, ".pane__agent")["font-size"]) +
      2 * idGap;
    const width = (items: number[]) =>
      items.reduce((a, b) => a + b, 0) + gap * (items.length - 1) + barGap + identity;

    const rungOpening = (selector: string) =>
      Number(
        new RegExp(
          `@container[^{(]*\\(max-width: (\\d+)px\\)\\s*\\{\\s*\\${selector}[\\s,{]`,
        ).exec(paneCss)?.[1],
      );
    const ctxRung = rungOpening(".pane__ctx");
    const stateRung = rungOpening(".pane__state");
    expect(ctxRung, "the context rung is gone").toBeGreaterThan(0);
    expect(stateRung, "the state-word rung is gone").toBeGreaterThan(0);

    // Everything with the task in it, down to the task's rung, the first.
    const taskRung = rungOpening(".pane__task");
    const task = px(ruleBody(paneCss, ".pane__task")["max-width"]);
    expect(taskRung).toBeGreaterThanOrEqual(width([state, ctx, yolo, button, button, close]) + task + idGap);
    expect(taskRung).toBeGreaterThan(ctxRung);
    // Everything else, down to the context rung.
    expect(ctxRung).toBeGreaterThanOrEqual(width([state, ctx, yolo, button, button, close]));
    // Without context, down to the state-word rung.
    expect(stateRung).toBeGreaterThanOrEqual(width([state, yolo, button, button, close]));
    // And context goes first: the state word says a person is needed.
    expect(ctxRung).toBeGreaterThan(stateRung);
  });

  it("lets how far the subtasks have come take no room from the name, the role or the task, nor be seen in part", () => {
    const paneCss = readStyles("pane.css");
    const done = ruleBody(paneCss, ".pane__task-done");
    const shrinks = (selector: string) => Number(ruleBody(paneCss, selector).flex.split(" ")[1]);
    // A share so small that what it leaves to the name is under a pixel's part.
    expect(shrinks(".pane__task-done")).toBeGreaterThanOrEqual(100_000 * Math.max(shrinks(".pane__title"), shrinks(".pane__role")));
    expect(ruleBody(paneCss, ".pane__task").flex).toBe("none");
    // The place that joins them for the pointer has no box to shrink by.
    expect(ruleBody(paneCss, ".kd-tip__anchor.pane__task-place")).toEqual({ display: "contents" });
    expect(done).toMatchObject({ "flex-wrap": "wrap", "min-width": "0", overflow: "hidden" });
    // Out of its room it takes back the gap before it, too.
    expect(done["margin-left"]).toBe(`-${ruleBody(paneCss, ".pane__identity").gap}`);
    // Only what is not the first on its line wraps out of sight.
    expect(paneCss).toMatch(/\.pane__task-done::before \{\s*content: "";\s*height: 100%;\s*\}/);
  });

  it("says where the keys go by the title's font alone — no bar, no fill, no rim, no width", () => {
    const paneCss = readStyles("pane.css");
    expect(ruleBody(paneCss, ".pane__title--dim")).toEqual({ color: "var(--kd-text-2)" });
    expect(ruleBody(paneCss, ".pane__title--here")).toEqual({ "font-weight": "700" });
    expect(ruleBody(paneCss, ".pane__title--away")).toEqual({
      "font-weight": "700",
      color: "var(--kd-text-2)",
      "text-decoration": "underline dashed",
      "text-underline-offset": "3px",
    });
    // Through the real cascade, on the shipped header.
    renderHeader("here");
    expect(styleOf(".pane__title").fontWeight).toBe("700");
    renderHeader("plain");
    expect(styleOf(".pane__title").fontWeight).toBe("500");
    renderHeader("away");
    expect(styleOf(".pane__title").textDecoration).toContain("dashed");
  });

  it("never squeezes a badge below its own glyph", () => {
    // The chip cannot defend itself: the shared `.chip` sets `min-width: 0`
    // (chip.css), so a shrinkable branch badge collapses past its icon into a
    // sliver — still wearing `border-radius: 999px`, so it reads as a vertical
    // stadium with the glyph clipped off centre. pane.css claimed the opposite
    // ("No min-width:0 — the chip must never shrink below its icon") while
    // declaring nothing that made it true.
    //
    // Both surfaces, because the header and the tray stand-in deliberately
    // draw from one set of badges (ui-kit badges.tsx) and a fix to one of them
    // is a drift from the other. Neither declares it any more — the primitive
    // does, once, which is the point: a new chip in a shrinkable row inherits
    // the fix instead of the trap.
    renderHeader();
    expect(styleOf(".pane__yolo").flexShrink).toBe("0");

    renderStandIn();
    expect(styleOf(".minimized__yolo").flexShrink).toBe("0");
  });
});

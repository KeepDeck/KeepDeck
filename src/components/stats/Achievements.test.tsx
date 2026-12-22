// @vitest-environment happy-dom
import { act, createElement } from "react";
import { ledgerOf } from "../../domain/usage/history/ledger.testSupport";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { UsageRow } from "../../domain/usage/history/event";
import {
  TEST_NOW,
  usageEvent as baseEvent,
  type UsageRowOverrides,
} from "../../domain/usage/history/event.testSupport";
import { readStyles, ruleBody } from "../../styles/testSupport";
import { Achievements } from "./Achievements";
import { present } from "@keepdeck/plugin-api/testing";
import { elementOf } from "../../testing/values.test-support";

/** The kept awards are the notifier's, through the runtime; these cases are
 * about the ledger's own crossings, so none is kept. */
vi.mock("../../app/useKeptAchievements", () => ({ useKeptAchievements: () => new Set<string>() }));

/** The gallery takes one prop and computes everything else from the ledger,
 * so it is mounted directly: no history mock, no dialog shell, no tab click
 * between the assertion and the thing asserted. */

const NOW = TEST_NOW;
const usageEvent = (over: UsageRowOverrides = {}): UsageRow =>
  baseEvent({
    capturedAt: NOW,
    tokens: { input: 1_000, output: 100, cacheRead: 500 },
    costUsd: 0.25,
    ...over,
  });

describe("Achievements", () => {
  let root: Root;
  let host: HTMLElement;

  beforeEach(() => {
    // Fake timers throughout: the tips open on a hover-intent pause, and a
    // suite that switches clocks mid-test cannot mock the date first.
    vi.useFakeTimers();
    vi.setSystemTime(NOW);
    document.body.innerHTML = "<div id='host'></div>";
    host = present(document.getElementById("host"), "the #host element");
    root = createRoot(host);
  });

  afterEach(() => {
    act(() => root.unmount());
    vi.restoreAllMocks();
    vi.useRealTimers();
  });

  /** One million tokens and a quarter of a dollar: the first tokens tier is
   * won, its successor is under way, and everything above is locked. */
  const render = (events: UsageRow[] = [usageEvent({ tokens: { input: 2_000_000 } })]) =>
    act(() => root.render(createElement(Achievements, { ledger: ledgerOf(events) })));

  const cards = () => [...host.querySelectorAll(".stats__achievement")];
  const card = (text: string) =>
    present(cards().find((item) => item.textContent?.includes(text)), "the matching card");

  it("splits the gallery into In progress, Earned and Locked", () => {
    render();

    const sections = [...host.querySelectorAll(".stats__section")];
    const byTitle = (title: string) =>
      present(sections.find(
        (section) => section.querySelector("h3")?.textContent === title,
      ), "the h3 element");
    const inProgress = byTitle("In progress");
    const earned = byTitle("Earned");
    const locked = byTitle("Locked");

    // The sections appear in that order — in-progress goals lead.
    expect(sections.indexOf(inProgress)).toBeLessThan(sections.indexOf(earned));
    expect(sections.indexOf(earned)).toBeLessThan(sections.indexOf(locked));

    expect(earned.textContent).toContain("First Million");
    expect(earned.textContent).toContain("earned Jul 22, 2026");
    expect(earned.textContent).toContain("Hello, Agent");

    // One goal per ladder, with progress…
    expect(inProgress.textContent).toContain("Picking Up Steam");
    expect(inProgress.textContent).toContain("2M / 25M");
    expect(inProgress.textContent).toContain("First Tenner");
    expect(inProgress.textContent).toContain("$0.25 / $10");
    // …while the tiers beyond it are visible but inert: present in Locked,
    // without a progress bar.
    expect(locked.textContent).toContain("Heavy Rotation");
    expect(locked.textContent).toContain("Token Tycoon");
    expect(locked.querySelector(".stats__achievement-progress")).toBeNull();
    expect(locked.querySelector(".stats__achievement--future")).not.toBeNull();
  });

  it("names each card's level in a class, and names it correctly", () => {
    render();

    // Every card declares a level — the dress is how the gallery reads, and
    // the class is the only part of it a DOM can see.
    for (const item of cards()) {
      expect(
        [...item.classList].some((name) =>
          /^stats__achievement--(common|uncommon|rare|epic|legendary)$/.test(name),
        ),
        item.textContent ?? "",
      ).toBe(true);
    }
    // Named tiers, not "one of the five": the level is computed from the
    // threshold, so an assertion that accepts any answer accepts a bug.
    expect(card("First Million").className).toContain(
      "stats__achievement--common",
    );
    expect(card("Heavy Rotation").className).toContain(
      "stats__achievement--rare",
    );
    expect(card("Token Tycoon").className).toContain(
      "stats__achievement--legendary",
    );
  });

  it("gives every decorative layer the class that keeps content rules off it", () => {
    render();
    const earned = card("First Million");
    expect(earned.querySelector(".stats__achievement-dress")).not.toBeNull();
    expect(earned.querySelector(".stats__achievement-rim")).not.toBeNull();
    // Without this class the layer joins the flow. The ember canvas is what
    // that cost: captured by the card's content rule it grew the card whose
    // height its own bitmap is measured from, and the pair ran away.
    for (const layer of earned.querySelectorAll(
      ".stats__achievement-dress, .stats__achievement-rim, .stats__achievement-embers",
    )) {
      expect(layer.classList.contains("stats__achievement-layer")).toBe(true);
    }
  });

  /** The widest a badge may sit from its level's pace. Written out rather
   * than imported from the component: the requirement is that no card runs
   * MORE than a twentieth off, and a test that imports the constant it is
   * checking only restates the formula. */
  const DRIFT_BAND = 0.05;

  const rimOf = (item: Element) =>
    elementOf(item, ".stats__achievement-rim", HTMLElement);

  /** The rims of the levels that actually light a runner. The two numbers
   * ride EVERY rim — which levels show one is the stylesheet's question, not
   * this file's — but these are the cards where a shared animation was the
   * visible defect. */
  const runnerRims = () =>
    cards()
      .filter((item) => /stats__achievement--(epic|legendary)\b/.test(item.className))
      .map(rimOf);

  const valuesOf = (property: string) =>
    runnerRims().map((rim) => Number(rim.style.getPropertyValue(property)));

  it("starts each running badge somewhere of its own, at a pace of its own", () => {
    render();

    const phases = valuesOf("--rim-phase");
    const drifts = valuesOf("--rim-drift");
    expect(drifts.length).toBeGreaterThan(1);

    // WHERE it starts. This is what a reader sees in the first frame: at one
    // shared phase the whole row leaves the top corner together, and a few
    // percent of pace difference takes tens of seconds to show. A fraction
    // of one turn, so anything outside [0, 1) is a bug in the derivation.
    for (const phase of phases) {
      expect(Number.isFinite(phase)).toBe(true);
      expect(phase).toBeGreaterThanOrEqual(0);
      expect(phase).toBeLessThan(1);
    }
    // Spread across the border, not merely unequal: values differing in the
    // twelfth decimal are the same lockstep with a longer number in it.
    // Two thirds is the loosest claim worth making — it says "spread"
    // without pinning today's catalog.
    expect(Math.max(...phases) - Math.min(...phases)).toBeGreaterThan(2 / 3);

    // HOW FAST. The phase separates them now; the pace is what stops them
    // meeting again, so both have to hold.
    for (const drift of drifts) {
      expect(Number.isFinite(drift)).toBe(true);
      expect(Math.abs(drift - 1)).toBeLessThanOrEqual(DRIFT_BAND);
    }
    expect(new Set(drifts).size).toBe(drifts.length);
    expect(Math.max(...drifts) - Math.min(...drifts)).toBeGreaterThan(DRIFT_BAND);

    // Derived from the badge, never rolled: a fresh draw per render would
    // move the light to another point of the border, mid-flight, every time
    // the ledger moved.
    render();
    expect(valuesOf("--rim-phase")).toEqual(phases);
    expect(valuesOf("--rim-drift")).toEqual(drifts);
  });

  it("hands both numbers to the very properties the stylesheet reads", () => {
    // Two languages, one pair of names, and each half is self-consistent
    // without the other: a test per side would keep passing through a
    // rename, while the sheet's `var()` quietly fell back — every card at
    // its level's pace, from the top, which is the lockstep this removed.
    // So ONE test reads the names off the rendered card and looks for THOSE
    // names in the sheet.
    render();
    const style = rimOf(card("First Million")).getAttribute("style") ?? "";
    const properties = [...style.matchAll(/(--[\w-]+)\s*:/g)].map((match) => match[1]);
    expect(properties.length, `no custom property in "${style}"`).toBeGreaterThan(0);

    const css = readStyles("stats-achievements.css");
    const rim = ruleBody(css, ".stats__achievement-rim::before");
    const read = Object.values(rim).join(" ");
    for (const property of properties) {
      expect(read, `${property} is written but never read`).toContain(`var(${property}`);
    }

    // The offset is a delay the shorthand above would reset to zero, so the
    // order of these two declarations is the whole effect — and source order
    // is a thing no rendered DOM can be asked about.
    const declarations = Object.keys(rim);
    expect(declarations.indexOf("animation-delay")).toBeGreaterThan(
      declarations.indexOf("animation"),
    );

    // A level states its PERIOD and never a duration: an `animation-duration`
    // here would win over the shorthand above and drop the drift for this
    // level alone — half the gallery back in step, the other half not.
    const legendary = ruleBody(
      css,
      ".stats__achievement--legendary .stats__achievement-rim::before",
    );
    expect(legendary["animation-duration"]).toBeUndefined();
    expect(legendary["--rim-period"]).toBeDefined();
  });

  it("lights embers on an earned legendary alone, never on the promise of one", () => {
    // A locked tier keeps the colour of the level it will be and gives up
    // every effect. Only this half is visible to a DOM — the rest is the
    // stylesheet's, and vitest loads no stylesheet, so a test that looked
    // for a missing dress would pass against any card at all, earned or not.
    render([usageEvent({ tokens: { input: 1e9 } })]);

    const won = card("Supernova"); // a billion tokens in one day
    expect(won.className).toContain("stats__achievement--legendary");
    expect(won.className).not.toContain("stats__achievement--locked");
    expect(won.querySelector(".stats__achievement-embers")).not.toBeNull();

    const promised = card("Token Tycoon");
    expect(promised.className).toContain("stats__achievement--legendary");
    expect(promised.className).toContain("stats__achievement--locked");
    expect(promised.querySelector(".stats__achievement-embers")).toBeNull();
  });

  describe("at rest", () => {
    const RESTING = "stats__achievement--resting";
    /** Every observer the gallery made, with what each watches. */
    let gates: { seen: Element[]; report: (visible: boolean) => void }[];

    beforeEach(() => {
      gates = [];
      vi.stubGlobal(
        "IntersectionObserver",
        class {
          seen: Element[] = [];
          constructor(callback: (entries: { isIntersecting: boolean }[]) => void) {
            gates.push({ seen: this.seen, report: (visible) => callback([{ isIntersecting: visible }]) });
          }
          observe(element: Element) {
            this.seen.push(element);
          }
          disconnect() {
            this.seen.length = 0;
          }
        },
      );
    });
    afterEach(() => vi.unstubAllGlobals());

    const setHidden = (hidden: boolean) => {
      vi.spyOn(document, "hidden", "get").mockReturnValue(hidden);
      act(() => void document.dispatchEvent(new Event("visibilitychange")));
    };

    it("rests a badge scrolled out of sight, alone, by its one observer", () => {
      render([usageEvent({ tokens: { input: 1e9 } })]);
      expect(gates).toHaveLength(cards().length);
      const won = card("Supernova");
      const own = gates.filter((gate) => gate.seen.some((element) => won.contains(element)));
      expect(own).toHaveLength(1);
      // The embers reach past the card: while they show, the badge moves.
      expect(own[0].seen).toEqual([won.querySelector(".stats__achievement-embers")]);

      act(() => own[0].report(false));
      expect(cards().filter((item) => item.classList.contains(RESTING))).toEqual([won]);
      act(() => own[0].report(true));
      expect(won.classList.contains(RESTING)).toBe(false);
      // Still the same one: a render makes no other.
      expect(gates).toHaveLength(cards().length);
    });

    it("rests the whole gallery while the window is hidden", () => {
      render();
      setHidden(true);
      expect(cards().every((item) => item.classList.contains(RESTING))).toBe(true);
      setHidden(false);
      expect(cards().some((item) => item.classList.contains(RESTING))).toBe(false);
    });

    it("holds every layer of a badge that moves", () => {
      const css = readStyles("stats-achievements.css");
      // The rules that set something moving, by the layer they are about.
      const moving = [...css.matchAll(/([^{};]+)\{([^{}]*)\}/g)]
        .filter(([, , body]) => /(^|[;\s])animation:(?!\s*none)/.test(body))
        .map(([, selector]) => present(/(?:\.stats__achievement-[a-z]+)?::?[a-z]+$/.exec(selector.trim()), selector)[0]);
      expect(moving).toHaveLength(3);
      const held = present(/([^{}]+)\{\s*animation-play-state: paused !important;\s*\}/.exec(css), "the pausing rule")[1]
        .split(",")
        .map((selector) => selector.trim());
      for (const layer of moving) {
        const joint = layer.startsWith("::") ? "" : " ";
        expect(held).toContain(`.${RESTING}${joint}${layer}`);
      }
    });
  });

  it("marks a re-earned top as an ordinal, never as a multiplier", () => {
    render();
    const named = (mark: string) =>
      cards().some((item) => item.textContent?.includes(`Token Tycoon ${mark}`));
    // Both re-earned tokens tops are named, and by an ordinal.
    expect(named("II")).toBe(true);
    expect(named("III")).toBe(true);
    // "×2" would claim twice the amount; the second top sits at ten times
    // the first, so the mark must not do arithmetic.
    for (const item of cards()) {
      expect(item.textContent).not.toContain("×");
    }
  });

  it("names the level in the tooltip, where colour alone would leave a reader out", () => {
    render();
    hover(card("First Million"));
    expect(tooltip()).toContain("Common");
    hover(card("First Million"), "mouseout");
    hover(card("Token Tycoon"));
    expect(tooltip()).toContain("Legendary");
  });

  it("carries the level as text a reader can reach without a mouse", () => {
    // A tip that opens on hover is a tip a keyboard never opens. Every level
    // is spelled out on the card itself, out of sight — the one place the
    // fact is available to someone who cannot use the colour.
    render([usageEvent({ tokens: { input: 1e9 } })]);
    const said = (item: Element) =>
      item.querySelector(".kd-sr")?.textContent ?? "";
    expect(said(card("First Million"))).toBe("Common");
    expect(said(card("Heavy Rotation"))).toBe("Rare");
    // "Marathon" would match "Marathon Session" too — a different tier at a
    // different level.
    expect(said(card("Leviathan"))).toBe("Epic");
    expect(said(card("Supernova"))).toBe("Legendary");
    // One line per card, not one per level: the four assertions above are
    // what pin the word itself. That it is INVISIBLE is the stylesheet's
    // doing, and no DOM in this suite loads a stylesheet.
    expect(card("Supernova").querySelectorAll(".kd-sr")).toHaveLength(1);
  });

  it("carries a hover tooltip with exact numbers on every card", () => {
    render();
    // Tips live behind the shared Tooltip: nothing renders until the
    // hover-intent pause passes, then the layer PORTALS to the body so the
    // scroller cannot clip it.
    expect(document.querySelector('[role="tooltip"]')).toBeNull();

    const steam = card("Picking Up Steam");
    hover(steam);
    expect(tooltip()).toContain("2,000,000 of 25,000,000 — 8%");
    hover(steam, "mouseout");

    const earned = card("First Million");
    hover(earned);
    expect(tooltip()).toContain("Earned Jul 22, 2026");
  });
});

/** The hover-intent pause is the component's, so the test waits it out
 * rather than restating the number. */
function hover(item: Element, type: "mouseover" | "mouseout" = "mouseover") {
  act(() => {
    item.dispatchEvent(new MouseEvent(type, { bubbles: true }));
    vi.advanceTimersByTime(1_000);
  });
}

function tooltip(): string {
  return present(document.querySelector('[role="tooltip"]'), "the [role=\"tooltip\"] element").textContent ?? "";
}

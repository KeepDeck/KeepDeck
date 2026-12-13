// @vitest-environment happy-dom
import { act } from "react";
import { describe, expect, it, vi } from "vitest";
import { teamedWorkspace } from "../domain/deck/reducer.testSupport";

vi.mock("./agent/AgentTerminal", () => ({
  AgentTerminal: vi.fn(() => null),
}));
const sessions = vi.hoisted(() => ({ none: { kind: "none" } }));
vi.mock("../app/usePaneSessionState", () => ({
  usePaneSessionState: () => sessions.none,
}));

import { present } from "@keepdeck/plugin-api/testing";
import { deckStageCallbacks, deckStageProps, mountStage, stageElement } from "./DeckStage.testSupport";

/**
 * The parity reference: today's even grid, tile by tile, as an exact model of
 * the stage's CSS grid lays it out — in f64, with none of the browser's
 * rounding to its 1/64 px layout unit, so a live tile may sit a fraction of a
 * pixel off it. The stage is rendered as it ships — DeckStage under the
 * app's sheets — and what it hands the grid (the track counts, each tile's
 * span, which tiles show, the cascade's gap and padding) is read off the DOM.
 * happy-dom lays nothing out, so the boxes come from a model of CSS grid
 * placement over equal `1fr` tracks: the browser's part, not the product's —
 * the rule that picks the tracks and spans is DeckStage's and `layout.ts`'s,
 * and is only ever read here. What the model takes for granted of the boxes
 * between the stage's corner and a tile is asserted on the same cascade. The
 * file it writes is the reference the even arrangement that replaces this
 * grid must reproduce: it lives beside the frame that is held to it, in
 * crates/arrangement/impl.
 */

/** The stage boxes (`.deck__workspace`) the reference is laid on. Inputs:
 * which window each one stands for is nothing this test reads or holds. */
const STAGES = [
  { width: 742, height: 470 },
  { width: 1382, height: 870 },
  { width: 2502, height: 1410 },
] as const;

const ABOUT =
  "Today's even grid as an exact model of the stage's CSS grid lays it out, in f64 with no rounding " +
  "to the browser's 1/64 px layout unit: for each stage box (.deck__workspace), " +
  "with and without the tray's row, n = 1..16 visible agents, every tile as [x, y, width, height] " +
  "in CSS px from the stage's top-left, in placement order. Written by DeckStage.parity.test.tsx " +
  "from what DeckStage hands the grid and the cascade's gap and padding; the even arrangement " +
  "that replaces this grid must give the same boxes within tolerancePx.";

/** What the cascade gives the grid: one gap both ways, and its padding. */
interface GridChrome {
  gap: number;
  padding: { top: number; right: number; bottom: number; left: number };
}

/** The reference's chrome: the grid's, and the tray's row, which the grid
 * gives up when the tray shows. */
interface Chrome extends GridChrome {
  trayRow: number;
}

type Tile = [x: number, y: number, width: number, height: number];

/** A length the cascade resolved: `6px`, or a bare `0` — one length, whole.
 * Not `px()` from styles/testSupport: that one takes a declaration's leading
 * number, so it would read `6px 7px` as 6, and a bare `0` not at all. */
function length(value: string): number {
  const match = /^(?:(\d+(?:\.\d+)?)px|0)$/.exec(value);
  if (!match) throw new Error(`not a px length: "${value}"`);
  return Number(match[1] ?? 0);
}

/** The count of a `repeat(N, 1fr)` template — the only tracks the model
 * knows: equal flexible ones. */
function tracks(template: string): number {
  const match = /^repeat\((\d+), 1fr\)$/.exec(template);
  if (!match) throw new Error(`the model knows only equal 1fr tracks, got "${template}"`);
  return Number(match[1]);
}

/** The values a box property may hold for the model to stand. happy-dom
 * reports only what the cascade declares, so "" is a property left at its
 * initial value. */
const HOLDS = {
  zero: ["", "0", "0px"],
  auto: ["", "auto"],
  none: ["", "none"],
  stretch: ["", "auto", "normal", "stretch"],
} as const;

/** The four sides of a property: `margin-*` → `margin-top` … `margin-left`. */
const sides = (pattern: string) =>
  ["top", "right", "bottom", "left"].map((side) => pattern.replace("*", side));

/** The two sides a row's height reads: `margin-*` → `margin-top`, `margin-bottom`. */
const vertical = (pattern: string) => ["top", "bottom"].map((side) => pattern.replace("*", side));

const each = (properties: string[], values: readonly string[]) =>
  Object.fromEntries(properties.map((property) => [property, values]));

/** What one box breaks of what the model takes for granted: each property
 * whose computed value is none of those it may hold. */
function broken(box: Element, holds: Record<string, readonly string[]>): string[] {
  const style = getComputedStyle(box);
  return Object.entries(holds).flatMap(([property, values]) => {
    const value = style.getPropertyValue(property);
    return values.includes(value) ? [] : [`.${box.classList[0]} ${property}: "${value}"`];
  });
}

/**
 * The tray's row: its tallest item — a chip, or the overflow trigger — inside
 * the tray's own padding, all on one line. What that takes for granted of the
 * tray's boxes is asserted here; the one thing happy-dom cannot hold is the
 * label's line, which the sheet keeps below the chips with its small font.
 */
function trayRowOf(tray: Element): number {
  const items = present(tray.querySelector(".deck__tray-items"), "the tray's items");
  const label = present(tray.querySelector(".deck__tray-label"), "the tray's label");
  const row = [...tray.querySelectorAll(".minimized--chip, .minimized-overflow__trigger")];
  expect(row, "the tray's chips").not.toEqual([]);
  const oneLine = { "flex-direction": ["", "row"], "flex-wrap": ["", "nowrap"] };
  const ownHeight = {
    height: HOLDS.auto,
    "min-height": [...HOLDS.zero, "auto"],
    "max-height": HOLDS.none,
  };
  expect([
    ...broken(tray, {
      display: ["flex"],
      ...oneLine,
      ...ownHeight,
      ...each(vertical("border-*-width"), HOLDS.zero),
    }),
    ...broken(items, {
      display: ["flex"],
      ...oneLine,
      ...ownHeight,
      ...each([...vertical("margin-*"), ...vertical("padding-*"), ...vertical("border-*-width")], HOLDS.zero),
    }),
    ...broken(label, {
      ...ownHeight,
      ...each([...vertical("margin-*"), ...vertical("padding-*"), ...vertical("border-*-width")], HOLDS.zero),
    }),
    // A chip's height is its whole box: border and padding inside it.
    ...row.flatMap((item) =>
      broken(item, { "box-sizing": ["border-box"], ...each(vertical("margin-*"), HOLDS.zero) }),
    ),
  ]).toEqual([]);
  const style = getComputedStyle(tray);
  const tallest = Math.max(...row.map((item) => length(getComputedStyle(item).height)));
  return length(style.paddingTop) + tallest + length(style.paddingBottom);
}

/** A tile's column span as the cascade places it — DeckStage's own `span s`
 * or a sheet's — or 1 with no placement at all. */
function spanOf(tile: HTMLElement): number {
  const placement = getComputedStyle(tile).gridColumn;
  if (placement === "") return 1;
  const match = /^span (\d+)$/.exec(placement);
  if (!match) throw new Error(`the model knows only "span s" placement, got "${placement}"`);
  return Number(match[1]);
}

/**
 * CSS grid over `columns` × `rows` equal `1fr` tracks with `gap` between
 * them, inside the grid's padding, its items auto-placed row by row: an item
 * that does not fit what is left of a row starts the next one. Equal tracks
 * hold because no tile has a minimum size of its own (asserted where the
 * model is used).
 */
function lay(
  grid: { width: number; height: number },
  chrome: GridChrome,
  columns: number,
  rows: number,
  spans: readonly number[],
): Tile[] {
  const { gap, padding } = chrome;
  const contentWidth = grid.width - padding.left - padding.right;
  const contentHeight = grid.height - padding.top - padding.bottom;
  const trackWidth = (contentWidth - gap * (columns - 1)) / columns;
  const trackHeight = (contentHeight - gap * (rows - 1)) / rows;
  let row = 0;
  let col = 0;
  return spans.map((span) => {
    if (span > columns) throw new Error(`a span of ${span} over ${columns} tracks`);
    if (col + span > columns) {
      row += 1;
      col = 0;
    }
    if (row >= rows) throw new Error(`tiles past the template's ${rows} rows`);
    const tile: Tile = [
      padding.left + col * (trackWidth + gap),
      padding.top + row * (trackHeight + gap),
      span * trackWidth + (span - 1) * gap,
      trackHeight,
    ];
    col += span;
    return tile;
  });
}

const callbacks = deckStageCallbacks();

/** The stage with `live` agents on the open team's grid and, with `tray`,
 * one more minimized below it. */
function stageWith(live: number, tray: boolean) {
  const ids = Array.from({ length: live + (tray ? 1 : 0) }, (_, i) => `pane-${i + 1}`);
  return stageElement(
    deckStageProps(callbacks, {
      workspaces: [teamedWorkspace("ws-1", ids)],
      viewByWs: { "ws-1": { teamOpen: "team-1", ...(tray && { minimized: [ids[live]] }) } },
      agents: [{ id: "claude", label: "Claude", command: "claude", features: [], installed: true, path: null }],
      specByPane: Object.fromEntries(ids.map((id) => [id, { command: "claude", args: [], env: [] }])),
    }),
  );
}

describe("DeckStage — the even grid's parity reference", () => {
  /** One case: the stage rendered where the app puts it, what it hands the
   * grid read, the boxes laid. */
  function measure(stage: { width: number; height: number }, tray: boolean, n: number) {
    const mounted = mountStage();
    act(() => mounted.root.render(stageWith(n, tray)));
    try {
      const grid = present(document.querySelector<HTMLElement>(".deck__workspace .deck__grid"), "the grid");
      const gridwrap = present(grid.parentElement, "the grid's wrap");
      const workspace = present(gridwrap.parentElement, "the stage box");
      // The stage box's column: the grid's wrap, then the tray when it
      // shows — nothing else takes a share of its height.
      expect([...workspace.children].map((child) => child.className)).toEqual(
        tray ? ["deck__gridwrap", "deck__tray"] : ["deck__gridwrap"],
      );
      // Every item the grid places is a tile: anything else would take a cell.
      expect([...grid.children].filter((child) => !child.matches("section.pane"))).toEqual([]);

      const style = getComputedStyle(grid);
      const chrome: GridChrome = {
        gap: length(style.gap),
        padding: {
          top: length(style.paddingTop),
          right: length(style.paddingRight),
          bottom: length(style.paddingBottom),
          left: length(style.paddingLeft),
        },
      };
      const trayRow = tray ? trayRowOf(present(workspace.querySelector(".deck__tray"), "the tray")) : null;

      const shown = [...grid.children].filter(
        (el): el is HTMLElement => el instanceof HTMLElement && getComputedStyle(el).display !== "none",
      );
      // The model's boxes, from the stage's corner to each tile's edges.
      expect([
        // The stage box is the workspace's own: its column starts at its corner.
        ...broken(workspace, {
          display: ["flex"],
          "flex-direction": ["column"],
          ...each([...sides("padding-*"), ...sides("border-*-width"), "gap", "row-gap"], HOLDS.zero),
        }),
        // The wrap takes all the column but the tray's row, and is the
        // grid's containing block.
        ...broken(gridwrap, {
          position: ["relative"],
          "flex-grow": ["1"],
          ...each([...sides("margin-*"), ...sides("border-*-width")], HOLDS.zero),
        }),
        // The grid fills the wrap, one gap both ways, placed row by row.
        // happy-dom keeps `inset` whole and the sides as declared, so both
        // are held: a later rule or a longhand shows in one of them.
        ...broken(grid, {
          position: ["absolute"],
          display: ["grid"],
          inset: ["0", "0px"],
          ...each([...sides("*"), ...sides("margin-*"), ...sides("border-*-width")], HOLDS.zero),
          ...each(["width", "height"], HOLDS.auto),
          ...each(["max-width", "max-height"], HOLDS.none),
          ...each(["row-gap", "column-gap"], ["", style.gap]),
          "grid-auto-flow": ["", "row"],
        }),
        // Each tile fills its area, and none holds its `1fr` track open by a
        // size of its own: the tracks are equal. No sheet places a tile
        // beyond the span read below: auto-placement row by row is the
        // model's.
        ...shown.flatMap((tile) =>
          broken(tile, {
            ...each(
              ["grid-row", "grid-area", "grid-row-start", "grid-row-end", "grid-column-start", "grid-column-end"],
              HOLDS.auto,
            ),
            ...each(sides("margin-*"), HOLDS.zero),
            ...each(["align-self", "justify-self"], HOLDS.stretch),
            ...each(["width", "height"], HOLDS.auto),
            ...each(["max-width", "max-height"], HOLDS.none),
            ...each(["min-width", "min-height"], ["0", "0px"]),
          }),
        ),
      ]).toEqual([]);

      const tiles = lay(
        { width: stage.width, height: stage.height - (trayRow ?? 0) },
        chrome,
        tracks(grid.style.gridTemplateColumns),
        tracks(grid.style.gridTemplateRows),
        shown.map(spanOf),
      );
      return { chrome, trayRow, tiles };
    } finally {
      mounted.unmount();
    }
  }

  it("lays out n = 1..16 agents on each stage, with and without the tray's row, as the reference holds", async () => {
    let grid: GridChrome | null = null;
    let trayRow: number | null = null;
    const cases: string[] = [];
    for (const stage of STAGES) {
      for (const tray of [false, true]) {
        for (let n = 1; n <= 16; n += 1) {
          const laid = measure(stage, tray, n);
          // One chrome for every case: it is the reference's input as much as the stage.
          grid ??= laid.chrome;
          expect(laid.chrome).toEqual(grid);
          if (laid.trayRow !== null) {
            trayRow ??= laid.trayRow;
            expect(laid.trayRow).toEqual(trayRow);
          }
          cases.push(JSON.stringify({ stage, tray, n, tiles: laid.tiles }));
        }
      }
    }
    const chrome: Chrome = { ...present(grid, "the grid's chrome"), trayRow: present(trayRow, "the tray's row") };
    const reference = [
      "{",
      `  "about": ${JSON.stringify(ABOUT)},`,
      `  "version": 1,`,
      `  "chrome": ${JSON.stringify(chrome)},`,
      `  "tolerancePx": 1e-6,`,
      `  "cases": [`,
      cases.map((line) => `    ${line}`).join(",\n"),
      "  ]",
      "}",
      "",
    ].join("\n");
    // The file holds the model's f64 values to the last digit, so a change
    // that leaves every box the same but moves a value by f64 noise — the
    // same operations in another order — fails here too. Such a diff moves
    // only the last digits, well within tolerancePx, and `-u` takes it.
    await expect(reference).toMatchFileSnapshot("../../crates/arrangement/impl/src/domain/frame/parity.json");
  }, 60_000);
});

// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { teamActsIn, teamedWorkspace } from "../domain/deck/reducer.testSupport";
import { boardsOff, createAgentStatusTracker, createUsageManager } from "../app/testing";
import { AppRuntimeProvider } from "../app/runtimeContext";
import { appCss, pageCss, readStyles, ruleBody } from "../styles/testSupport";

vi.mock("./agent/AgentTerminal", () => ({
  AgentTerminal: vi.fn(() => null),
}));
const sessions = vi.hoisted(() => ({ none: { kind: "none" } }));
vi.mock("../app/usePaneSessionState", () => ({
  usePaneSessionState: () => sessions.none,
}));

import { DeckStage } from "./DeckStage";
import { present } from "@keepdeck/plugin-api/testing";

/**
 * The parity reference: today's even grid, tile by tile, as the stage's CSS
 * grid lays it out. The stage is rendered as it ships — DeckStage under the
 * app's sheets — and what it hands the grid (the track counts, each tile's
 * span, which tiles show, the cascade's gap and padding) is read off the DOM.
 * happy-dom lays nothing out, so the boxes come from a model of CSS grid
 * placement over equal `1fr` tracks: the browser's part, not the product's —
 * the rule that picks the tracks and spans is DeckStage's and `layout.ts`'s,
 * and is only ever read here. What the model takes for granted of the boxes
 * between the stage's corner and a tile is asserted on the same cascade. The
 * file it writes is the reference the even arrangement that replaces this
 * grid must reproduce.
 */

/** The stage boxes (`.deck__workspace`), dock closed: a window of 800×500
 * (the smallest one), 1440×900 and 2560×1440, less the strip's 58 px and the
 * bar's 30. */
const STAGES = [
  { width: 742, height: 470 },
  { width: 1382, height: 870 },
  { width: 2502, height: 1410 },
] as const;

/** The tray's row, taken off the grid's height when the tray shows. The
 * row's height is its content's — chips, a label, an overflow button — so
 * no sheet states it: an input, the plan's profile. */
const TRAY_ROW = 30;

const ABOUT =
  "Today's even grid as the stage's CSS grid lays it out: for each stage box (.deck__workspace), " +
  "with and without the tray's row, n = 1..16 visible agents, every tile as [x, y, width, height] " +
  "in CSS px from the stage's top-left, in placement order. Written by DeckStage.parity.test.tsx " +
  "from what DeckStage hands the grid and the cascade's gap and padding; the even arrangement " +
  "that replaces this grid must give the same boxes within tolerancePx.";

interface Chrome {
  gap: number;
  padding: { top: number; right: number; bottom: number; left: number };
  trayRow: number;
}

type Tile = [x: number, y: number, width: number, height: number];

/** A length the cascade resolved: `6px`, or a bare `0`. */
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

/** A tile's column span: `span s`, or 1 with no placement of its own. */
function spanOf(tile: HTMLElement): number {
  const placement = tile.style.gridColumn;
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
  stage: { width: number; height: number },
  tray: boolean,
  chrome: Chrome,
  columns: number,
  rows: number,
  spans: readonly number[],
): Tile[] {
  const { gap, padding } = chrome;
  const gridHeight = stage.height - (tray ? chrome.trayRow : 0);
  const contentWidth = stage.width - padding.left - padding.right;
  const contentHeight = gridHeight - padding.top - padding.bottom;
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

const AGENTS = [
  { id: "claude", label: "Claude", command: "claude", features: [], installed: true, path: null },
];

const browser = {
  scanning: false,
  revision: 1,
  invalidated: new Set<string>(),
  enrichment: { entries: new Map(), pending: false, declare: () => {} },
  ensureFresh: () => {},
  transcript: () => Promise.resolve({ entries: [] }),
};

/** The stage with `live` agents on the open team's grid and, with `tray`,
 * one more minimized below it. */
function stageWith(live: number, tray: boolean) {
  const ids = Array.from({ length: live + (tray ? 1 : 0) }, (_, i) => `pane-${i + 1}`);
  const workspaces = [teamedWorkspace("ws-1", ids)];
  const none = () => {};
  return createElement(
    AppRuntimeProvider,
    {
      runtime: {
        statusTracker: createAgentStatusTracker(),
        usageManager: createUsageManager(),
        tasks: boardsOff(),
      },
    },
    createElement(DeckStage, {
      workspaces,
      activeId: "ws-1",
      viewByWs: { "ws-1": { teamOpen: "team-1", ...(tray && { minimized: [ids[live]] }) } },
      selectedPaneId: null,
      keyboardFocusEnabled: true,
      agents: AGENTS,
      agentsReady: true,
      unavailableAgentReasons: new Map(),
      gitHeads: new Map(),
      activities: new Map(),
      journal: {},
      onContinueSession: none,
      browserShared: browser,
      onSelectPane: none,
      onToggleFocus: none,
      onToggleMinimize: none,
      onRestoreSuspendedPane: none,
      onCloseAgent: none,
      onRenamePane: none,
      onEnterTeam: none,
      onAddTeamMember: none,
      onRenameTeam: none,
      onDisbandTeam: none,
      teamActsOf: teamActsIn(workspaces),
      onResumeTeam: none,
      onSuspendTeam: none,
      onPaneTitle: none,
      idleBlocked: {},
      wakeFailed: {},
      occupiedPanes: {},
      onForkOccupied: none,
      startupPanes: {},
      onForkStalled: none,
      onDismissOccupied: none,
      specByPane: Object.fromEntries(ids.map((id) => [id, { command: "claude", args: [], env: [] }])),
      failedPanes: new Set<string>(),
      onStartFresh: none,
      onResumeAgent: none,
      onRetryProvision: none,
      onAgentExited: none,
      onAgentSpawnFailed: none,
      onRestartAgent: () =>
        Promise.resolve({ kind: "accepted" as const, op: 1, minted: { workspace: null, team: null, panes: [] } }),
      restartEpochs: {},
      onRetryPlanBuild: none,
    }),
  );
}

describe("DeckStage — the even grid's parity reference", () => {
  let sheets: HTMLStyleElement[];

  // The shipped sheets and index.html's own first paint; each case mounts
  // the shell App.tsx puts the stage in.
  beforeEach(() => {
    sheets = [appCss, pageCss].map((css) => {
      const sheet = document.createElement("style");
      sheet.textContent = css;
      document.head.append(sheet);
      return sheet;
    });
  });

  afterEach(() => {
    for (const sheet of sheets) sheet.remove();
    document.body.innerHTML = "";
  });

  /** One case: the stage rendered, what it hands the grid read, the boxes laid. */
  function measure(stage: { width: number; height: number }, tray: boolean, n: number) {
    document.body.innerHTML = `
      <div id="root"><div class="deck"><div class="deck__main"><div class="deck__body"><div class="deck__stage"></div></div></div></div></div>
    `;
    const root: Root = createRoot(present(document.querySelector<HTMLElement>(".deck__stage"), "the stage"));
    act(() => root.render(stageWith(n, tray)));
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
      const chrome: Chrome = {
        gap: length(style.gap),
        padding: {
          top: length(style.paddingTop),
          right: length(style.paddingRight),
          bottom: length(style.paddingBottom),
          left: length(style.paddingLeft),
        },
        trayRow: TRAY_ROW,
      };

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
        // The grid fills the wrap (its `inset`, which happy-dom drops, is
        // read from the sheet below), one gap both ways, placed row by row.
        ...broken(grid, {
          position: ["absolute"],
          display: ["grid"],
          ...each([...sides("*"), ...sides("margin-*"), ...sides("border-*-width")], HOLDS.zero),
          ...each(["width", "height"], HOLDS.auto),
          ...each(["max-width", "max-height"], HOLDS.none),
          ...each(["row-gap", "column-gap"], ["", style.gap]),
          "grid-auto-flow": ["", "row"],
        }),
        // Each tile fills its area, and none holds its `1fr` track open by a
        // size of its own: the tracks are equal.
        ...shown.flatMap((tile) =>
          broken(tile, {
            ...each(sides("margin-*"), HOLDS.zero),
            ...each(["align-self", "justify-self"], HOLDS.stretch),
            ...each(["width", "height"], HOLDS.auto),
            ...each(["max-width", "max-height"], HOLDS.none),
            ...each(["min-width", "min-height"], ["0", "0px"]),
          }),
        ),
      ]).toEqual([]);

      const tiles = lay(
        stage,
        tray,
        chrome,
        tracks(grid.style.gridTemplateColumns),
        tracks(grid.style.gridTemplateRows),
        shown.map(spanOf),
      );
      return { chrome, tiles };
    } finally {
      act(() => root.unmount());
    }
  }

  it("lays out n = 1..16 agents on each stage, with and without the tray's row, as the reference holds", async () => {
    // The grid fills its wrap: happy-dom drops `inset`, so the sheet says it.
    expect(ruleBody(readStyles("deck.css"), ".deck__grid").inset).toBe("0");
    let chrome: Chrome | null = null;
    const cases: string[] = [];
    for (const stage of STAGES) {
      for (const tray of [false, true]) {
        for (let n = 1; n <= 16; n += 1) {
          const laid = measure(stage, tray, n);
          if (chrome === null) chrome = laid.chrome;
          // One chrome for every case: it is the reference's input as much as the stage.
          expect(laid.chrome).toEqual(chrome);
          cases.push(JSON.stringify({ stage, tray, n, tiles: laid.tiles }));
        }
      }
    }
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
    await expect(reference).toMatchFileSnapshot("./DeckStage.parity.json");
  }, 60_000);
});

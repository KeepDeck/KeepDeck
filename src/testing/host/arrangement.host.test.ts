// @vitest-environment happy-dom
import { afterEach, describe, expect, it } from "vitest";
import { arrangementTile } from "../../ipc/arrangement";
import type { Grid } from "../../ipc/generated/terminal/Grid";
import { startDeck, type Deck } from "./deck";
import { useHost } from "./host";
import { laid } from "./terminals";

/**
 * A tile's size, end to end on the app itself, with the page laid out as the
 * page lays it: the stage measured in the shell the window's phase lays,
 * marked by the settled window the phase's own fact names, and each pane on
 * a tile shown in its tile's hole, of the form the frame gives it, at that
 * stage. What is waited for is the program's own word — the size its
 * terminal was given — and the page's: the window's phase, the frame in.
 */
describe("a tile's size, on the host", () => {
  const host = useHost();
  let deck: Deck | null = null;

  afterEach(() => {
    deck?.dispose();
    deck = null;
  });

  /** The stage a scenario names: 800 × 500 px. */
  const STAGE = { width: 800, height: 500 };

  it("measures the stage marked by the settled window the shell stands in, and shows a tile's terminal in its hole's form at it — counted as the tile door counts it", async () => {
    const d = (deck = await startDeck(host(), { sizes: true }, { stage: STAGE, lay: "tiles" }));
    const phase = d.runtime.windowPhase.phase();
    expect(phase?.settled).toBe(true);
    expect(d.runtime.stageMeasure.current()).toEqual({ area: STAGE, n: phase?.n, dock: false });

    const mark = host().tape.length;
    const ws = await d.workspaceUp();
    const lead = await d.addAgent({ role: "lead" });
    await d.upAndBound(lead);
    // The stage at its cards: the lead is on no tile, and nothing is laid out.
    expect(laid(host(), mark)).toEqual([]);

    expect(await d.runtime.stageActions.enterTeam(ws.id, d.pane(lead).team.teamId)).toEqual({ kind: "done" });
    const shown = d.runtime.stageFrames.of(d.workspace(), d.runtime.deckStore.getSnapshot().viewByWs[ws.id]);
    const tile = shown?.frame.tiles.find(({ pane }) => pane === lead);
    if (!shown || !tile) throw new Error("the lead's team is open on no tile");
    await host().until("the lead's terminal is laid out on its tile", () => laid(host(), mark).length > 0);
    const [first] = laid(host(), mark);
    expect(first.layout.stage).toEqual(STAGE);
    expect(first.terminals).toEqual([{ view: first.layout.shown[0]?.view, session: d.session(lead), form: tile.hole, input: true }]);

    // The tile door counts the lead's first size from the same form at the
    // same stage: the size its view gives its terminal.
    const answer = await arrangementTile({ ...shown.ask, pane: lead, stage: d.runtime.stageMeasure.current(), dock: false });
    const grid: Grid | null = answer.kind === "answered" && answer.size.kind === "ready" ? answer.size.grid : null;
    if (grid === null) throw new Error(`the tile door gave no size: ${JSON.stringify(answer)}`);
    const heard = () => d.ptySize(lead)?.grid;
    await host().until("the lead's program heard its tile's size", () => heard()?.cols === grid.cols && heard()?.rows === grid.rows, 15_000);
    expect(heard()).toEqual(grid);
  });
});

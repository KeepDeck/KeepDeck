import { describe, expect, it } from "vitest";
import { deckWith } from "../../presentation/deckSteps.test-support";
import { minimizeOn } from "../../presentation/stage/minimize";
import { stageDeck, type StageDeck } from "../deckWrites.test-support";

const LAST_VISIBLE = { kind: "lastVisible" } as const;

/** Minimize pane-3 on `deck` through the real steps, each minimize it asks
 * of them taken and named in `asked`. */
async function minimizeThree(deck: StageDeck) {
  const asked: string[] = [];
  const refused = await deck.write((steps) =>
    minimizeOn(
      {
        ...steps,
        minimize: (projectId, paneId) => {
          asked.push(`${projectId}/${paneId}`);
          steps.minimize(projectId, paneId);
        },
      },
      "ws-1",
      "pane-3",
    ),
  );
  return { refused, asked };
}

describe("minimizeOn a member on loan to the maximize", () => {
  it("ends the loan: the maximize ended, the member back on the shelf for the reason it kept, no minimize asked", async () => {
    // pane-3 minimized, on loan to team-1's maximize, and selected.
    const deck = stageDeck(deckWith({ select: "pane-3", focus: ["pane-3"], minimized: ["pane-3"] }));

    const { refused, asked } = await minimizeThree(deck);

    expect(refused).toBeNull();
    expect(asked).toEqual([]);

    // The selection goes to the first member on the grid, in the deck's
    // order, as a member minimized away leaves it. Still minimized: a
    // minimize asked of it would have taken its reason off.
    expect(deck.getSnapshot().viewByProject["ws-1"]).toEqual({ teamOpen: "team-1", select: "pane-1", minimized: ["pane-3"] });
  });

  it("keeps a sleeper's reason: it goes back to the shelf asleep, and only asleep", async () => {
    const deck = stageDeck(deckWith({ select: "pane-1", focus: ["pane-3"], suspendedTray: ["pane-3"] }));

    const { refused, asked } = await minimizeThree(deck);

    expect(refused).toBeNull();
    expect(asked).toEqual([]);

    expect(deck.getSnapshot().viewByProject["ws-1"]).toEqual({ teamOpen: "team-1", select: "pane-1", suspendedTray: ["pane-3"] });
  });

  it("refuses it as the last on its grid, the others off it", async () => {
    const deck = stageDeck(deckWith({ focus: ["pane-3"], minimized: ["pane-1", "pane-2", "pane-3"] }));
    const before = deck.getSnapshot();

    const { refused, asked } = await minimizeThree(deck);

    expect(refused).toEqual(LAST_VISIBLE);
    expect(asked).toEqual([]);

    expect(deck.getSnapshot()).toBe(before);
  });
});

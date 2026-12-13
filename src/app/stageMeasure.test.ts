import { describe, expect, it } from "vitest";
import type { StageMeasure } from "../ipc/generated/arrangement/StageMeasure";
import { createStageMeasure } from "./stageMeasure";

/** The stage measured `width` × `height` in the view of the settled window
 * `n`, the docked column beside it or not. */
const measure = (width: number, height: number, n: number | null, dock: boolean): StageMeasure => ({ area: { width, height }, n, dock });

describe("the stage's measure", () => {
  it("holds none before the first, then the last one set", () => {
    const measures = createStageMeasure();
    expect(measures.current()).toBeNull();
    measures.set(measure(1000, 700, 3, false));
    measures.set(measure(1000.5, 699.5, 3, false));
    expect(measures.current()).toEqual(measure(1000.5, 699.5, 3, false));
  });

  it("tells its listeners each other measure, and not one equal to the one held", () => {
    const measures = createStageMeasure();
    const told: (StageMeasure | null)[] = [];
    measures.subscribe(() => told.push(measures.current()));
    measures.set(measure(1000, 700, 3, false));
    measures.set(measure(1000, 700, 3, false));
    // Each part of a measure is the measure: the width, the height, the
    // window, the column.
    measures.set(measure(1001, 700, 3, false));
    measures.set(measure(1001, 701, 3, false));
    measures.set(measure(1001, 701, null, false));
    measures.set(measure(1001, 701, null, true));
    measures.set(measure(1001, 701, null, true));
    expect(told).toEqual([measure(1000, 700, 3, false), measure(1001, 700, 3, false), measure(1001, 701, 3, false), measure(1001, 701, null, false), measure(1001, 701, null, true)]);
  });

  it("stops telling a listener once it unsubscribes", () => {
    const measures = createStageMeasure();
    let told = 0;
    const unsubscribe = measures.subscribe(() => (told += 1));
    measures.set(measure(1000, 700, 3, false));
    unsubscribe();
    measures.set(measure(900, 700, 3, false));
    expect(told).toBe(1);
  });
});

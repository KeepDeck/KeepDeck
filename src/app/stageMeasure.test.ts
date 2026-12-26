import { describe, expect, it } from "vitest";
import type { StageMeasure } from "../ipc/generated/arrangement/StageMeasure";
import { createStageMeasure } from "./stageMeasure";

/** The stage measured `width` × `height` in the view of the settled window
 * `n`. */
const measure = (width: number, height: number, n: number | null): StageMeasure => ({ area: { width, height }, n });

describe("the stage's measure", () => {
  it("holds none before the first, then the last one set", () => {
    const measures = createStageMeasure();
    expect(measures.current()).toBeNull();
    measures.set(measure(1000, 700, 3));
    measures.set(measure(1000.5, 699.5, 3));
    expect(measures.current()).toEqual(measure(1000.5, 699.5, 3));
  });

  it("tells its listeners each other measure, and not one equal to the one held", () => {
    const measures = createStageMeasure();
    const told: (StageMeasure | null)[] = [];
    measures.subscribe(() => told.push(measures.current()));
    measures.set(measure(1000, 700, 3));
    measures.set(measure(1000, 700, 3));
    // A change in width, height or settled window gives a new measure.
    measures.set(measure(1001, 700, 3));
    measures.set(measure(1001, 701, 3));
    measures.set(measure(1001, 701, null));
    expect(told).toEqual([measure(1000, 700, 3), measure(1001, 700, 3), measure(1001, 701, 3), measure(1001, 701, null)]);
  });

  it("stops telling a listener once it unsubscribes", () => {
    const measures = createStageMeasure();
    let told = 0;
    const unsubscribe = measures.subscribe(() => (told += 1));
    measures.set(measure(1000, 700, 3));
    unsubscribe();
    measures.set(measure(900, 700, 3));
    expect(told).toBe(1);
  });
});

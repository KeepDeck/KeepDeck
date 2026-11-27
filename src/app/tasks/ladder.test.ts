import { describe, expect, it } from "vitest";
import { TASK_STATUSES as LEGACY_STATUSES, WORKER_STEPS as LEGACY_STEPS } from "../../domain/tasks";
import { TASK_STATUSES, WORKER_STEPS } from "../../ipc/generated/tasks/ladder";

// The ladder the agents' commands word their arguments by is the board's,
// written by the tasks crate. Until the page's own copy of the rules goes,
// that copy must climb the same ladder.
describe("the status ladder", () => {
  it("is the board's in the page's legacy rules too, while they stand", () => {
    expect(LEGACY_STATUSES).toEqual(TASK_STATUSES);
    expect(LEGACY_STEPS).toEqual(WORKER_STEPS);
  });
});

import { fresh } from "../../ipc/generated/tasks/feedExamples";
import type { BoardFacts } from "../../ipc/generated/tasks/BoardFacts";

/** The facts a held board publishes, as the tasks crate's real lives say:
 * what the views over a board are tested on. */
export function publishedFacts(): BoardFacts {
  const shown = fresh.find((one) => one.board.kind === "board" && one.board.stage.kind === "ready")?.board;
  if (shown?.kind !== "board" || shown.stage.kind !== "ready") throw new Error("a ready board among the lives");
  return shown.stage.board.board;
}

import { fresh } from "../../ipc/generated/tasks/feedExamples";
import type { BoardFacts } from "../../ipc/generated/tasks/BoardFacts";
import type { Published } from "../../ipc/generated/tasks/Published";
import type { Snapshot } from "../../ipc/generated/tasks/Snapshot";
import type { HeldBoard } from "./boardView";

/** The Board a page subscribing at `(life, version)` is shown first. */
export function shownAt(life: number, version: number): Published {
  const entry = fresh.find((one) => one.life === life && one.version === version);
  if (!entry) throw new Error(`no board shown at ${life}@${version}`);
  return entry.board;
}

/** The board a page subscribing at `(life, version)` is shown, as the
 * snapshot published and as the page holds it. */
export function heldAt(life: number, version: number): { snapshot: Snapshot; board: HeldBoard } {
  const message = fresh.find((one) => one.life === life && one.version === version)?.board;
  if (message?.kind !== "board" || message.stage.kind !== "ready") throw new Error(`no ready board at ${life}@${version}`);
  const snapshot = message.stage.board;
  const board: HeldBoard = {
    rev: snapshot.rev,
    tasks: Object.fromEntries(snapshot.tasks.map((task) => [task.head.uid, task])),
    teams: snapshot.teams,
    facts: snapshot.board,
    saving: snapshot.saving,
  };
  return { snapshot, board };
}

/** The facts a held board publishes, as the tasks crate's real lives say:
 * what the views over a board are tested on. */
export function publishedFacts(): BoardFacts {
  const shown = fresh.find((one) => one.board.kind === "board" && one.board.stage.kind === "ready")?.board;
  if (shown?.kind !== "board" || shown.stage.kind !== "ready") throw new Error("a ready board among the lives");
  return shown.stage.board.board;
}

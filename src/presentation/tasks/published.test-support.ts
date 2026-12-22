import { fresh } from "../../ipc/generated/tasks/feedExamples";
import type { BoardFacts } from "../../ipc/generated/tasks/BoardFacts";
import type { Published } from "../../ipc/generated/tasks/Published";
import type { Snapshot } from "../../ipc/generated/tasks/Snapshot";
import type { TaskView } from "../../ipc/generated/tasks/TaskView";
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
    queue: snapshot.queue,
    teams: snapshot.teams,
    facts: snapshot.board,
    saving: snapshot.saving,
  };
  return { snapshot, board };
}

/** The fourth life at its end, the version its last write landed at:
 * every status but review on team-1's board, as the machine left it.
 * - task-4 blocked, held by impl-1, waiting on task-2 (to do) and the
 *   cancelled task-3;
 * - task-5 parked, held by tester-1, with two artifacts;
 * - the epic task-1, to do, with task-9 (high) and task-2 (held by impl-1,
 *   labelled docs) under it;
 * - the epic task-7 (labelled site), done with task-8 under it;
 * - task-3 cancelled; and task-6, team-2's, carrying five labels.
 *
 * The queue: task-9, task-1, task-2, task-3, task-4, task-5, task-6,
 * task-7, task-8. */
export const LAST_LIFE = { life: 4, version: 27 } as const;

/** Team `team`'s tasks on the board a page subscribing at `(life,
 * version)` is shown, and the board as the page holds it. */
export function teamAt(life: number, version: number, team = "team-1"): { tasks: TaskView[]; board: HeldBoard } {
  const { snapshot, board } = heldAt(life, version);
  return { tasks: snapshot.tasks.filter((view) => view.head.teamId === team), board };
}

/** The facts a held board publishes, as the tasks crate's real lives say:
 * what the views over a board are tested on. */
export function publishedFacts(): BoardFacts {
  const shown = fresh.find((one) => one.board.kind === "board" && one.board.stage.kind === "ready")?.board;
  if (shown?.kind !== "board" || shown.stage.kind !== "ready") throw new Error("a ready board among the lives");
  return shown.stage.board.board;
}

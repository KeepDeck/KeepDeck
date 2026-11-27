import { fresh } from "../../ipc/generated/tasks/feedExamples";
import type { BoardFacts } from "../../ipc/generated/tasks/BoardFacts";
import type { Published } from "../../ipc/generated/tasks/Published";
import type { Snapshot } from "../../ipc/generated/tasks/Snapshot";
import type { TaskHead } from "../../ipc/generated/tasks/TaskHead";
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
    teams: snapshot.teams,
    facts: snapshot.board,
    saving: snapshot.saving,
  };
  return { snapshot, board };
}

/** What a test changes by hand of one published task: fields of its head,
 * and the epic it stands under. */
export interface TaskEdit {
  head?: Partial<TaskHead>;
  epic?: string | null;
}

/** The board at `(life, version)` with some of its tasks edited by hand,
 * by key: a published board in a shape the real lives never reach — a
 * blocked task, a cancelled one, a label — for a view that lays it out.
 * The views as the snapshot orders them, and the board as the page holds
 * it. */
export function editedAt(life: number, version: number, edits: Record<string, TaskEdit>): { tasks: TaskView[]; board: HeldBoard } {
  const { snapshot, board } = heldAt(life, version);
  const tasks = snapshot.tasks.map((view): TaskView => {
    const edit = edits[view.head.id];
    if (edit === undefined) return view;
    return {
      ...view,
      head: { ...view.head, ...edit.head },
      facts: edit.epic === undefined ? view.facts : { ...view.facts, epic: edit.epic },
    };
  });
  return { tasks, board: { ...board, tasks: Object.fromEntries(tasks.map((view) => [view.head.uid, view])) } };
}

/** The facts a held board publishes, as the tasks crate's real lives say:
 * what the views over a board are tested on. */
export function publishedFacts(): BoardFacts {
  const shown = fresh.find((one) => one.board.kind === "board" && one.board.stage.kind === "ready")?.board;
  if (shown?.kind !== "board" || shown.stage.kind !== "ready") throw new Error("a ready board among the lives");
  return shown.stage.board.board;
}

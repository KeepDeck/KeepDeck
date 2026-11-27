/**
 * A board in the store's shape, as the store would hold it at `place`: the
 * fixture the reading of a stored board is tested on.
 */
import type { TaskBoard } from "../../domain/tasks";
import type { StoredBoard } from "../../ipc/generated/tasks/StoredBoard";
import type { StoredPlace } from "./storeWire";

export function storedFromBoard(board: TaskBoard, place: StoredPlace): StoredBoard {
  return {
    board: place.board,
    workspace: place.workspace,
    nextId: board.nextId,
    rev: place.rev,
    tasks: board.tasks.map((task) => ({
      uid: task.uid,
      key: task.id,
      oldKeys: [],
      teamId: task.teamId,
      title: task.title,
      body: task.body,
      bodyV: task.bodyV,
      kind: task.kind,
      status: task.status,
      priority: task.priority,
      assignee: task.assignee,
      author: task.author,
      created: task.created,
      updated: task.updated,
      rev: place.rev,
      labels: [...task.labels],
      artifacts: [...task.artifacts],
      comments: task.comments.map((comment) => ({ n: comment.n, at: comment.at, author: comment.from, body: comment.body })),
      log: task.log.map((entry, seq) => ({ seq, at: entry.at, author: entry.from, field: entry.field, was: entry.was, now: entry.now })),
      briefs: task.briefs.map((brief) => ({ v: brief.v, body: brief.body })),
      createdRev: place.rev,
      commentRevs: task.comments.map(() => place.rev),
      logRevs: task.log.map(() => place.rev),
    })),
    relations: board.relations.map((relation) => ({ kind: relation.kind, from: relation.from, to: relation.to, at: relation.at, by: relation.by })),
  };
}

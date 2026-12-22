import type { Unread } from "../../ipc/generated/tasks/Unread";
import type { BoardView } from "./boardView";
import { boardRefusalWords, loadFaultWords, notOnWords, unreadWords } from "./boardWords";
import { BOARD_TELLS_NO_ONE, LOADING, NEW_TASK_LABEL } from "./words";

/**
 * Which of the dialog's states the body shows — the artifacts registry's
 * ladder, for the board. Telling them apart is a decision, not a
 * rendering, so it lives here where it can be asserted without a DOM.
 */
export type TasksLadder =
  | { kind: "noWorkspace" }
  | { kind: "noTeam" }
  /** The setting is Off: nothing is on its way. */
  | { kind: "off" }
  | { kind: "turningOn" }
  | { kind: "loading" }
  /** The backend said why it cannot answer; its words, verbatim. */
  | { kind: "refusal"; message: string }
  | { kind: "empty" }
  | { kind: "board" };

/** What every rung before the board's own decides: a workspace, the
 * feature up, a team. */
interface LadderTop {
  workspaceId: string | null;
  /** Whether the workspace has a team to show a board for. */
  hasTeam: boolean;
  /** Whether the setting reads On. */
  wanted: boolean;
  /** Whether the owner exists — null while the feature's backend is not up. */
  ownerUp: boolean;
  /** Why the backend is down, when it is and said so. */
  enableRefusal: string | null;
  taskCount: number;
}

/** The ladder over the board as its machine publishes it: the rungs above
 * the board first, then its view, or why it was not opened. A board that
 * cannot be read says why, and shows no board; one being forgotten with
 * its workspace says so. */
export function tasksLadderOf(input: LadderTop & { view: BoardView | null; refused: Unread | null }): TasksLadder {
  if (input.workspaceId === null) return { kind: "noWorkspace" };
  if (!input.ownerUp) {
    if (!input.wanted) return { kind: "off" };
    return input.enableRefusal !== null ? { kind: "refusal", message: notOnWords(input.enableRefusal) } : { kind: "turningOn" };
  }
  if (!input.hasTeam) return { kind: "noTeam" };
  if (input.view === null) return input.refused === null ? { kind: "loading" } : { kind: "refusal", message: unreadWords(input.refused) };
  const stage = input.view.stage;
  switch (stage.kind) {
    case "loading":
      return { kind: "loading" };
    case "unreadable":
      return { kind: "refusal", message: loadFaultWords(stage.fault) };
    case "forgetting":
      return { kind: "refusal", message: boardRefusalWords({ kind: "forgotten" }) };
    case "ready":
    case "retiring":
      return input.taskCount === 0 ? { kind: "empty" } : { kind: "board" };
  }
}

/** The words each rung shows — title and the line under it. */
export const LADDER_WORDS: Record<Exclude<TasksLadder["kind"], "board" | "refusal">, { title: string; hint: string }> = {
  noWorkspace: { title: "No workspace open", hint: "Tasks belong to a workspace — open one first" },
  noTeam: { title: "No team here", hint: "A board belongs to a team — start one and its board appears" },
  off: { title: "Tasks are off", hint: "Turn them on in Settings → General" },
  turningOn: { title: "Turning Tasks on…", hint: "" },
  loading: { title: LOADING, hint: "" },
  empty: {
    title: "Nothing on the board yet",
    hint: `Put work here with ${NEW_TASK_LABEL}. ${BOARD_TELLS_NO_ONE}`,
  },
};

/**
 * The Tasks dialog as one view: what its frame shows for the state it is
 * in — the toolbar or not, the body's placeholder or the stage, which
 * panel is open, the task in flight. The component maps these fields and
 * decides nothing; every choice below was once a branch in its JSX.
 */
import { ghostBox, type DragState } from "./rowDrag";
import { DIALOG_WORDS, teamControlView } from "./dialogState";
import { LADDER_WORDS, type TasksLadder } from "./ladderView";
import type { RowInFlight } from "./listView";
import { QUERY_WORDS } from "./queryView";

/** Words in place of the list. The backend's own refusal is read out
 * (`titleRole`) and selectable (its class). */
export interface PlaceholderView {
  title: string;
  hint: string | null;
  titleClassName: string;
  titleRole: "alert" | undefined;
}

/** What the body shows under the head. */
export type DialogBody =
  /** A rung with no board to draw. */
  | ({ kind: "placeholder" } & PlaceholderView)
  /** The board's stage. `main` is null while the open task fills it. */
  | { kind: "stage"; main: { kind: "list" } | ({ kind: "empty" } & PlaceholderView) | null };

export interface TasksDialogView {
  className: string;
  /** The toolbar (the team, + Task) — only over a board to act on. */
  toolbar: boolean;
  team: ReturnType<typeof teamControlView>;
  /** + Task needs a team for the task to go to. */
  newTaskDisabled: boolean;
  body: DialogBody;
  /** The panel over the dialog: the new-task form outranks an open task. */
  panel: "form" | "detail" | null;
  /** The workspace whose boards these are, beside the title; its name whole
   * is the tip. */
  place: { words: string; tip: string } | null;
  /** The way back to the workspace a notification took the person from. */
  back: string | null;
  /** How much of the dialog's head lies under the panel, and so is out of
   * reach — no Tab stop on a control nobody can see: its `trail` (+ Task and
   * the close) under the open task, `all` of it under a wide one, and under
   * the form, whose draft is of the team it was opened for. Escape still
   * peels the panel, then closes the dialog. */
  headCover: "none" | "trail" | "all";
  /** The task in flight, drawn as its row, where it is held — null while
   * nothing is. */
  ghost: {
    box: { left: number; top: number; width: number };
    row: RowInFlight;
  } | null;
}

export function tasksDialogView(input: {
  ladder: TasksLadder;
  drag: DragState;
  /** The task in flight's row (`rowInFlightOf`). */
  inFlight: RowInFlight | null;
  workspace: string | null;
  backTo: string | null;
  teams: readonly { id: string; name: string }[];
  teamId: string | null;
  composing: boolean;
  detailOpen: boolean;
  wide: boolean;
  /** The filter lets no task through (`findsNothing`). */
  nothingFound: boolean;
}): TasksDialogView {
  const { ladder, drag } = input;
  const staged = ladder.kind === "board" || ladder.kind === "empty";
  const box = ghostBox(drag);
  const row = input.inFlight;
  const panel = input.composing ? "form" : input.detailOpen ? "detail" : null;
  const headCover = !staged || panel === null ? "none" : panel === "form" || input.wide ? "all" : "trail";
  return {
    className: ["form tasks", drag.kind === "dragging" && "tasks--dragging", headCover === "trail" && "tasks--beside-card"].filter(Boolean).join(" "),
    place: input.workspace === null ? null : { words: DIALOG_WORDS.place(input.workspace), tip: input.workspace },
    back: input.backTo === null ? null : DIALOG_WORDS.back(input.backTo),
    toolbar: staged,
    team: teamControlView(input.teams, input.teamId),
    newTaskDisabled: input.teamId === null,
    body: staged ? { kind: "stage", main: stageMain(ladder, input.wide, input.nothingFound) } : { kind: "placeholder", ...rungWords(ladder) },
    panel,
    headCover,
    ghost: box && row ? { box, row } : null,
  };
}

function stageMain(
  ladder: TasksLadder,
  wide: boolean,
  nothingFound: boolean,
): Extract<DialogBody, { kind: "stage" }>["main"] {
  // Wide: the open task fills the stage and the view is put away — not
  // hidden under it, gone until the person comes back.
  if (wide) return null;
  if (ladder.kind === "empty") return { kind: "empty", ...placeholder(LADDER_WORDS.empty) };
  if (nothingFound) return { kind: "empty", ...placeholder(QUERY_WORDS.nothing) };
  return { kind: "list" };
}

function rungWords(ladder: Exclude<TasksLadder, { kind: "board" | "empty" }>): PlaceholderView {
  if (ladder.kind === "refusal") {
    return {
      title: ladder.message,
      hint: null,
      titleClassName: "tasks__placeholder-title kd-selectable",
      titleRole: "alert",
    };
  }
  return placeholder(LADDER_WORDS[ladder.kind]);
}

/** Our own words, said quietly. */
function placeholder(words: { title: string; hint: string }): PlaceholderView {
  return { title: words.title, hint: words.hint || null, titleClassName: "tasks__placeholder-title", titleRole: undefined };
}

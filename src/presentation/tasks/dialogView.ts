/**
 * The Tasks dialog as one view: what its frame shows for the state it is
 * in — the toolbar or not, the body's placeholder or the stage, which
 * panel is open, the task in flight. The component maps these fields and
 * decides nothing; every choice below was once a branch in its JSX.
 */
import { refusalView, type ActRefusal, type OpenCard, type OpenPanel, type RefusalView } from "./actRefusal";
import { ghostBox, type DragState } from "./rowDrag";
import { DIALOG_WORDS, teamControlView } from "./dialogState";
import { LADDER_WORDS, type TasksLadder } from "./ladderView";
import type { RowInFlight } from "./listView";
import { QUERY_WORDS } from "./queryView";
import { plannedAct, type ShownLayer } from "./screenState";
import type { TaskDetailView } from "./taskDetailView";
import type { ShownTeam, TeamChoice } from "./teamOnScreen";
import type { SavingBanner } from "./words";

/** Words in place of the list. The backend's own refusal is read out
 * (`titleRole`) and selectable (its class). */
export interface PlaceholderView {
  title: string;
  hint: string | null;
  titleClassName: string;
  titleRole: "alert" | undefined;
  /** The button that takes away what narrows the list to nothing. */
  clear: string | null;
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
  /** What the list is called, for a reader. */
  listLabel: string;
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
   * the close) under the open task, `all` of it under a wide one, and while
   * the form is up. Escape still peels the panel, then closes the dialog. */
  headCover: "none" | "trail" | "all";
  /** A panel lies over the rows' ends: what is there is no Tab stop. */
  rowsCovered: boolean;
  /** The task in flight, drawn as its row, where it is held — null while
   * nothing is. */
  ghost: {
    box: { left: number; top: number; width: number };
    row: RowInFlight;
  } | null;
  /** The act refused last, where it is said (`refusalView`). */
  refusal: RefusalView | null;
  /** How the board stands with its store, in one place: the first line of
   * the panel, which covers the head, or the head. */
  saving: (SavingBanner & { at: "panel" | "head" }) | null;
}

export function tasksDialogView(input: {
  ladder: TasksLadder;
  drag: DragState;
  /** The task in flight's row (`rowInFlightOf`). */
  inFlight: RowInFlight | null;
  workspace: string | null;
  backTo: string | null;
  teams: readonly ShownTeam[];
  /** Whose tasks are on screen. */
  choice: TeamChoice | null;
  composing: boolean;
  /** The open task's card, or null. */
  detail: OpenCard | null;
  /** What is open over it. */
  layer: ShownLayer | null;
  /** The task found that is changed without being opened, and what is open
   * over it. */
  found: { card: Pick<TaskDetailView, "id">; layer: ShownLayer | null } | null;
  wide: boolean;
  /** What narrows the list lets no task through: so said
   * (`nothingFoundOf`). */
  nothingFound: string | null;
  refusal: ActRefusal | null;
  saving: SavingBanner | null;
}): TasksDialogView {
  const { ladder, drag } = input;
  const staged = ladder.kind === "board" || ladder.kind === "empty";
  const box = ghostBox(drag);
  const row = input.inFlight;
  const panel = input.composing ? "form" : input.detail !== null ? "detail" : null;
  const drawn = staged ? openPanel(input.composing, input.detail, plannedAct(input.layer) === "transfer") : null;
  const headCover = !staged || panel === null ? "none" : panel === "form" || input.wide ? "all" : "trail";
  return {
    className: ["form tasks", drag.kind === "dragging" && "tasks--dragging", headCover === "trail" && "tasks--beside-card"].filter(Boolean).join(" "),
    place: input.workspace === null ? null : { words: DIALOG_WORDS.place(input.workspace), tip: input.workspace },
    back: input.backTo === null ? null : DIALOG_WORDS.back(input.backTo),
    toolbar: staged,
    team: teamControlView(input.teams, input.choice),
    listLabel: DIALOG_WORDS.list(input.choice?.kind === "all"),
    newTaskDisabled: input.choice === null,
    body: staged ? { kind: "stage", main: stageMain(ladder, input.wide, input.nothingFound) } : { kind: "placeholder", ...rungWords(ladder) },
    panel,
    headCover,
    rowsCovered: staged && panel !== null,
    ghost: box && row ? { box, row } : null,
    refusal: refusalView(input.refusal, drawn, input.found && plannedAct(input.found.layer) === "transfer" ? input.found.card.id : null),
    saving: input.saving === null ? null : { ...input.saving, at: drawn === null ? "head" : "panel" },
  };
}

function openPanel(composing: boolean, card: OpenCard | null, transferConfirm: boolean): OpenPanel {
  if (composing) return { kind: "form" };
  return card === null ? null : { kind: "card", card, transferConfirm };
}

function stageMain(
  ladder: TasksLadder,
  wide: boolean,
  nothingFound: string | null,
): Extract<DialogBody, { kind: "stage" }>["main"] {
  // Wide: the open task fills the stage and the view is put away — not
  // hidden under it, gone until the person comes back.
  if (wide) return null;
  if (ladder.kind === "empty") return { kind: "empty", ...placeholder(LADDER_WORDS.empty) };
  if (nothingFound !== null) return { kind: "empty", ...placeholder({ title: nothingFound, hint: "" }), clear: QUERY_WORDS.clear };
  return { kind: "list" };
}

function rungWords(ladder: Exclude<TasksLadder, { kind: "board" | "empty" }>): PlaceholderView {
  if (ladder.kind === "refusal") {
    return {
      title: ladder.message,
      hint: null,
      titleClassName: "tasks__placeholder-title kd-selectable",
      titleRole: "alert",
      clear: null,
    };
  }
  return placeholder(LADDER_WORDS[ladder.kind]);
}

/** Our own words, said quietly. */
function placeholder(words: { title: string; hint: string }): PlaceholderView {
  return { title: words.title, hint: words.hint || null, titleClassName: "tasks__placeholder-title", titleRole: undefined, clear: null };
}

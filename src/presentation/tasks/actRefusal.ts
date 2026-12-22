/**
 * The person's last act that was not done: which one, on what they touched,
 * and why, as a code — how long it stands, and where the dialog says it.
 * One is held: a person does one thing at a time.
 */
import type { Asked } from "../../ipc/generated/tasks/Asked";
import type { AskedAct } from "../../ipc/generated/tasks/AskedAct";
import type { Notice } from "../../ipc/generated/tasks/Notice";
import type { Refusal } from "../../ipc/generated/tasks/Refusal";
import type { StoreError } from "../../ipc/generated/tasks/StoreError";
import type { LinksView } from "./linksView";
import type { PaletteKind } from "./picks";
import { PERSON, notAppliedWords } from "./refusalWords";
import type { TaskDetailView } from "./taskDetailView";

/** Why an act was not done. What broke with no code of its own is named by
 * the act that broke; what it said is the log's. */
export type NotDone =
  | Exclude<Asked, { kind: "applied" }>
  | { kind: "store"; error: StoreError }
  | { kind: "restore-failed" }
  | { kind: "artifact-not-opened" }
  | { kind: "id-not-copied" }
  /** A task's number, into the input line of `to`'s agent. */
  | { kind: "not-typed"; to: string }
  /** Taken, and withdrawn once the board had read itself again. */
  | { kind: "withdrawn"; asked: AskedAct; refusal: Refusal };

/** What an act answered: done, or why not. */
export type Written = { ok: true } | { ok: false; why: NotDone };

/** Where on the card an act may be made: what its pickers pick, what is
 * changed in place, and the confirm of its transfer. */
export type CardField = PaletteKind | "status" | "priority" | "title" | "comment" | "transfer";

/** What the person touched, which is not always what the change is made on:
 * a link added under Unblocks changes the other task. */
export interface Touched {
  /** A new task from the form, the task database's restore, or a task's. */
  act: "create" | "restore" | "task";
  taskId: string | null;
  field: CardField | null;
}

export interface ActRefusal extends Touched {
  why: NotDone;
}

/** Where in the dialog the person is. */
export interface Place {
  /** The task they opened. */
  task: string | null;
  team: string | null;
  /** The new-task form is up. */
  composing: boolean;
}

/** The refusal held, and where the person was as it was last looked at. */
export interface HeldRefusal {
  place: Place;
  refusal: ActRefusal | null;
}

export type RefusalEvent =
  | { type: "refused"; refusal: ActRefusal }
  /** An act was done, whatever its field. */
  | { type: "done" }
  /** The × on it. */
  | { type: "dismissed" }
  /** Where the person is now. */
  | { type: "at"; place: Place };

/** What the dialog says of `notices`: the person's own change, the last of
 * them. An agent's is not theirs to mend. A task it made is gone, and named
 * like any other: the form may be up for the next one. */
export function withdrawnRefusal(notices: readonly Notice[]): ActRefusal | null {
  const own = notices.filter(({ by }) => by.kind === "person");
  if (own.length === 0) return null;
  const { tasks, asked, refusal } = own[own.length - 1];
  return { act: "task", taskId: tasks[0] ?? null, field: asked.kind === "move" ? "status" : null, why: { kind: "withdrawn", asked, refusal } };
}

/** What is held after `event`: a refusal goes with the place it was read at,
 * with its ×, and with the next act done. One that comes after the person
 * moved on is held where they are by then. */
export function refusalAfter(held: HeldRefusal, event: RefusalEvent): HeldRefusal {
  switch (event.type) {
    case "refused":
      return { ...held, refusal: event.refusal };
    case "done":
    case "dismissed":
      return held.refusal === null ? held : { ...held, refusal: null };
    case "at":
      return samePlace(held.place, event.place) ? held : { place: event.place, refusal: null };
  }
}

const samePlace = (one: Place, other: Place) => one.task === other.task && one.team === other.team && one.composing === other.composing;

/** Where a refusal is said: under the card's field, on the card's own line,
 * in the form, in the confirm of a found task's transfer; and away from what
 * it is about, first in the panel drawn — which covers the head — or in the
 * head. */
export type RefusalView = { at: "field"; field: CardField; words: string } | { at: "card" | "form" | "confirm" | "panel" | "head"; words: string };

/** The open task's card, as much of it as a refusal's place depends on. */
export type OpenCard = Pick<TaskDetailView, "id" | "parent"> & { links: Pick<LinksView, "line"> };

/** The panel drawn over the dialog: the form, or a task's card — with the
 * confirm of its transfer up or not. */
export type OpenPanel = { kind: "form" } | { kind: "card"; card: OpenCard; transferConfirm: boolean } | null;

/** Whether what is said is why a transfer was refused — in the confirm of the
 * open task, or of one found: with that confirm put away it goes too. */
export function saysTransferRefused(refusal: RefusalView | null): boolean {
  return refusal?.at === "confirm" || (refusal?.at === "field" && refusal.field === "transfer");
}

/** Where `refusal` is said over the panel that is open, and in what words:
 * away from what it is about, they name it. `confirming` is the task found,
 * and not opened, whose transfer's confirm is up. */
export function refusalView(refusal: ActRefusal | null, panel: OpenPanel, confirming: string | null = null): RefusalView | null {
  if (refusal === null) return null;
  const words = notAppliedWords(refusal.why, PERSON);
  const away = panel === null ? "head" : "panel";
  if (refusal.act === "create") return panel?.kind === "form" ? { at: "form", words } : { at: away, words: `New task: ${words}` };
  if (refusal.taskId === null) return { at: away, words };
  if (refusal.taskId === confirming && refusal.field === "transfer") return { at: "confirm", words };
  if (panel?.kind !== "card" || panel.card.id !== refusal.taskId) return { at: away, words: `${refusal.taskId}: ${words}` };
  return refusal.field !== null && showsField(panel, refusal.field) ? { at: "field", field: refusal.field, words } : { at: "card", words };
}

/** Whether the card has the field now: some are drawn only while there is
 * something to say in them. */
function showsField({ card, transferConfirm }: Extract<OpenPanel, { kind: "card" }>, field: CardField): boolean {
  switch (field) {
    case "epic":
      return card.parent !== null;
    case "epic-task":
    case "blocked-by":
    case "blocks":
      return card.links.line !== null;
    case "transfer":
      return transferConfirm;
    default:
      return true;
  }
}

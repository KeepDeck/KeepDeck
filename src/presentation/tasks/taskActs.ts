/**
 * What the spotlight changes of the open task: its fields and links, each
 * with where it stands and the window that changes it — the card's own — and
 * the values a text names, to be written at once. What the menu offers too
 * is the menu's: its word, and why it is refused.
 */
import type { CardLayer } from "./screenState";
import type { TaskAction, TaskDetailView } from "./taskDetailView";
import { FIELD_WORDS, NONE } from "./words";

export interface TaskAct {
  id: "status" | "assignee" | "priority" | "epic" | "label" | "blocked-by" | "blocks" | "artifact" | "transfer";
  label: string;
  /** Where it stands; null for an act on the task whole. */
  now: string | null;
  refusal: string | null;
  opens: CardLayer;
}

/** The field a value typed at once is written to. */
export type DirectField = "status" | "assignee" | "priority";

export interface DirectValue {
  field: DirectField;
  value: string;
  label: string;
  now: string;
  refusal: string | null;
  /** Its whole name was typed, not its beginning. */
  whole: boolean;
}

const WORDS = {
  step: (field: string) => `${field}…`,
  noEpic: "No open epic it could go under",
  value: (field: string, value: string) => `${field}: ${value}`,
  now: (value: string) => `now ${value}`,
};

const count = (of: readonly unknown[]) => (of.length === 0 ? NONE : `${of.length}`);

type ActsOf = Pick<TaskDetailView, "statusOptions" | "status" | "assignee" | "priorityOptions" | "priority" | "parent" | "labels" | "blockers" | "unblocks" | "artifacts" | "attachEmpty" | "menu" | "linksRead">;

const labelOf = <T extends string>(options: readonly { value: T; label: string }[], value: T) => options.find((option) => option.value === value)?.label ?? value;

/** The acts, in the card's order. An epic goes under none, so it has no
 * epic to pick. */
export function taskActs(detail: ActsOf): TaskAct[] {
  const field = (id: Exclude<TaskAct["id"], "transfer">, name: string, now: string, refusal: string | null = null): TaskAct => ({
    id,
    label: WORDS.step(name),
    now,
    refusal,
    opens: { kind: "palette", palette: id },
  });
  // What it could be linked to is not known before the board says it.
  const unlessUnread = (refusal: string | null) => (detail.linksRead ? refusal : null);
  const linked = (acts: TaskAct[]) => acts.map((act) => ({ ...act, refusal: unlessUnread(act.refusal) }));
  const inMenu = (id: TaskAct["id"] & TaskAction["id"], now: string | null): TaskAct[] =>
    detail.menu.actions.flatMap((action) => (action.id === id && action.opens !== null ? [{ id, label: action.label, now, refusal: action.refusal, opens: action.opens }] : []));
  const { parent } = detail;
  const noEpic = parent !== null && !parent.picks && parent.detach === null;
  return [
    field("status", FIELD_WORDS.status, labelOf(detail.statusOptions, detail.status)),
    field("assignee", FIELD_WORDS.assignee, detail.assignee),
    field("priority", FIELD_WORDS.priority, labelOf(detail.priorityOptions, detail.priority)),
    ...(parent === null ? [] : [field("epic", FIELD_WORDS.epic, parent.open?.id ?? NONE, noEpic ? unlessUnread(WORDS.noEpic) : null)]),
    field("label", FIELD_WORDS.labels, count(detail.labels)),
    ...linked(inMenu("blocked-by", count(detail.blockers))),
    ...linked(inMenu("blocks", count(detail.unblocks))),
    field("artifact", FIELD_WORDS.artifacts, count(detail.artifacts), nothingToAttach(detail.attachEmpty)),
    ...inMenu("transfer", null),
  ];
}

/** Why no artifact can be picked: its reason, where the word is only "none". */
const nothingToAttach = (empty: TaskDetailView["attachEmpty"]) => (empty === null ? null : empty.text === NONE ? empty.title : empty.text);

/** Whether `name` begins as `text` does, from two letters on: one begins
 * half of them all. */
export function beginsSo(name: string, text: string): boolean {
  const typed = text.trim().toLowerCase();
  return typed.length >= 2 && name.toLowerCase().startsWith(typed);
}

/** The statuses, assignees and priorities `text` names, whole or by how they
 * begin, but those the task has. Labels, epics and blockers are never among
 * them: their words are what people search by. One the board refuses is
 * there only when it was named whole. */
export function directValues(detail: Pick<TaskDetailView, "statusOptions" | "status" | "priorityOptions" | "priority" | "assignee" | "palette">, text: string): DirectValue[] {
  const typed = text.trim().toLowerCase();
  if (typed === "") return [];
  const of = (field: DirectField, now: string, options: readonly { value: string; label: string; refusal?: string | null; current: boolean }[]) =>
    options.flatMap(({ value, label, refusal = null, current }): DirectValue[] => {
      // By its code too: agents name a status so.
      const whole = [label, value].some((name) => name.toLowerCase() === typed);
      const begins = beginsSo(label, typed) || beginsSo(value, typed);
      if (current || !(whole || (begins && refusal === null))) return [];
      return [{ field, value, label: WORDS.value(FIELD_WORDS[field], label), now: WORDS.now(now), refusal, whole }];
    });
  const roles = detail.palette("assignee").sections.flatMap((section) => section.items);
  return [
    ...of("status", labelOf(detail.statusOptions, detail.status), detail.statusOptions.map((option) => ({ ...option, current: option.value === detail.status }))),
    ...of("assignee", detail.assignee, roles.map((role) => ({ value: role.value, label: role.name, current: role.chosen ?? false }))),
    ...of("priority", labelOf(detail.priorityOptions, detail.priority), detail.priorityOptions.map((option) => ({ ...option, current: option.value === detail.priority }))),
  ];
}

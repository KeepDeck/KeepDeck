/**
 * What the spotlight changes of the open task: its fields and links, each
 * with where it stands and the window that changes it — the card's own — and
 * the values a text names, to be written at once. What the menu offers too
 * is the menu's: its word, and why it is refused.
 */
import type { LinkAs } from "./linkView";
import type { CardLayer } from "./screenState";
import type { TaskAction, TaskDetailView } from "./taskDetailView";
import { FIELD_WORDS, NONE } from "./words";

export interface TaskAct {
  id: "status" | "assignee" | "priority" | LinkAs | "label" | "blocks" | "artifact" | "transfer";
  label: string;
  /** What else it is found by: the thing it adds or changes. */
  also?: string;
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
  link: { subtask: "Add a subtask", blocker: "Add a blocker", parent: "Change parent" } satisfies Record<LinkAs, string>,
  value: (field: string, value: string) => `${field}: ${value}`,
  now: (value: string) => `now ${value}`,
};

const count = (of: number) => (of === 0 ? NONE : `${of}`);

type ActsOf = Pick<TaskDetailView, "statusOptions" | "status" | "assignee" | "picksAssignee" | "priorityOptions" | "priority" | "path" | "linkKinds" | "labels" | "links" | "artifacts" | "attachEmpty" | "menu" | "linksRead">;

const labelOf = <T extends string>(options: readonly { value: T; label: string }[], value: T) => options.find((option) => option.value === value)?.label ?? value;

/** The acts, in the card's order. */
export function taskActs(detail: ActsOf): TaskAct[] {
  const field = (id: Exclude<TaskAct["id"], LinkAs | "transfer">, name: string, now: string, refusal: string | null = null): TaskAct => ({
    id,
    label: WORDS.step(name),
    now,
    refusal,
    opens: { kind: "palette", palette: id },
  });
  const inMenu = (id: TaskAct["id"] & TaskAction["id"], now: string | null): TaskAct[] =>
    detail.menu.actions.flatMap((action) => (action.id === id && action.opens !== null ? [{ id, label: action.label, now, refusal: action.refusal, opens: action.opens }] : []));
  /** The window of each kind of link, by its own words. */
  const link = (as: LinkAs, now: string): TaskAct => {
    const kind = detail.linkKinds.find(({ value }) => value === as);
    return { id: as, label: WORDS.link[as], also: kind?.label, now, refusal: kind?.refusal ?? null, opens: { kind: "link", as } };
  };
  const parents = detail.path?.parents ?? [];
  return [
    field("status", FIELD_WORDS.status, labelOf(detail.statusOptions, detail.status)),
    ...(detail.picksAssignee ? [field("assignee", FIELD_WORDS.assignee, detail.assignee)] : []),
    field("priority", FIELD_WORDS.priority, labelOf(detail.priorityOptions, detail.priority)),
    link("parent", parents[parents.length - 1]?.id ?? NONE),
    field("label", FIELD_WORDS.labels, count(detail.labels.length)),
    link("subtask", count(detail.links.counts.subtasks)),
    link("blocker", count(detail.links.counts.waits)),
    // What could wait on it is not known before the board says it.
    ...inMenu("blocks", count(detail.links.counts.unblocks)).map((act) => ({ ...act, refusal: detail.linksRead ? act.refusal : null })),
    field("artifact", FIELD_WORDS.artifacts, count(detail.artifacts.length), nothingToAttach(detail.attachEmpty)),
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
 * begin, but those the task has. Labels, parents and blockers are never among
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

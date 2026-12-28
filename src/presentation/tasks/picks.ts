/**
 * What each pick of the board offers in the palette: its rows, in their
 * sections, and its words. Which rows may be offered is the board's answer;
 * the order and the words are here, once for every place that opens the
 * pick.
 */
import type { BlockerSide } from "../../ipc/generated/tasks/BlockerSide";
import type { LabelCount } from "../../ipc/generated/tasks/LabelCount";
import type { LabelMeasure } from "../../ipc/generated/tasks/LabelMeasure";
import type { TaskHead } from "../../ipc/generated/tasks/TaskHead";
import type { TaskStatus } from "../../ipc/generated/tasks/TaskStatus";
import type { TaskView } from "../../ipc/generated/tasks/TaskView";
import { byQueue, type HeldBoard } from "./boardView";
import type { MadeView, PaletteRowView, PaletteSectionView, PaletteView } from "./palette";
import { type AssigneeFilter, type FilterChange, type TaskQuery } from "./queryView";
import { PERSON, refusalWords } from "./refusalWords";
import { progressOf, statusRing } from "./taskRowView";
import { countsLine } from "./teamCardTasksLine";
import { EVERY_TEAM, EVERY_TEAM_LABEL, choiceKey, countsOf, teamKey, NO_TEAM, teamFacts, teamsShown, type ShownTeam, type TeamChoice } from "./teamOnScreen";
import { FIELD_WORDS, LOADING, NOT_READ, NO_PARENT_CHOICE, POOL_LABEL, POOL_PICK, STATUS_LABEL, shownName, teamNameIn, teamNamesIn } from "./words";

/** What is picked for a task on the board and for one still in the form:
 * the task it is under, who does it, its labels, the tasks it waits on and
 * its artifacts. */
export type FormPick = "parent" | "assignee" | "label" | "blocked-by" | "artifact";

/** What a list is narrowed by, picked in one window. */
export type FilterKind = "assignee" | "label";

/** What a task's pickers pick: those, a task that waits on it, a task to put
 * under it; and its status and priority, which the card itself picks from a
 * menu. */
export type PaletteKind = FormPick | BlockerSide | "subtask" | "status" | "priority";

/** Those with a palette of their own on the card: what the task is under, has
 * under it and waits on is linked in one window (`linkViewOf`). */
export type CardPalette = Exclude<PaletteKind, "parent" | "subtask" | "blocked-by">;

/** The new task, as a pick for the form names it: it has no number yet. */
export const NEW_TASK_NAME = "the new task";

const WORDS = {
  blockedByPrompt: (id: string) => `Find a task ${id} waits on…`,
  blockedByChosen: "Waits on",
  blocks: "Blocks",
  blocksPrompt: (id: string) => `Find a task that waits on ${id}…`,
  blocksChosen: "Waiting on it",
  sameParent: "Under the same parent",
  team: "Project tasks",
  restOfTeam: "The rest of the project",
  /** What may be linked, whatever was typed. */
  linkable: "only open tasks that keep the links free of cycles",
  attach: "Attach artifact",
  attachPrompt: (id: string) => `Attach to ${id}…`,
  attached: "Attached",
  workspaceArtifacts: "The workspace's artifacts",
  parentPrompt: (who: string) => `Find a parent for ${who}…`,
  now: "Now",
  statusPrompt: (id: string) => `Move ${id} to…`,
  moveTo: "Move to",
  priorityPrompt: (id: string) => `Priority of ${id}…`,
  changeTo: "Change to",
  noStatus: (text: string) => `No status matches “${text}”`,
  noPriority: (text: string) => `No priority matches “${text}”`,
  leaveParent: "Take it out",
  noParentRow: (who: string) => `${who} stands on its own`,
  noParentMatches: (text: string) => `No task matches “${text}”`,
  assigneePrompt: (who: string) => `Assign ${who} to…`,
  teamOf: (name: string) => `Team ${name}`,
  nobody: "Nobody",
  unassigned: "Unassigned",
  wholeTeam: "whoever takes it",
  left: "not on the team",
  noOne: (text: string) => `No one matches “${text}”`,
  /** How many open tasks of the team somebody has. */
  holds: (count: number) => (count === 0 ? "nothing open" : count === 1 ? "1 open task" : `${count} open tasks`),
  labelPrompt: (who: string) => `Label ${who}…`,
  labelsOn: (count: number, max: number) => `On the task · ${count} of ${max}`,
  teamLabels: "Labels",
  newLabel: "New",
  createLabel: (kept: string) => `Create label “${kept}”`,
  closeLabels: "Close to it",
  labelsFull: (max: number) => `A task holds ${max} labels. Take one off to add another`,
  noLabel: (text: string) => (text === "" ? "No label yet — type one to create it" : `No label matches “${text}”`),
  boardOf: "Show the board of…",
  newTaskOn: "Put the new task on…",
  currentTeam: "Current team",
  transfer: "Change team",
  transferTo: (id: string) => `Choose a team for ${id}…`,
  otherTeams: "Assignment",
  noTeam: (text: string) => `No team matches “${text}”`,
  filter: "Filter",
  filterPrompt: "Show only…",
  onlyLabel: "Show only the label…",
  onlyAssignee: "Show only the tasks of…",
  nothingMatches: (text: string) => `Nothing matches “${text}”`,
  carriedBy: (count: number) => (count === 1 ? "1 task" : `${count} tasks`),
  /** Nothing is left under `text` — what was looked for, and in what. */
  noTask: (text: string, offered: string) => (text === "" ? `No task to choose — ${offered}` : `No task matches “${text}” — ${offered}`),
  noArtifact: (text: string) => (text === "" ? "No artifact to choose" : `No artifact matches “${text}”`),
};

/** What a row says of a task. */
type Offered = Pick<TaskHead, "id" | "title" | "status" | "assignee" | "teamId">;

/** The tasks a pick is made of. */
export interface TaskPickRows {
  /** Those picked already. */
  chosen: readonly Offered[];
  /** Those the board offers; null until it answered. */
  offered: readonly Offered[] | null;
  /** It did not answer. */
  failed?: boolean;
}

/** A task's row: its ring says the status, so its end says who has it. */
const taskRow =
  (chosen: boolean, person: string, teams: readonly ShownTeam[]) =>
  (task: Offered): PaletteRowView => ({
    value: task.id,
    key: task.id,
    name: task.title,
    aside: shownName(task.assignee ?? POOL_LABEL, person, teamNameIn(teams, task.teamId)),
    ring: statusRing(task.status),
    chosen,
  });

/** The sections that hold a row. */
const filled = (sections: readonly PaletteSectionView[]) => sections.filter((section) => section.items.length > 0);

/** What `rows` offers beyond what is picked: the board's last answer may
 * still name a row picked a moment ago. */
function toOffer({ chosen, offered }: TaskPickRows): readonly Offered[] {
  return (offered ?? []).filter((task) => !chosen.some((picked) => picked.id === task.id));
}

/** The tasks `id` is linked to as `side` says, and those it could be: its
 * parent's own (`beside`) before the rest of the team. */
export function blockerPick(id: string, side: BlockerSide, rows: TaskPickRows, beside: (id: string) => boolean, person: string, teams: readonly ShownTeam[] = []): PaletteView {
  const blockedBy = side === "blocked-by";
  const offered = toOffer(rows);
  const near = offered.filter((task) => beside(task.id));
  const rest = offered.filter((task) => !beside(task.id));
  return {
    label: blockedBy ? FIELD_WORDS.blockedBy : WORDS.blocks,
    placeholder: blockedBy ? WORDS.blockedByPrompt(id) : WORDS.blocksPrompt(id),
    empty: (text) => (rows.failed ? NOT_READ : rows.offered === null ? LOADING : WORDS.noTask(text, WORDS.linkable)),
    read: rows.offered !== null,
    sections: filled([
      { title: blockedBy ? WORDS.blockedByChosen : WORDS.blocksChosen, items: rows.chosen.map(taskRow(true, person, teams)) },
      { title: WORDS.sameParent, items: near.map(taskRow(false, person, teams)) },
      { title: rows.chosen.length + near.length > 0 ? WORDS.restOfTeam : WORDS.team, items: rest.map(taskRow(false, person, teams)) },
    ]),
    several: true,
  };
}

/** The artifacts attached to the task `id`, in the order it holds them, and
 * the workspace's others, as the registry lists them. One attached that the
 * registry no longer holds is named by its slug, as its chip is. Null for a
 * registry not read. */
export function artifactPick(
  id: string,
  attached: readonly string[],
  registry: readonly { id: string; title: string }[] | null,
): PaletteView {
  const row = (chosen: boolean) => (artifact: { id: string; title: string }): PaletteRowView => ({
    value: artifact.id,
    name: artifact.title,
    // Nobody types a slug they do not see, and everybody pastes one.
    also: artifact.id,
    aside: artifact.title === artifact.id ? undefined : artifact.id,
    chosen,
  });
  const known = new Map((registry ?? []).map((artifact) => [artifact.id, artifact]));
  return {
    label: WORDS.attach,
    placeholder: WORDS.attachPrompt(id),
    empty: (text) => (registry === null ? LOADING : WORDS.noArtifact(text)),
    read: registry !== null,
    sections: filled([
      { title: WORDS.attached, items: attached.map((slug) => known.get(slug) ?? { id: slug, title: slug }).map(row(true)) },
      { title: WORDS.workspaceArtifacts, items: (registry ?? []).filter((artifact) => !attached.includes(artifact.id)).map(row(false)) },
    ]),
    several: true,
  };
}

/** Where each status stands among the parents offered: the work in hand
 * first, what is over last. */
const PARENTS_AT: Record<TaskStatus, number> = {
  "in-progress": 0,
  review: 1,
  blocked: 2,
  todo: 3,
  backlog: 4,
  done: 5,
  cancelled: 6,
};

/**
 * The task `who` (a task's number, or the new task) is under, `current`, and
 * those the board offers it, by status and in the queue's order. Leaving is
 * the last row; under none, it is the one chosen and stands first. A text
 * hides it as any other: Enter must not take a task out of its parent because
 * the name of another was mistyped.
 */
export function parentPick(who: string, current: TaskView | null, offered: readonly TaskView[], board: HeldBoard, teams: readonly ShownTeam[] = []): PaletteView {
  const row = (chosen: boolean) => ({ head, facts }: TaskView): PaletteRowView => ({
    value: head.id,
    key: head.id,
    name: head.title,
    aside: [progressOf(facts)?.summary, teamNameIn(teams, head.teamId)].filter(Boolean).join(" · "),
    ring: statusRing(head.status),
    chosen,
  });
  const none = { value: NO_PARENT_CHOICE.value, name: NO_PARENT_CHOICE.label, aside: WORDS.noParentRow(who) };
  const inQueue = byQueue(board);
  const others = offered.filter((parent) => parent.head.id !== current?.head.id).sort((a, b) => inQueue(a.head.id, b.head.id));
  const statuses = [...new Set(others.map((parent) => parent.head.status))].sort((a, b) => PARENTS_AT[a] - PARENTS_AT[b]);
  return {
    label: FIELD_WORDS.parent,
    placeholder: WORDS.parentPrompt(who),
    empty: WORDS.noParentMatches,
    read: true,
    sections: [
      { title: WORDS.now, items: [current === null ? { ...none, chosen: true } : row(true)(current)] },
      ...statuses.map((status) => ({ title: STATUS_LABEL[status], items: others.filter((parent) => parent.head.status === status).map(row(false)) })),
      ...(current === null ? [] : [{ title: WORDS.leaveParent, items: [{ ...none, chosen: false }] }]),
    ],
    several: false,
  };
}

/** Who may do `who`'s work: the one who has it first, though they left the
 * team, then the roster, each with how much of the team's open work they
 * hold; last, nobody. */
export function assigneePick(
  who: string,
  current: string | null,
  roster: readonly string[],
  board: HeldBoard,
  team: { id: string; name: string },
): PaletteView {
  const held = openTasksOf(board).get(team.id) ?? new Map<string | null, number>();
  const roles = [...(current === null ? [] : [current]), ...roster.filter((role) => role !== current)];
  return {
    label: FIELD_WORDS.assignee,
    placeholder: WORDS.assigneePrompt(who),
    empty: WORDS.noOne,
    read: true,
    names: true,
    sections: team.id === NO_TEAM.id ? [] : filled([
      {
        title: WORDS.teamOf(team.name),
        items: roles.map((role) => ({
          value: role,
          name: role,
          agent: role,
          aside: roster.includes(role) ? WORDS.holds(held.get(role) ?? 0) : WORDS.left,
          chosen: role === current,
        })),
      },
      { title: WORDS.nobody, items: [{ value: POOL_PICK, name: WORDS.unassigned, agent: null, aside: WORDS.wholeTeam, chosen: current === null }] },
    ]),
    several: false,
  };
}

/** Open work by team and role. A role address is unique only in its team. */
function openTasksOf(board: HeldBoard) {
  const held = new Map<string, Map<string | null, number>>();
  for (const { head } of Object.values(board.tasks)) {
    if (!board.facts.open.includes(head.status)) continue;
    const key = teamKey(head.teamId);
    const counts = held.get(key) ?? new Map<string | null, number>();
    counts.set(head.assignee, (counts.get(head.assignee) ?? 0) + 1);
    held.set(key, counts);
  }
  return held;
}

export interface AssigneeChoice extends AssigneeFilter {
  name: string;
  aside: string;
}

export function asFilter({ role, teamId }: AssigneeChoice): AssigneeFilter {
  return teamId === undefined ? { role } : { role, teamId };
}

export function chosenAssignee(filter: AssigneeFilter | null, who: AssigneeChoice): boolean {
  return filter?.role === who.role && filter.teamId === who.teamId;
}

/** Each team's roster followed by those who left with open work. A single
 * Unassigned choice includes tasks without a team. */
export function assigneeChoices(board: HeldBoard, teams: readonly ShownTeam[], rosterOf: (id: string) => readonly string[]): AssigneeChoice[] {
  const counts = openTasksOf(board);
  let free = 0;
  const people = teams.flatMap((team) => {
    const held = counts.get(team.id) ?? new Map<string | null, number>();
    free += held.get(null) ?? 0;
    if (team.id === NO_TEAM.id) return [];
    const roster = [...new Set(rosterOf(team.id))];
    const left = [...held.keys()].filter((role): role is string => role !== null && !roster.includes(role)).sort();
    return [...roster, ...left].map((role) => ({
      role,
      ...(teams.length > 1 ? { teamId: team.id } : {}),
      name: teams.length > 1 ? `${role} · ${teamNameIn(teams, team.id)}` : role,
      aside: [WORDS.holds(held.get(role) ?? 0), ...(!roster.includes(role) ? [WORDS.left] : [])].join(" · "),
    }));
  });
  return [...people, { role: null, name: WORDS.unassigned, aside: WORDS.holds(free) }];
}

/** Where the task `id` stands, and where it may be moved; a move the board
 * refuses says why. */
export function statusPick(id: string, current: TaskStatus, options: readonly { value: TaskStatus; label: string; refusal: string | null }[]): PaletteView {
  const rows = options.map(({ value, label, refusal }): PaletteRowView => ({ value, name: label, also: value, ring: statusRing(value), refusal: refusal ?? undefined, chosen: value === current }));
  return {
    label: FIELD_WORDS.status,
    placeholder: WORDS.statusPrompt(id),
    empty: WORDS.noStatus,
    read: true,
    names: true,
    sections: nowAnd(WORDS.moveTo, rows),
    several: false,
  };
}

/** The priority of the task `id`, and the others. */
export function priorityPick(id: string, current: string, options: readonly { value: string; label: string }[]): PaletteView {
  return {
    label: FIELD_WORDS.priority,
    placeholder: WORDS.priorityPrompt(id),
    empty: WORDS.noPriority,
    read: true,
    names: true,
    sections: nowAnd(WORDS.changeTo, options.map(({ value, label }) => ({ value, name: label, chosen: value === current }))),
    several: false,
  };
}

/** The one chosen, then the rest under `title`. */
const nowAnd = (title: string, rows: readonly PaletteRowView[]) =>
  filled([
    { title: WORDS.now, items: rows.filter((row) => row.chosen) },
    { title, items: rows.filter((row) => !row.chosen) },
  ]);

/** What the board says of a text as a label, `of` the text it was asked
 * about. */
export type TypedLabel = LabelMeasure & { of: string };

export const NO_LABEL_TYPED: TypedLabel = { of: "", kept: "", problem: null };

/** The labels made of whole words of `kept`: "usage" is close to
 * "usage-lane", "us" is not. */
export function closeLabels(kept: string, labels: readonly string[]): string[] {
  return labels.filter((label) => `-${kept}-`.includes(`-${label}-`));
}

/**
 * The labels `who` carries, `on`, and the team's others, most used first as
 * the board counts them. They are searched in the form the board would keep
 * the text in, and a text that is no label yet may be made one. All of it is
 * of the one text the board answered about, `typed`. At `max` the rows stay,
 * and the board refuses one more.
 */
export function labelPick(who: string, on: readonly string[], team: readonly LabelCount[], max: number, typed: TypedLabel): PaletteView {
  const counts = new Map(team.map(({ label, count }) => [label, count]));
  const row = (chosen: boolean) => (label: string): PaletteRowView => ({ value: label, name: label, aside: counts.get(label)?.toString(), chosen });
  const others = team.map(({ label }) => label).filter((label) => !on.includes(label));
  // Nothing typed is no label to refuse, though the board would.
  const said = typed.of.trim() === "" ? null : typed;
  const made: MadeView | null =
    said === null || said.problem !== null
      ? null
      : {
          title: WORDS.newLabel,
          // The text goes as it was typed: how it is kept is the board's.
          row: { value: said.of, name: WORDS.createLabel(said.kept), makes: true },
          as: said.kept,
          near: { title: WORDS.closeLabels, values: closeLabels(said.kept, [...on, ...others]) },
        };
  return {
    label: FIELD_WORDS.labels,
    placeholder: WORDS.labelPrompt(who),
    empty: () => WORDS.noLabel(typed.of.trim()),
    read: true,
    names: true,
    sections: [
      { id: "on", title: WORDS.labelsOn(on.length, max), items: on.map(row(true)) },
      { title: WORDS.teamLabels, items: others.map(row(false)) },
    ],
    several: true,
    of: typed.of,
    search: said?.kept || typed.of,
    made,
    note: said !== null && said.problem !== null ? refusalWords(said.problem, PERSON) : on.length >= max ? WORDS.labelsFull(max) : null,
  };
}

/** A row for each of `teams`: its name, and at the end what its card says of
 * its board. */
export function teamRows(teams: readonly { id: string; name: string }[], board: HeldBoard | null): PaletteRowView[] {
  return teams.map((team) => ({ value: team.id, name: team.name, aside: countsLine(teamFacts(board, team.id)?.counts) ?? undefined }));
}

/** Whose board is shown, of the teams of `workspace`: all of them, where
 * there are several, then the `current` one, the rest as the deck orders
 * them. */
export function teamPick(workspace: string, current: TeamChoice, teams: readonly ShownTeam[], board: HeldBoard | null): PaletteView {
  const all: PaletteRowView = { value: choiceKey(EVERY_TEAM), name: EVERY_TEAM_LABEL, aside: countsLine(countsOf(board, teamsShown(teams, EVERY_TEAM, board?.teams))) ?? undefined, chosen: current.kind === "all" };
  const rows = teamRows([...teams, NO_TEAM], board).map((row) => ({ ...row, chosen: row.value === choiceKey(current) }));
  return {
    label: FIELD_WORDS.team,
    placeholder: WORDS.boardOf,
    empty: WORDS.noTeam,
    read: true,
    sections: [{ title: workspace, items: [all, ...rows.filter((row) => row.chosen), ...rows.filter((row) => !row.chosen)] }],
    several: false,
  };
}

/** Only a team still in the workspace goes ahead of the unassigned option. */
export function newTaskTeamPick(workspace: string, teams: readonly ShownTeam[], board: HeldBoard | null, currentTeamId?: string | null): PaletteView {
  const nameOf = teamNamesIn(teams);
  const named = teams.map(({ id }) => ({ id, name: nameOf(id) }));
  const items = teamRows([NO_TEAM, ...named], board);
  const current = items.findIndex((row) => row.value === currentTeamId);
  if (current > 0) {
    const [row] = items.splice(current, 1);
    items.unshift({ ...row, aside: WORDS.currentTeam });
  }
  return {
    label: FIELD_WORDS.team,
    placeholder: WORDS.newTaskOn,
    empty: WORDS.noTeam,
    read: true,
    sections: [{ title: workspace, items }],
    several: false,
  };
}

/** The team the task `id` is handed to: any of `others`. */
export function transferPick(id: string, others: readonly { id: string; name: string }[], board: HeldBoard | null): PaletteView {
  return {
    label: WORDS.transfer,
    placeholder: WORDS.transferTo(id),
    empty: WORDS.noTeam,
    read: true,
    sections: [{ title: WORDS.otherTeams, items: teamRows(others, board) }],
    several: false,
  };
}

/** What the list may be narrowed to: whose tasks, and which label, the one
 * in use first. `only` one of the two when it was asked for, else those not
 * set yet. */
export function filterPick(query: Pick<TaskQuery, "label" | "assignee">, people: readonly AssigneeChoice[], labels: readonly LabelCount[], only: FilterKind | null): PaletteView {
  const { label, assignee } = query;
  const offers = (kind: FilterKind) => (only === null ? query[kind] === null : only === kind);
  const ordered = [...labels].sort((a, b) => Number(b.label === label) - Number(a.label === label));
  return {
    label: WORDS.filter,
    placeholder: only === null ? WORDS.filterPrompt : only === "label" ? WORDS.onlyLabel : WORDS.onlyAssignee,
    empty: only === null ? WORDS.nothingMatches : only === "label" ? WORDS.noLabel : WORDS.noOne,
    read: true,
    names: true,
    sections: filled([
      {
        title: FIELD_WORDS.assignee,
        items: offers("assignee")
          ? people.map((who) => ({ value: filterValue({ assignee: asFilter(who) }), name: who.name, aside: who.aside, chosen: chosenAssignee(assignee, who) }))
          : [],
      },
      {
        title: FIELD_WORDS.labels,
        items: offers("label") ? ordered.map(({ label: name, count }) => ({ value: filterValue({ label: name }), name, aside: WORDS.carriedBy(count), chosen: name === label })) : [],
      },
    ]),
    several: false,
  };
}

/** The value of the row that sets `by`: a label may go by a role's name. */
export function filterValue(by: { label: string } | { assignee: AssigneeFilter }): string {
  if ("label" in by) return `label:${by.label}`;
  if (by.assignee.teamId !== undefined) return `team:${by.assignee.teamId}:${by.assignee.role}`;
  return by.assignee.role === null ? "nobody" : `role:${by.assignee.role}`;
}

/** The filter a row of the pick sets, by the row's value. */
export function filterOf(value: string): FilterChange {
  if (value.startsWith("team:")) {
    const at = value.indexOf(":", "team:".length);
    return { assignee: { teamId: value.slice("team:".length, at), role: value.slice(at + 1) } };
  }
  if (value.startsWith("label:")) return { label: value.slice("label:".length) };
  return { assignee: { role: value.startsWith("role:") ? value.slice("role:".length) : null } };
}

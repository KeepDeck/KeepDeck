/**
 * What each pick of the board offers in the palette: its rows, in their
 * sections, and its words. Which rows may be offered is the board's answer;
 * the order and the words are here, once for every place that opens the
 * pick.
 */
import type { BlockerSide } from "../../ipc/generated/tasks/BlockerSide";
import type { TaskHead } from "../../ipc/generated/tasks/TaskHead";
import type { TaskStatus } from "../../ipc/generated/tasks/TaskStatus";
import type { TaskView } from "../../ipc/generated/tasks/TaskView";
import { byQueue, viewsOfTeam, type HeldBoard } from "./boardView";
import type { PaletteRowView, PaletteSectionView, PaletteView } from "./palette";
import { epicMarkOf, statusRing } from "./taskRowView";
import { FIELD_WORDS, LOADING, NO_EPIC_CHOICE, POOL_LABEL, POOL_PICK, STATUS_LABEL, shownName } from "./words";

/** What is picked for a task on the board and for one still in the form:
 * the epic it is under, and who does it. */
export type FormPick = "epic" | "assignee";

/** What a task's pickers pick: those, a task it waits on, a task that waits
 * on it, an artifact to attach, a task to put under it. */
export type PaletteKind = FormPick | BlockerSide | "artifact" | "epic-task";

/** The new task, as a pick for the form names it: it has no number yet. */
export const NEW_TASK_NAME = "the new task";

const WORDS = {
  blockedBy: "Blocked by",
  blockedByPrompt: (id: string) => `Find a task ${id} waits on…`,
  blockedByChosen: "Waits on",
  blocks: "Blocks",
  blocksPrompt: (id: string) => `Find a task that waits on ${id}…`,
  blocksChosen: "Waiting on it",
  sameEpic: "In the same epic",
  team: "The team's tasks",
  restOfTeam: "The rest of the team",
  /** What may be linked, whatever was typed. */
  linkable: "only the team's open tasks that keep the links free of cycles",
  epicTask: "Add to the epic",
  epicTaskPrompt: (id: string) => `Find a task to put under ${id}…`,
  epicTaskChosen: "In the epic",
  noEpic: "Without an epic",
  joinable: "only the team's work under no epic, open while the epic is",
  attach: "Attach artifact",
  attachPrompt: (id: string) => `Attach to ${id}…`,
  attached: "Attached",
  workspaceArtifacts: "The workspace's artifacts",
  epicPrompt: (who: string) => `Find an epic for ${who}…`,
  now: "Now",
  leaveEpic: "Leave the epic",
  noEpicRow: (who: string) => `${who} stands on its own`,
  noEpicMatches: (text: string) => `No epic matches “${text}”`,
  assigneePrompt: (who: string) => `Assign ${who} to…`,
  teamOf: (name: string) => `Team ${name}`,
  nobody: "Nobody",
  unassigned: "Unassigned",
  wholeTeam: "whoever takes it",
  left: "not on the team",
  noOne: (text: string) => `No one matches “${text}”`,
  /** How many open tasks of the team somebody has. */
  holds: (count: number) => (count === 0 ? "nothing open" : count === 1 ? "1 open task" : `${count} open tasks`),
  /** Nothing is left under `text` — what was looked for, and in what. */
  noTask: (text: string, offered: string) => (text === "" ? `No task to choose — ${offered}` : `No task matches “${text}” — ${offered}`),
  noArtifact: (text: string) => (text === "" ? "No artifact to choose" : `No artifact matches “${text}”`),
};

/** What a row says of a task. */
type Offered = Pick<TaskHead, "id" | "title" | "status" | "assignee">;

/** The tasks a pick is made of. */
export interface TaskPickRows {
  /** Those picked already. */
  chosen: readonly Offered[];
  /** Those the board offers; null until it answered. */
  offered: readonly Offered[] | null;
}

/** A task's row: its ring says the status, so its end says who has it. */
const taskRow =
  (chosen: boolean, person: string) =>
  (task: Offered): PaletteRowView => ({
    value: task.id,
    key: task.id,
    name: task.title,
    aside: shownName(task.assignee ?? POOL_LABEL, person),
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
 * epic's own (`inEpic`) before the rest of the team. */
export function blockerPick(id: string, side: BlockerSide, rows: TaskPickRows, inEpic: (id: string) => boolean, person: string): PaletteView {
  const blockedBy = side === "blocked-by";
  const offered = toOffer(rows);
  const near = offered.filter((task) => inEpic(task.id));
  const rest = offered.filter((task) => !inEpic(task.id));
  return {
    label: blockedBy ? WORDS.blockedBy : WORDS.blocks,
    placeholder: blockedBy ? WORDS.blockedByPrompt(id) : WORDS.blocksPrompt(id),
    empty: (text) => (rows.offered === null ? LOADING : WORDS.noTask(text, WORDS.linkable)),
    read: rows.offered !== null,
    sections: filled([
      { title: blockedBy ? WORDS.blockedByChosen : WORDS.blocksChosen, items: rows.chosen.map(taskRow(true, person)) },
      { title: WORDS.sameEpic, items: near.map(taskRow(false, person)) },
      { title: rows.chosen.length + near.length > 0 ? WORDS.restOfTeam : WORDS.team, items: rest.map(taskRow(false, person)) },
    ]),
    several: true,
  };
}

/** The tasks under the epic `id`, and those that could be put there. */
export function epicTaskPick(id: string, rows: TaskPickRows, person: string): PaletteView {
  return {
    label: WORDS.epicTask,
    placeholder: WORDS.epicTaskPrompt(id),
    empty: (text) => (rows.offered === null ? LOADING : WORDS.noTask(text, WORDS.joinable)),
    read: rows.offered !== null,
    sections: filled([
      { title: WORDS.epicTaskChosen, items: rows.chosen.map(taskRow(true, person)) },
      { title: WORDS.noEpic, items: toOffer(rows).map(taskRow(false, person)) },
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

/** Where each status stands among the epics offered: the work in hand
 * first, what is over last. */
const EPICS_AT: Record<TaskStatus, number> = {
  "in-progress": 0,
  review: 1,
  blocked: 2,
  todo: 3,
  backlog: 4,
  done: 5,
  cancelled: 6,
};

/**
 * The epic `who` (a task's number, or the new task) is under, `current`, and
 * those the board offers it, by status and in the queue's order. Leaving is
 * the last row, and no text hides it. Under none, that is the row chosen: it
 * stands first, and a text hides it as any other — else it would stand
 * between the field and what was looked for.
 */
export function epicPick(who: string, current: TaskView | null, offered: readonly TaskView[], board: HeldBoard, teamId: string): PaletteView {
  const row = (chosen: boolean) => ({ head, facts }: TaskView): PaletteRowView => ({
    value: head.id,
    key: head.id,
    name: head.title,
    aside: facts.epicTasks === null ? undefined : epicMarkOf(facts.epicTasks).summary,
    ring: statusRing(head.status),
    chosen,
  });
  const none = { value: NO_EPIC_CHOICE.value, name: NO_EPIC_CHOICE.label, aside: WORDS.noEpicRow(who) };
  const inQueue = byQueue(board, teamId);
  const others = offered.filter((epic) => epic.head.id !== current?.head.id).sort((a, b) => inQueue(a.head.id, b.head.id));
  const statuses = [...new Set(others.map((epic) => epic.head.status))].sort((a, b) => EPICS_AT[a] - EPICS_AT[b]);
  return {
    label: FIELD_WORDS.epic,
    placeholder: WORDS.epicPrompt(who),
    empty: WORDS.noEpicMatches,
    read: true,
    sections: [
      { title: WORDS.now, items: [current === null ? { ...none, chosen: true } : row(true)(current)] },
      ...statuses.map((status) => ({ title: STATUS_LABEL[status], items: others.filter((epic) => epic.head.status === status).map(row(false)) })),
      ...(current === null ? [] : [{ title: WORDS.leaveEpic, items: [{ ...none, chosen: false, stays: true as const }] }]),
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
  const open = viewsOfTeam(board, team.id).filter((task) => board.facts.open.includes(task.head.status));
  const held = (role: string) => open.filter((task) => task.head.assignee === role).length;
  const roles = [...(current === null ? [] : [current]), ...roster.filter((role) => role !== current)];
  return {
    label: FIELD_WORDS.assignee,
    placeholder: WORDS.assigneePrompt(who),
    empty: WORDS.noOne,
    read: true,
    sections: filled([
      {
        title: WORDS.teamOf(team.name),
        items: roles.map((role) => ({
          value: role,
          name: role,
          aside: roster.includes(role) ? WORDS.holds(held(role)) : WORDS.left,
          chosen: role === current,
        })),
      },
      { title: WORDS.nobody, items: [{ value: POOL_PICK, name: WORDS.unassigned, aside: WORDS.wholeTeam, chosen: current === null }] },
    ]),
    several: false,
  };
}

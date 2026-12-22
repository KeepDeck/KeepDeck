/**
 * What each pick of the board offers in the palette: its rows, in their
 * sections, and its words. Which rows may be offered is the board's answer;
 * the order and the words are here, once for every place that opens the
 * pick.
 */
import type { BlockerSide } from "../../ipc/generated/tasks/BlockerSide";
import type { TaskHead } from "../../ipc/generated/tasks/TaskHead";
import type { PaletteRowView, PaletteSectionView, PaletteView } from "./palette";
import { statusRing } from "./taskRowView";
import { LOADING, POOL_LABEL, shownName } from "./words";

/** What a task's pickers pick: a task it waits on, a task that waits on
 * it, an artifact to attach, a task to put under it. */
export type PaletteKind = BlockerSide | "artifact" | "epic-task";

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

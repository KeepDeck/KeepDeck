import { Channel, invoke } from "@tauri-apps/api/core";
import type { WriteSource } from "../domain/lifecycle";
import { taggedAs } from "./codes";
import { sourceWire } from "./writeSource";
import type { Asker } from "./generated/shell/Asker";
import type { AgentAnswer } from "./generated/tasks/AgentAnswer";
import type { AgentRead } from "./generated/tasks/AgentRead";
import type { Answered } from "./generated/tasks/Answered";
import type { Asked } from "./generated/tasks/Asked";
import type { CappedField } from "./generated/tasks/CappedField";
import type { Enabling } from "./generated/tasks/Enabling";
import type { Hit } from "./generated/tasks/Hit";
import type { PaletteRange } from "./generated/tasks/PaletteRange";
import type { IntentGuard } from "./generated/tasks/IntentGuard";
import type { LabelMeasure } from "./generated/tasks/LabelMeasure";
import type { Matches } from "./generated/tasks/Matches";
import type { Measure } from "./generated/tasks/Measure";
import type { NotRead } from "./generated/tasks/NotRead";
import type { Op } from "./generated/tasks/Op";
import type { PageAnswer } from "./generated/tasks/PageAnswer";
import type { PageRead } from "./generated/tasks/PageRead";
import type { Published } from "./generated/tasks/Published";
import type { TaskSearch } from "./generated/tasks/TaskSearch";
import type { Unread } from "./generated/tasks/Unread";
import type { StoreError } from "./generated/tasks/StoreError";
import type { StoreStatus } from "./generated/tasks/StoreStatus";

/**
 * The task board's Rust surface: the enable (it claims the store
 * root and opens the task database in it) and the database itself —
 * every board in one store (keepdeck-tasks). Its wire types are generated
 * from the Rust structs (./generated/tasks).
 */

/** The boards opened. Refused with an `Enabling`. */
export async function tasksEnable(): Promise<void> {
  await invoke("tasks_enable");
}

const ENABLING: Record<Enabling["kind"], true> = { claim: true, store: true, "no-root": true };

/** Whether a thrown value is the boards' coded refusal to open. */
export function isEnabling(value: unknown): value is Enabling {
  return taggedAs(value, "kind", ENABLING);
}

// ── The boards' machines (keepdeck-tasks): what they publish, what they are
// asked and read. A refusal arrives as a code — `Unread`, `NotRead`, or an
// `Asked` that says it — never a sentence.

const UNREAD: Record<Unread["kind"], true> = { off: true, refused: true, unpublished: true };

/** Whether a thrown value is a board's coded refusal to be opened. */
export function isUnread(value: unknown): value is Unread {
  return taggedAs(value, "kind", UNREAD);
}

const NOT_READ: Record<NotRead["kind"], true> = { board: true, read: true, store: true };

/** Whether a thrown value is a read's coded refusal. */
export function isNotRead(value: unknown): value is NotRead {
  return taggedAs(value, "kind", NOT_READ);
}

/** What the boards and the store publish, on one channel from now: every
 * board, and the store, tell this page their state all over. Once per page
 * life. */
export async function tasksSubscribe(onPublished: (message: Published) => void): Promise<void> {
  const channel = new Channel<Published>();
  channel.onmessage = onPublished;
  await invoke("tasks_subscribe", { onPublished: channel });
}

/** The board of `workspace` opened for the page: the life it is shown,
 * once its board was handed to the channel. Refused with an `Unread`. */
export function tasksOpen(workspace: string): Promise<number> {
  return invoke<number>("tasks_open", { workspace });
}

/** What `asker`, of the team's `roster`, asks of the board of `source`'s
 * workspace — `source` the writer as the app knows it. Never refused: every
 * answer is an `Asked`. */
export function tasksIntent(source: WriteSource, asker: Asker, roster: string[], op: Op, guard?: IntentGuard): Promise<Asked> {
  return invoke<Asked>("tasks_intent", { source: sourceWire(source), asker, roster, op, guard });
}

/** What an agent, of the team's `roster`, reads of its own team's tasks.
 * Refused with a `NotRead`. */
export function tasksRead(source: WriteSource, asker: Asker, roster: string[], read: AgentRead): Promise<Answered<AgentAnswer>> {
  return invoke<Answered<AgentAnswer>>("tasks_read", { source: sourceWire(source), asker, roster, read });
}

/** A search of its own team's tasks by an agent of the team's `roster`.
 * Refused with a `NotRead`. */
export function tasksFind(source: WriteSource, asker: Asker, roster: string[], search: TaskSearch): Promise<Answered<Hit[]>> {
  return invoke<Answered<Hit[]>>("tasks_find", { source: sourceWire(source), asker, roster, search });
}

/** A person's search of `workspace`'s tasks, every team's and the closed
 * ones too, best first. It sees what is saved, and a task's number at once.
 * Refused with a `NotRead`. */
export function tasksSearch(workspace: string, query: string): Promise<Answered<Matches>> {
  return invoke<Answered<Matches>>("tasks_search", { workspace, query });
}

/** One page of tasks matching every fragment, with team names keyed by team id. */
export function tasksPaletteSearch(workspace: string, query: string, teams: Record<string, string>, range?: PaletteRange): Promise<Answered<Matches>> {
  return invoke<Answered<Matches>>("tasks_palette_search", { workspace, query, teams, range });
}

/** What the page reads of the task a person has open. Refused with a
 * `NotRead`. */
export function tasksTask(workspace: string, id: string, read: PageRead): Promise<Answered<PageAnswer>> {
  return invoke<Answered<PageAnswer>>("tasks_task", { workspace, id, read });
}

/** The keys a task the person makes now under `epic` or none,
 * could wait on: what the create would take. Refused with a `NotRead`. */
export function tasksNewBlockers(workspace: string, epic: string | null): Promise<Answered<string[]>> {
  return invoke<Answered<string[]>>("tasks_new_blockers", { workspace, epic });
}

/** A capped field as it is typed: kept length, cap, and what it would be
 * refused for. */
export function tasksMeasure(field: CappedField, text: string): Promise<Measure> {
  return invoke<Measure>("tasks_measure", { field, text });
}

/** A label as it is typed: as the board would keep it, and what it would be
 * refused for. */
export function tasksMeasureLabel(text: string): Promise<LabelMeasure> {
  return invoke<LabelMeasure>("tasks_measure_label", { text });
}

// ── The task database (keepdeck-tasks): every board in one store ─────────
// A refusal arrives as a StoreError — a code the caller acts on (whether
// to try again, whether the database is in doubt), never a sentence.


const STORE_ERROR: Record<StoreError["code"], true> = {
  off: true,
  busy: true,
  diskFull: true,
  io: true,
  constraint: true,
  conflict: true,
  inconsistent: true,
  corrupt: true,
  missing: true,
  schemaTooNew: true,
  invalid: true,
  notReplaceable: true,
  noSuchBackup: true,
  migrationFailed: true,
  forgotten: true,
  staleTeams: true,
  stale: true,
};

/** Whether a thrown value is the store's coded refusal. */
export function isStoreError(value: unknown): value is StoreError {
  return taggedAs(value, "code", STORE_ERROR);
}

export async function tasksStatus(): Promise<StoreStatus> {
  return await invoke<StoreStatus>("tasks_status");
}

export async function tasksRestoreBackup(at: number): Promise<void> {
  await invoke("tasks_restore_backup", { at });
}

/** No backup to restore: a new database takes the place of the one lost. */
export async function tasksStartEmpty(): Promise<void> {
  await invoke("tasks_start_empty");
}

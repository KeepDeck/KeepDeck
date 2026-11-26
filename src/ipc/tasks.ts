import { Channel, invoke } from "@tauri-apps/api/core";
import type { WriteSource } from "../domain/lifecycle";
import { sourceWire } from "./writeSource";
import type { Actor } from "./generated/tasks/Actor";
import type { AgentAnswer } from "./generated/tasks/AgentAnswer";
import type { AgentRead } from "./generated/tasks/AgentRead";
import type { Answered } from "./generated/tasks/Answered";
import type { Asked } from "./generated/tasks/Asked";
import type { CappedField } from "./generated/tasks/CappedField";
import type { Hit } from "./generated/tasks/Hit";
import type { LabelMeasure } from "./generated/tasks/LabelMeasure";
import type { Measure } from "./generated/tasks/Measure";
import type { NotRead } from "./generated/tasks/NotRead";
import type { Op } from "./generated/tasks/Op";
import type { PageAnswer } from "./generated/tasks/PageAnswer";
import type { PageRead } from "./generated/tasks/PageRead";
import type { Published } from "./generated/tasks/Published";
import type { TaskSearch } from "./generated/tasks/TaskSearch";
import type { Unread } from "./generated/tasks/Unread";
import type { Applied } from "./generated/tasks/Applied";
import type { ChangeSet } from "./generated/tasks/ChangeSet";
import type { LegacyBoard } from "./generated/tasks/LegacyBoard";
import type { MigrationSource } from "./generated/tasks/MigrationSource";
import type { SearchHit } from "./generated/tasks/SearchHit";
import type { StoreError } from "./generated/tasks/StoreError";
import type { StoreStatus } from "./generated/tasks/StoreStatus";
import type { StoredBoard } from "./generated/tasks/StoredBoard";

/**
 * The task board's Rust surface: the enable pair (claim and release the
 * store root, opening the task database in it) and the database itself —
 * every board in one store (keepdeck-tasks). Its wire types are generated
 * from the Rust structs (./generated/tasks); the board files are read only
 * by the move into the database.
 */

export async function tasksEnable(): Promise<void> {
  await invoke("tasks_enable");
}

export async function tasksDisable(): Promise<void> {
  await invoke("tasks_disable");
}

// ── The boards' machines (keepdeck-tasks): what they publish, what they are
// asked and read. A refusal arrives as a code — `Unread`, `NotRead`, or an
// `Asked` that says it — never a sentence.

/** Whether a thrown value is a board's coded refusal to be opened. */
export function isUnread(value: unknown): value is Unread {
  const kind = typeof value === "object" && value !== null ? (value as { kind?: unknown }).kind : undefined;
  return kind === "off" || kind === "refused" || kind === "unpublished";
}

/** Whether a thrown value is a read's coded refusal. */
export function isNotRead(value: unknown): value is NotRead {
  const kind = typeof value === "object" && value !== null ? (value as { kind?: unknown }).kind : undefined;
  return kind === "board" || kind === "read" || kind === "store";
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

/** What `actor`, of the team's `roster`, asks of the board of `source`'s
 * workspace — `source` the writer as the app knows it. Never refused: every
 * answer is an `Asked`. */
export function tasksIntent(source: WriteSource, actor: Actor, roster: string[], op: Op): Promise<Asked> {
  return invoke<Asked>("tasks_intent", { source: sourceWire(source), actor, roster, op });
}

/** What an agent reads of its team's tasks. Refused with a `NotRead`. */
export function tasksRead(source: WriteSource, actor: Actor, team: string, read: AgentRead): Promise<Answered<AgentAnswer>> {
  return invoke<Answered<AgentAnswer>>("tasks_read", { source: sourceWire(source), actor, team, read });
}

/** An agent's search of its team's tasks. Refused with a `NotRead`. */
export function tasksFind(source: WriteSource, actor: Actor, team: string, search: TaskSearch): Promise<Answered<Hit[]>> {
  return invoke<Answered<Hit[]>>("tasks_find", { source: sourceWire(source), actor, team, search });
}

/** What the page reads of the task a person has open. Refused with a
 * `NotRead`. */
export function tasksTask(workspace: string, id: string, read: PageRead): Promise<Answered<PageAnswer>> {
  return invoke<Answered<PageAnswer>>("tasks_task", { workspace, id, read });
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

/** Drop a closing workspace's board — its rows and its old files.
 * Idempotent; called from workspace deletion, the one place that knows the
 * live workspace set. */
export async function tasksDropWorkspace(wsId: string): Promise<void> {
  await invoke("tasks_drop_workspace", { wsId });
}

// ── The task database (keepdeck-tasks): every board in one store ─────────
// A refusal arrives as a StoreError — a code the caller acts on (whether
// to try again, whether the database is in doubt), never a sentence.


/** Whether a thrown value is the store's coded refusal. */
export function isStoreError(value: unknown): value is StoreError {
  return typeof value === "object" && value !== null && typeof (value as { code?: unknown }).code === "string";
}

export async function tasksStatus(): Promise<StoreStatus> {
  return await invoke<StoreStatus>("tasks_status");
}

/** A workspace's board, or null when it has none yet. */
export async function tasksLoad(workspace: string): Promise<StoredBoard | null> {
  return await invoke<StoredBoard | null>("tasks_load", { workspace });
}

export async function tasksLoadAll(): Promise<StoredBoard[]> {
  return await invoke<StoredBoard[]>("tasks_load_all");
}

/** Apply a change for `source` — who made it, as the app knows the writer.
 * The store refuses, under its own lock, a writer the lifecycle has
 * forgotten. It crosses as the Rust `Source` spells it. */
export async function tasksApply(source: WriteSource, change: ChangeSet): Promise<Applied> {
  return await invoke<Applied>("tasks_apply", { source: sourceWire(source), change });
}

export async function tasksSearch(query: string, boards: string[], limit: number): Promise<SearchHit[]> {
  return await invoke<SearchHit[]>("tasks_search", { query, boards, limit });
}

/** Every board file on disk, read at once — the migration's source. */
export async function tasksLegacyBoards(): Promise<LegacyBoard[]> {
  return await invoke<LegacyBoard[]>("tasks_legacy_boards");
}

export async function tasksImport(boards: StoredBoard[], sources: MigrationSource[]): Promise<void> {
  await invoke("tasks_import", { boards, sources });
}

export async function tasksMigrationSources(): Promise<MigrationSource[]> {
  return await invoke<MigrationSource[]>("tasks_migration_sources");
}

/** The database becomes the source. */
export async function tasksActivateMigration(): Promise<void> {
  await invoke("tasks_activate_migration");
}

/** Every board.json left becomes its board.pre-db.json copy — once the database is the source. */
export async function tasksRetireLegacy(): Promise<void> {
  await invoke("tasks_retire_legacy");
}

export async function tasksDiscardMigration(): Promise<void> {
  await invoke("tasks_discard_migration");
}

/** The move ended without the boards moving in: a recovery waiting on it closes. */
export async function tasksFailMigration(): Promise<void> {
  await invoke("tasks_fail_migration");
}

export async function tasksRestoreBackup(at: number): Promise<void> {
  await invoke("tasks_restore_backup", { at });
}

/** No backup to restore: a new database takes the place of the one lost. */
export async function tasksStartEmpty(): Promise<void> {
  await invoke("tasks_start_empty");
}

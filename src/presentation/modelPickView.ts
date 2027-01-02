/**
 * The "Add member" dialog's two model fields, from what the person picked and
 * what the agent's list says. Whether the list still has a choice is the
 * list's own word (`gap`), taken only once it is settled: while a newer one is
 * read, nothing is said against the pick.
 */
import type { ModelChoice } from "@keepdeck/plugin-api";
import type { ModelRow } from "../ipc/generated/model-catalog/ModelRow";
import type { ModelsAnswer } from "../ipc/generated/model-catalog/ModelsAnswer";
import { matchesEitherLayout } from "./rowSearch";

export const MODEL_PICK_WORDS = {
  model: "Model",
  effort: "Effort",
  own: "CLI's own settings",
  search: "Search models",
  noneFound: "No model matches",
  reading: "Reading the models…",
  failed: "Could not read the models. Reopen this dialog to try again.",
  stale: "Could not refresh the models. This list may be out of date.",
  gone: (id: string) => `${id}, no longer offered`,
} as const;

/** The first row of either field: what the CLI decides. No id is empty. */
const NOT_CHOSEN = "";

/** One agent's pick while the dialog stands. */
export interface ModelPick {
  /** What a person last started this agent on here. */
  remembered: ModelChoice | null;
  /** Null = the CLI's own settings. */
  pick: ModelChoice | null;
  /** What the list answered about `pick`; null before the first answer. */
  answer: ModelsAnswer | null;
}

export interface PickRow {
  value: string;
  name: string;
  /** Beside the name, in quieter ink. */
  aside?: string;
  /** Under the name in the open list, in the CLI's own words. */
  description?: string;
  disabled?: true;
}

export interface PickField {
  rows: PickRow[];
  value: string;
  /** Shows its value and opens nothing. */
  idle: boolean;
  /** Said on the label's line about the list: being read, unread or old. */
  status: string | null;
  /** All that line may come to say: it holds room for the longest, so no
   * answer moves the fields. */
  statuses: readonly string[];
  /** Said under the field. */
  hint: string | null;
}

export interface ModelPickView {
  model: PickField;
  /** Null where there is no level to choose. */
  effort: PickField | null;
  /** The pick is not offered any more: another has to be made. */
  blocked: boolean;
}

export function newModelPick(remembered: ModelChoice | null): ModelPick {
  return { remembered, pick: remembered, answer: null };
}

/** The model picked by its row's value. The effort stays where the new model
 * has that level; a model nothing is known of comes back as remembered. */
export function withModel(state: ModelPick, value: string): ModelPick {
  const { remembered, pick } = state;
  if (value === (pick?.id ?? NOT_CHOSEN)) return state;
  if (value === NOT_CHOSEN) return { ...state, pick: null, answer: settledFor(state.answer) };
  const row = rowOf(state.answer, value);
  if (!row && remembered?.id === value) return { ...state, pick: remembered, answer: settledFor(state.answer) };
  const effort = row?.efforts.find(({ id }) => id === pick?.effort)?.id;
  return { ...state, pick: { id: value, ...(effort !== undefined && { effort }) }, answer: settledFor(state.answer) };
}

/** The effort picked by its row's value. */
export function withEffort(state: ModelPick, value: string): ModelPick {
  const { pick, answer } = state;
  if (!pick || value === (pick.effort ?? NOT_CHOSEN)) return state;
  return { ...state, pick: { id: pick.id, ...(value !== NOT_CHOSEN && { effort: value }) }, answer: settledFor(answer) };
}

/** The answer once something it offers was picked: it lacks nothing of that. */
function settledFor(answer: ModelsAnswer | null): ModelsAnswer | null {
  return answer?.kind === "ready" ? { ...answer, gap: null } : answer;
}

function rowOf(answer: ModelsAnswer | null, id: string | undefined): ModelRow | undefined {
  return answer?.kind === "ready" ? answer.catalog.models.find((row) => row.id === id) : undefined;
}

/** The fields, or null for an agent that offers no list. */
export function modelPickView({ remembered, pick, answer }: ModelPick): ModelPickView | null {
  if (answer?.kind === "notOffered") return null;
  const gap = answer?.kind === "ready" && answer.age !== "refreshing" ? answer.gap : null;
  const idle = answer === null;
  return {
    model: {
      rows: modelRows(remembered, pick, answer, gap === "model"),
      value: pick?.id ?? NOT_CHOSEN,
      idle,
      status: statusOf(answer),
      statuses: [MODEL_PICK_WORDS.reading, MODEL_PICK_WORDS.failed, MODEL_PICK_WORDS.stale],
      hint: null,
    },
    effort: gap === "model" || !pick ? null : effortField(remembered, pick, rowOf(answer, pick.id), idle, gap === "effort"),
    blocked: gap !== null,
  };
}

/** The rows a typed text leaves: each word of it is in the name, beside the
 * name or in the id, where the provider stands. Not in the description: its
 * common words would bring back rows nobody meant. The CLI's own settings go
 * by their name alone: what stands beside them is the default model's name,
 * and a search for that model would lead with them. */
export function rowsFound(rows: readonly PickRow[], text: string): PickRow[] {
  const found = matchesEitherLayout(text);
  return rows.filter(({ name, aside, value }) => found(value === NOT_CHOSEN ? { name } : { name, also: `${aside ?? ""}\n${value}` }));
}

function statusOf(answer: ModelsAnswer | null): string | null {
  if (answer === null) return MODEL_PICK_WORDS.reading;
  if (answer.kind === "failed") return MODEL_PICK_WORDS.failed;
  return answer.kind === "ready" && answer.age === "stale" ? MODEL_PICK_WORDS.stale : null;
}

function modelRows(remembered: ModelChoice | null, pick: ModelChoice | null, answer: ModelsAnswer | null, gone: boolean): PickRow[] {
  const catalog = answer?.kind === "ready" ? answer.catalog : null;
  const usual = catalog?.models.find(({ id }) => id === catalog.defaultId);
  const own: PickRow = { value: NOT_CHOSEN, name: MODEL_PICK_WORDS.own, ...(usual && { aside: usual.label }) };
  const listed = (catalog?.models ?? []).map(
    ({ id, label, version, description, resolvedId }): PickRow => ({
      value: id,
      name: version ? `${label} ${version}` : label,
      ...(resolvedId !== undefined && resolvedId !== id && { aside: resolvedId }),
      ...(description !== undefined && { description }),
    }),
  );
  // Without a list the remembered model is all there is to choose from.
  const known = catalog ? [pick?.id] : [remembered?.id, pick?.id];
  return [own, ...unlisted(known, listed, gone), ...listed];
}

function effortField(
  remembered: ModelChoice | null,
  pick: ModelChoice,
  row: ModelRow | undefined,
  idle: boolean,
  gone: boolean,
): PickField | null {
  const listed = (row?.efforts ?? []).map(
    ({ id, label, description }): PickRow => ({ value: id, name: label, ...(description !== undefined && { description }) }),
  );
  const known = row ? [pick.effort] : [remembered?.id === pick.id ? remembered.effort : undefined, pick.effort];
  const levels = [...unlisted(known, listed, gone), ...listed];
  if (levels.length === 0) return null;
  const value = pick.effort ?? NOT_CHOSEN;
  return {
    // No level beside it: the person's own config may name another than the
    // model's default, and the list knows only that one.
    rows: [{ value: NOT_CHOSEN, name: MODEL_PICK_WORDS.own }, ...levels],
    value,
    idle,
    status: null,
    statuses: [],
    hint: levels.find((level) => level.value === value)?.description ?? null,
  };
}

/** Rows for the ids no listed row has, each once, by their bare id. */
function unlisted(ids: readonly (string | undefined)[], listed: readonly PickRow[], gone: boolean): PickRow[] {
  const missing = new Set(ids.filter((id) => id !== undefined && listed.every(({ value }) => value !== id)));
  return [...missing].flatMap((id) =>
    id === undefined ? [] : [gone ? { value: id, name: MODEL_PICK_WORDS.gone(id), disabled: true as const } : { value: id, name: id }],
  );
}

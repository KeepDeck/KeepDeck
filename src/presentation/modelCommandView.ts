/**
 * The models an agent offers as an agent reads them through the commands:
 * what the arguments are for, a list, and why a choice was not taken. A
 * command's error is text, so a refusal begins with its code.
 */
import { CLI_DEFAULT, modelName } from "../domain/agents";
import type { ModelChoice } from "../ipc/generated/lifecycle/ModelChoice";
import type { ModelCatalog } from "../ipc/generated/model-catalog/ModelCatalog";
import type { ModelRow } from "../ipc/generated/model-catalog/ModelRow";
import type { ModelsAnswer } from "../ipc/generated/model-catalog/ModelsAnswer";

const FORMS = `${modelName("<id>")} with an id from agent.models, or ${CLI_DEFAULT} for what its CLI is set to`;

export const MODEL_COMMAND_WORDS = {
  list: "List the models an agent can start on, with the efforts of each and, where its CLI says it, a description of what a model is for and what an effort does: read the descriptions before choosing. Answers state: ready, not-offered (the agent gives no list), failed or not-read-yet (call again)",
  agentType: "An installed agent's id, as workspace.list shows a pane's agentType",
  team: "Team id or name: lists what the agent offers in that team's directory; the workspace's only folder when omitted",
  model: `The model it starts on, chosen on purpose: ${FORMS}. An agent that calls has to name one`,
  effort: `How it is to work: one of the efforts agent.models lists for that model. They differ in kind, not only in depth, so read their descriptions there first. Omitted, the CLI decides. Not with ${CLI_DEFAULT}`,
} as const;

/** The most models a refusal lists. */
const LINES = 40;

export type ModelRefusal =
  | { kind: "required" | "effortWithoutModel" | "teamRequired" }
  | { kind: "malformed"; model: string }
  | { kind: "unknown" | "effortUnknown"; agentType: string; choice: ModelChoice; catalog: ModelCatalog }
  | { kind: "notOffered" | "notReadYet"; agentType: string }
  /** `cwd` is the folder the list was asked for in. */
  | { kind: "failed"; agentType: string; cwd: string };

export function modelRefusalWords(refusal: ModelRefusal): string {
  switch (refusal.kind) {
    case "required":
      return `model-required: name the model the agent starts on: ${FORMS}`;
    case "malformed":
      return `model-malformed: "${refusal.model}" names no model. Write ${FORMS}`;
    case "effortWithoutModel":
      return `effort-without-model: an effort goes with a model. Name one as ${modelName("<id>")}, or leave effort out`;
    case "teamRequired":
      return "team-required: a list is read in one directory, and this workspace has no single folder. Name one of its teams in `team`";
    case "unknown":
      return `model-unknown: ${refusal.agentType} offers no ${modelName(refusal.choice.id)} here. ${offeredWords(refusal.catalog)}`;
    case "effortUnknown": {
      const { choice, catalog } = refusal;
      const efforts = catalog.models.find(({ id }) => id === choice.id)?.efforts.map(({ id }) => id) ?? [];
      const has = efforts.length > 0 ? `It has ${efforts.join(", ")}` : "It has no efforts: leave effort out";
      return `effort-unknown: ${modelName(choice.id)} has no effort "${choice.effort}". ${has}`;
    }
    case "notOffered":
      return `models-not-offered: ${refusal.agentType} gives no list of its models, so it starts only with model ${CLI_DEFAULT}`;
    case "failed":
      return `models-failed: the models of ${refusal.agentType} could not be read in ${refusal.cwd}. Check that the folder is there and try again, or use model ${CLI_DEFAULT}`;
    case "notReadYet":
      return `models-not-read-yet: the models of ${refusal.agentType} are still being read. Make the same call again`;
  }
}

function offeredWords({ models }: ModelCatalog): string {
  if (models.length === 0) return `Its list is empty: use model ${CLI_DEFAULT}`;
  const left = models.length - LINES;
  return ["It offers:", ...models.slice(0, LINES).map(modelLine), ...(left > 0 ? [`and ${left} more, see agent.models`] : [])].join("\n");
}

/** `id:opus (Opus 5.6): low, medium, high`. A label is its CLI's text, held
 * to the line. */
function modelLine({ id, label, version, efforts }: ModelRow): string {
  const called = [label, version].filter(Boolean).join(" ").replace(/\s+/g, " ");
  const levels = efforts.length > 0 ? `: ${efforts.map((effort) => effort.id).join(", ")}` : "";
  return `${modelName(id)} (${called})${levels}`;
}

/** What was asked for, as a command's answer repeats it. What the agent runs
 * on is its CLI's to say. */
export function modelAskedFor(choice: ModelChoice | undefined): { model: string; effort?: string } {
  if (!choice) return { model: CLI_DEFAULT };
  return { model: modelName(choice.id), ...(choice.effort !== undefined && { effort: choice.effort }) };
}

/** What `workspace.list` says a pane's agent last reported it runs on. */
export function modelReported(said: { choice: ModelChoice; observedAt: string } | undefined) {
  if (!said) return null;
  const { choice, observedAt } = said;
  return { model: modelName(choice.id), effort: choice.effort ?? null, observedAt };
}

export interface ListedEffort {
  /** As `team.add` takes it. */
  effort: string;
  /** What it does, in the CLI's own words. */
  description?: string;
}

export interface ListedModel {
  /** As `team.add` takes it. */
  model: string;
  label: string;
  version?: string;
  /** What it is for, in the CLI's own words. */
  description?: string;
  resolvedId?: string;
  efforts: ListedEffort[];
  defaultEffort?: string;
}

export interface ListedModels {
  agentType: string;
  state: "ready" | "not-offered" | "failed" | "not-read-yet";
  models: ListedModel[];
  /** The one its CLI starts on when nothing is chosen, as `team.add` takes
   * it. */
  default?: string;
  /** The last read failed: this is the list before it. */
  stale?: true;
}

/** The answer of `agent.models`; null for a list not read yet. */
export function modelsListed(agentType: string, answer: ModelsAnswer | null): ListedModels {
  if (answer?.kind !== "ready") {
    const state = answer === null ? "not-read-yet" : answer.kind === "failed" ? "failed" : "not-offered";
    return { agentType, state, models: [] };
  }
  const { models, defaultId } = answer.catalog;
  return {
    agentType,
    state: "ready",
    models: models.map(({ id, efforts, ...row }) => ({
      model: modelName(id),
      ...row,
      efforts: efforts.map((level) => ({
        effort: level.id,
        ...(level.description !== undefined && { description: level.description }),
      })),
    })),
    ...(defaultId !== undefined && { default: modelName(defaultId) }),
    ...(answer.age === "stale" && { stale: true }),
  };
}

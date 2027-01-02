import { errorMessage } from "@keepdeck/plugin-api";
import { CLI_DEFAULT, modelNamed } from "../../domain/agents";
import { teamFolder } from "../../domain/deck";
import type { ArgSpec, CommandArgs, CommandRegistry, CommandSource } from "../../domain/commands";
import type { ModelChoice } from "../../ipc/generated/lifecycle/ModelChoice";
import type { ModelsAnswer } from "../../ipc/generated/model-catalog/ModelsAnswer";
import type { ModelsPlace } from "../../ipc/generated/model-catalog/ModelsPlace";
import type { ModelsWant } from "../../ipc/generated/model-catalog/ModelsWant";
import { log } from "../../ipc/log";
import { CommandRefusal } from "../../presentation/commandFailure";
import { MODEL_COMMAND_WORDS as words, modelRefusalWords, modelsListed, type ModelRefusal } from "../../presentation/modelCommandView";
import type { ModelCatalogs } from "../modelCatalogs";
import { requiredStr, str } from "./args";
import type { CoreCommandDeps } from ".";
import { targetAgentType, targetTeam, targetProject } from "./targets";

/**
 * The model an agent is started on, as the commands take it, and the list an
 * agent chooses from. Whether a list has a choice, and when a list is read
 * again, is said where the lists are kept.
 */

/** The lists as the commands use them. */
export type ModelsPort = Pick<ModelCatalogs, "ask">;

/** How long a command waits for a list. An agent's call is answered within
 * 30 s (`REPLY_TIMEOUT`, src-tauri/src/mcp/bridge.rs) and a read may take
 * longer: a caller told of a timeout would find its agent landed all the
 * same. The read goes on, so the next call finds its list. */
const WAIT_MS = 20_000;

/** Not `required`: only an agent has to name a model, not the person's voice
 * or another plugin. */
export const MODEL_ARGS: ArgSpec[] = [
  { name: "model", type: "string", description: words.model },
  { name: "effort", type: "string", description: words.effort },
];

const refused = (refusal: ModelRefusal) => new CommandRefusal(modelRefusalWords(refusal));

/** The choice a call names; none for the CLI's own setting. */
export function modelAsked(args: CommandArgs, source: CommandSource): ModelChoice | undefined {
  const model = str(args, "model");
  const effort = str(args, "effort");
  const named = model === undefined ? undefined : modelNamed(model);
  if (model !== undefined && !named) throw refused({ kind: "malformed", model });
  if (named && named !== CLI_DEFAULT) return { id: named.id, ...(effort !== undefined && { effort }) };
  if (effort !== undefined) throw refused({ kind: "effortWithoutModel" });
  if (!named && source.kind === "external") throw refused({ kind: "required" });
  return undefined;
}

/** The answer of the lists, or null for one that takes too long. */
async function askInTime(models: ModelsPort, place: ModelsPlace, want: ModelsWant, choice?: ModelChoice): Promise<ModelsAnswer | null> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const late = new Promise<null>((resolve) => {
    timer = setTimeout(() => resolve(null), WAIT_MS);
  });
  const answer = models.ask(place, want, choice).catch((error: unknown): ModelsAnswer => {
    log.warn("web:models", `the models of ${place.agent} were not asked for: ${errorMessage(error)}`);
    return { kind: "failed" };
  });
  try {
    return await Promise.race([answer, late]);
  } finally {
    clearTimeout(timer);
  }
}

/** That the agent offers `choice` at `place`, or its refusal. */
export async function requireModel(models: ModelsPort, place: ModelsPlace, choice: ModelChoice): Promise<void> {
  const agentType = place.agent;
  const answer = await askInTime(models, place, "settled", choice);
  if (answer === null) throw refused({ kind: "notReadYet", agentType });
  if (answer.kind === "failed") throw refused({ kind: "failed", agentType, cwd: place.cwd });
  if (answer.kind !== "ready") throw refused({ kind: answer.kind, agentType });
  if (answer.gap === null) return;
  throw refused({ kind: answer.gap === "model" ? "unknown" : "effortUnknown", agentType, choice, catalog: answer.catalog });
}

export function registerModelCommands(
  registry: CommandRegistry,
  deps: Pick<CoreCommandDeps, "deck" | "agents" | "models">,
): (() => void)[] {
  return [
    registry.register({
      id: "agent.models",
      title: words.list,
      args: [
        { name: "agentType", type: "string", required: true, description: words.agentType },
        { name: "project", type: "string", required: true, description: "Project name or id" },
        { name: "team", type: "string", description: words.team },
      ],
      run: async (args) => {
        const project = targetProject(deps.deck(), requiredStr(args, "project"));
        const team = str(args, "team");
        const agent = targetAgentType(deps.agents(), requiredStr(args, "agentType"));
        const cwd = team !== undefined ? teamFolder(targetTeam(project, team)) : project.folders.length === 1 ? project.folders[0].path : null;
        if (cwd === null) throw refused({ kind: "teamRequired" });
        const place = { agent, project: { id: project.id, instance: project.instance }, cwd };
        return modelsListed(agent, await askInTime(deps.models, place, "held"));
      },
    }),
  ];
}

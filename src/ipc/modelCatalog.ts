import { Channel, invoke } from "@tauri-apps/api/core";
import type { ModelCatalog } from "@keepdeck/plugin-api";
import type { ModelChoice } from "./generated/lifecycle/ModelChoice";
import type { ModelsAnswer } from "./generated/model-catalog/ModelsAnswer";
import type { ModelsPlace } from "./generated/model-catalog/ModelsPlace";
import type { ModelsReadAsk } from "./generated/model-catalog/ModelsReadAsk";
import type { ModelsWant } from "./generated/model-catalog/ModelsWant";

/** The reads of the agents' models the page is asked for, on one channel from
 * now. Once per page life, and before the page tells which agents offer a
 * list: what was told before is forgotten. */
export async function modelCatalogSubscribe(onAsk: (ask: ModelsReadAsk) => void): Promise<void> {
  const channel = new Channel<ModelsReadAsk>();
  channel.onmessage = onAsk;
  await invoke("model_catalog_subscribe", { onAsk: channel });
}

/** The agent offers a list of models, for the first time or by another plugin
 * build; or offers none any more. */
export async function modelCatalogSource(agent: string, declared: boolean): Promise<void> {
  await invoke("model_catalog_source", { agent, declared });
}

/** The read asked for by `attempt` ended: with a list and the CLI's version
 * it was read with, or without. */
export async function modelCatalogReadEnded(
  attempt: number,
  read: { catalog: ModelCatalog; version: string | null } | null,
): Promise<void> {
  await invoke("model_catalog_read_ended", { attempt, read });
}

/** The agent's models at `place`, and what they lack of `choice`; `version` is
 * its CLI's, where it is known. */
export function modelCatalogAsk(
  place: ModelsPlace,
  want: ModelsWant,
  choice: ModelChoice | null,
  version: string | null,
): Promise<ModelsAnswer> {
  return invoke<ModelsAnswer>("model_catalog_ask", { place, want, choice, version });
}

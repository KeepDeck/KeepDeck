import { AGENT_FEATURE, findAgentFeature, type AgentFeature } from "../domain/agents";

/** Only bundled manifests can opt into a shared history. Both ends must
 * declare the same owner, even when only one client is currently active.
 * An external manifest cannot request another client's index or cleanup. */
export function historyStores(agents: readonly { id: string; features: readonly AgentFeature[] }[]) {
  const declared = new Map(agents.map(({ id, features }) => [
    id, findAgentFeature(features, AGENT_FEATURE.sessionHistory)?.parameters?.storeId,
  ]));
  const owners = new Map<string, string>();
  const aliases = new Map<string, string[]>();
  for (const [id, store] of declared) {
    if (typeof store !== "string" || store === id || declared.get(store) !== store) continue;
    owners.set(id, store);
    aliases.set(store, [...(aliases.get(store) ?? []), id]);
  }
  return {
    storeId: (agent: string) => owners.get(agent) ?? agent,
    aliases: (store: string) => aliases.get(store) ?? [],
  };
}

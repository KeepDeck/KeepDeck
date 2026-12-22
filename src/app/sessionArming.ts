import { tailWatches, type AgentUsage, type JsonlRequest, type SessionTailDialect } from "@keepdeck/plugin-api";
import type { TailArming } from "../ipc/usage";

/** How the files of a session are read, by a tail that follows them as by
 * whoever reads their end: what is carried out of them, and where the others
 * of the same session lie. The merge of the watches belongs to the contract:
 * see [`tailWatches`]. */
export function sessionArming(
  usage: AgentUsage | undefined,
  status: SessionTailDialect<JsonlRequest, unknown> | undefined,
  of: Pick<TailArming, "path" | "agent" | "session" | "since">,
): TailArming {
  return { ...of, watches: tailWatches(usage?.tail, status), siblings: usage?.tail?.siblings?.(of.path) ?? null };
}

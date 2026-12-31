import { isJsonRecord, parseJsonRecord, type AgentHooks, type ModelEffort, type ModelRow, type PluginRpc } from "@keepdeck/plugin-api";
import { CODEX_SERVICE } from "./service";

/** Codex gives its whole list in one page (0.180.0): more pages than this is
 * a server that never says it is done. */
const PAGES_MAX = 10;

/** Said without a word of the answer: this goes to the log. */
const UNREADABLE = "codex gave no list of its models that can be read";

/** The models Codex offers, in its order and under its names. Which one it
 * marks as its default is left out: the user's config.toml may name another. */
export function codexModels(rpc: PluginRpc): NonNullable<AgentHooks["models.list"]> {
  return async () => {
    const models: ModelRow[] = [];
    let cursor: string | null = null;
    for (let asked = 0; asked < PAGES_MAX; asked += 1) {
      const answer = await rpc.request({
        server: "app-server",
        method: "model/list",
        shared: CODEX_SERVICE,
        params: cursor === null ? {} : { cursor },
      });
      const page = parsePage(answer.result);
      if (!page) break;
      models.push(...page.models);
      if (page.next === null) return { models };
      cursor = page.next;
    }
    throw new Error(UNREADABLE);
  };
}

function parsePage(body: string): { models: ModelRow[]; next: string | null } | null {
  const page = parseJsonRecord(body);
  if (!page || !Array.isArray(page.data)) return null;
  const next = page.nextCursor ?? null;
  if (next !== null && typeof next !== "string") return null;
  const models: ModelRow[] = [];
  for (const item of page.data) {
    if (isJsonRecord(item) && item.hidden === true) continue;
    const row = isJsonRecord(item) ? modelRow(item) : null;
    if (!row) return null;
    models.push(row);
  }
  return { models, next };
}

function modelRow({
  // What `thread/start` takes.
  model: id,
  displayName: label,
  description: about,
  supportedReasoningEfforts: levels,
  defaultReasoningEffort: usual,
}: Record<string, unknown>): ModelRow | null {
  if (typeof id !== "string" || typeof label !== "string" || !Array.isArray(levels)) return null;
  const efforts: ModelEffort[] = [];
  for (const level of levels) {
    if (!isJsonRecord(level)) return null;
    const { reasoningEffort: effort, description } = level;
    if (typeof effort !== "string") return null;
    efforts.push({ id: effort, label: effort, ...(typeof description === "string" && { description }) });
  }
  return {
    id,
    label,
    ...(typeof about === "string" && { description: about }),
    efforts,
    ...(typeof usual === "string" && efforts.some(({ id }) => id === usual) && { defaultEffort: usual }),
  };
}

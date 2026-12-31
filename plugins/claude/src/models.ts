import {
  isJsonRecord,
  type AgentHooks,
  type ModelCatalog,
  type ModelRow,
  type PluginExec,
} from "@keepdeck/plugin-api";

/**
 * The models claude offers, as its own `/model` lists them: every row it
 * gives, in its order, with its own names. There is no table of names or
 * versions here to fall behind a release.
 *
 * Asked over the control protocol of a print-mode run, which answers with no
 * turn and no login (2.1.358). Each switch keeps something from starting or
 * being written: the user's hooks, the MCP servers of the user, the project
 * and the installed plugins, a session. A machine whose policy forbids
 * `--strict-mcp-config` gets no list rather than a run that starts them.
 */
const ARGS = [
  "-p",
  "--input-format",
  "stream-json",
  "--output-format",
  "stream-json",
  "--verbose",
  "--settings",
  JSON.stringify({ disableAllHooks: true }),
  "--strict-mcp-config",
  "--no-session-persistence",
];

/** The connectors of the user's claude.ai account are MCP servers too. */
const ENV: [string, string][] = [["ENABLE_CLAUDEAI_MCP_SERVERS", "false"]];

const ask = (request_id: string, subtype: string) =>
  `${JSON.stringify({ type: "control_request", request_id, request: { subtype } })}\n`;

/** `initialize` lists the models too, for a claude that does not answer
 * `list_models`. */
const INPUT = ask("init", "initialize") + ask("models", "list_models");

/** What asking claude needs from the host: one bounded run. */
export interface ModelsPorts {
  services: { exec: Pick<PluginExec, "read"> };
}

export function claudeModels(ctx: ModelsPorts): NonNullable<AgentHooks["models.list"]> {
  return async ({ cwd }) => {
    // How it exited does not matter: an answer that is there counts.
    const { stdout } = await ctx.services.exec.read({ command: "claude", args: ARGS, env: ENV, cwd, input: INPUT });
    const catalog = parseModels(stdout);
    // Said without a word of the output: this goes to the log.
    if (!catalog) throw new Error("claude gave no list of its models that can be read");
    return catalog;
  };
}

/** The list in what a run printed, one JSON object a line; null for none, or
 * for one with a row that has no name. */
export function parseModels(stdout: string): ModelCatalog | null {
  const answers = new Map<unknown, unknown>();
  for (const line of stdout.split("\n")) {
    const response = controlResponse(line);
    if (response?.subtype === "success" && isJsonRecord(response.response)) {
      answers.set(response.request_id, response.response.models);
    }
  }
  const listed = answers.has("models") ? answers.get("models") : answers.get("init");
  if (!Array.isArray(listed)) return null;
  const models: ModelRow[] = [];
  for (const item of listed) {
    if (isJsonRecord(item) && item.disabled === true) continue;
    const row = isJsonRecord(item) ? modelRow(item) : null;
    if (!row) return null;
    models.push(row);
  }
  return { models };
}

function controlResponse(line: string): Record<string, unknown> | null {
  let said: unknown;
  try {
    said = JSON.parse(line);
  } catch {
    return null;
  }
  return isJsonRecord(said) && said.type === "control_response" && isJsonRecord(said.response) ? said.response : null;
}

function modelRow({
  value: id,
  displayName: label,
  description,
  resolvedModel,
  supportsEffort,
  supportedEffortLevels: levels,
}: Record<string, unknown>): ModelRow | null {
  if (typeof id !== "string" || typeof label !== "string") return null;
  const efforts = supportsEffort === true && Array.isArray(levels) ? levels.filter((level) => typeof level === "string") : [];
  return {
    id,
    label,
    ...described(description, label),
    ...(typeof resolvedModel === "string" && { resolvedId: resolvedModel }),
    efforts: efforts.map((level) => ({ id: level, label: level })),
  };
}

/** What a row's description such as "Opus 5.6 · For complex work" says: the
 * version, and the text to read beside the name. A first part that is only the
 * model's name and version is left out of the text. */
function described(description: unknown, label: string): Pick<ModelRow, "version" | "description"> {
  if (typeof description !== "string") return {};
  const end = description.indexOf(" · ");
  const head = end > 0 ? description.slice(0, end) : "";
  if (head !== label && !head.startsWith(`${label} `)) return { description };
  const version = head.slice(label.length + 1);
  return { ...(version && { version }), description: description.slice(end + 3) };
}

import { isJsonRecord, parseJsonRecord, type AgentHooks, type ModelRow, type PluginExec } from "@keepdeck/plugin-api";

/** What asking kimi needs from the host: one bounded run. */
export interface ModelListPorts {
  services: { exec: Pick<PluginExec, "read"> };
}

/** The models the user set up in kimi, under the aliases kimi takes. The
 * output holds the providers' keys too, so nothing of it is ever said. */
export function kimiModelList({ services }: ModelListPorts): NonNullable<AgentHooks["models.list"]> {
  return async ({ cwd }) => {
    const { stdout } = await services.exec.read({ command: "kimi", args: ["provider", "list", "--json"], cwd });
    const models = parseModelList(stdout);
    if (!models) throw new Error("kimi gave no list of its models that can be read");
    return { models };
  };
}

export function parseModelList(stdout: string): ModelRow[] | null {
  const listed = parseJsonRecord(stdout)?.models;
  if (!isJsonRecord(listed)) return null;
  const models: ModelRow[] = [];
  for (const [alias, row] of Object.entries(listed)) {
    if (!isJsonRecord(row)) return null;
    models.push(modelRow(alias, row));
  }
  return models;
}

/** One row, as kimi takes it: its `overrides` beat its own fields. "off",
 * which kimi offers beside the levels, is left out: the row does not say
 * whether its model allows it. */
function modelRow(id: string, row: Record<string, unknown>): ModelRow {
  const { displayName, model, supportEfforts, defaultEffort } = { ...row, ...(isJsonRecord(row.overrides) && row.overrides) };
  const efforts = Array.isArray(supportEfforts) ? supportEfforts.filter((level) => typeof level === "string") : [];
  return {
    id,
    label: typeof displayName === "string" && displayName !== "" ? displayName : id,
    ...(typeof model === "string" && { resolvedId: model }),
    efforts: efforts.map((level) => ({ id: level, label: level })),
    ...(typeof defaultEffort === "string" && efforts.includes(defaultEffort) && { defaultEffort }),
  };
}

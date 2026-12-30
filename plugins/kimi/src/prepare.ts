import {
  errorMessage,
  isJsonRecord,
  parseJsonRecord,
  type JsonValue,
  type ModelChoice,
  type PluginExec,
  type PluginRpc,
} from "@keepdeck/plugin-api";

/** What making a session needs from the host: `kimi acp`, and a shell. */
export interface PreparePorts {
  services: { rpc: PluginRpc; exec: Pick<PluginExec, "read"> };
}

/**
 * A new session on the chosen model and effort, for the terminal to open: kimi
 * has no flag for the effort of a new one. `kimi acp` makes it, says what it
 * took, and lets go of it, since two processes must not hold one session.
 * Throws where kimi did not confirm the pair or still holds the session.
 */
export async function prepareSession({ services }: PreparePorts, cwd: string, choice: ModelChoice): Promise<string> {
  const ask = async (method: string, params: JsonValue, failed: string) => {
    let result: string;
    try {
      ({ result } = await services.rpc.request({ server: "acp", method, params }));
    } catch (error) {
      throw new Error(`${failed}: ${reasonOf(error)}`);
    }
    const answer = parseJsonRecord(result);
    if (!answer) throw new Error(failed);
    return answer;
  };

  const unmade = "Kimi did not make a session for the chosen model";
  const { sessionId } = await ask("session/new", { cwd: await realPath(services.exec, cwd), mcpServers: [] }, unmade);
  if (typeof sessionId !== "string" || sessionId === "") throw new Error(unmade);

  const set = async (configId: string, value: string, failed: string) => {
    const answer = await ask("session/set_config_option", { sessionId, configId, value }, failed);
    if (optionOf(answer, configId) !== value) throw new Error(failed);
  };
  const close = () => ask("session/close", { sessionId }, "Kimi did not let go of the session it made");
  try {
    await set("model", choice.id, `Kimi did not take the model "${choice.id}"`);
    // After the model: which levels there are depends on it.
    if (choice.effort !== undefined) {
      await set("thinking", choice.effort, `Kimi did not take the effort "${choice.effort}" for "${choice.id}"`);
    }
  } catch (error) {
    await close().catch(() => {});
    throw error;
  }
  await close();
  return sessionId;
}

/** The host ends the reason of a child that died with what it printed, and
 * that is not to be shown or logged. */
function reasonOf(error: unknown): string {
  return errorMessage(error).split("; stderr:")[0];
}

/** Kimi files a session under its folder's real path, and its terminal
 * refuses one made under another spelling. */
async function realPath(exec: Pick<PluginExec, "read">, cwd: string): Promise<string> {
  const { ok, stdout } = await exec.read({ command: "/bin/sh", args: ["-c", "pwd -P"], cwd });
  const path = stdout.replace(/\n$/, "");
  if (!ok || !path.startsWith("/")) throw new Error("The real path of the pane's folder could not be read");
  return path;
}

/** The value kimi says an option of the session has now. */
function optionOf({ configOptions }: Record<string, unknown>, id: string): unknown {
  if (!Array.isArray(configOptions)) return undefined;
  return configOptions.filter(isJsonRecord).find((option) => option.id === id)?.currentValue;
}

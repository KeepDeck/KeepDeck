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
  const { ask, set, close } = acp(services.rpc);
  const unmade = "Kimi did not make a session for the chosen model";
  const { sessionId } = await ask("session/new", { cwd: await realPath(services.exec, cwd), mcpServers: [] }, unmade);
  if (typeof sessionId !== "string" || sessionId === "") throw new Error(unmade);
  try {
    await set(sessionId, choice);
  } catch (error) {
    await close(sessionId).catch(() => {});
    throw error;
  }
  await close(sessionId);
  return sessionId;
}

/**
 * Puts a fork's clone on the pair its source was on, before the terminal
 * opens it: a clone comes without its rendered profile, and kimi binds one
 * without a profile to the defaults of config.toml.
 *
 * Nobody chose the pair now, so a pair kimi no longer takes does not cost the
 * person the fork: `warn` hears what was not kept. Throws only where kimi may
 * still hold the session.
 */
export async function restorePair(
  { services }: PreparePorts,
  cwd: string,
  sessionId: string,
  pair: ModelChoice,
  warn: (what: string) => void,
): Promise<void> {
  const { ask, set, close } = acp(services.rpc);
  try {
    // Not `session/load`, which replays the whole history to the client.
    const params = { sessionId, cwd: await realPath(services.exec, cwd), mcpServers: [] };
    await ask("session/resume", params, "Kimi did not open the session");
  } catch (error) {
    // Nothing to close: kimi refused, or the host stopped a silent one.
    warn(errorMessage(error));
    return;
  }
  try {
    // Both, though kimi already names them as the current ones: it reads that
    // from the clone's old records, and binds the defaults all the same
    // until they are set (2.11.0, live).
    await set(sessionId, pair);
  } catch (error) {
    warn(errorMessage(error));
  }
  await close(sessionId);
}

/** What is asked of `kimi acp` about a session it holds. */
function acp(rpc: PluginRpc) {
  const ask = async (method: string, params: JsonValue, failed: string) => {
    let result: string;
    try {
      ({ result } = await rpc.request({ server: "acp", method, params }));
    } catch (error) {
      throw new Error(`${failed}: ${reasonOf(error)}`);
    }
    const answer = parseJsonRecord(result);
    if (!answer) throw new Error(failed);
    return answer;
  };
  const setOption = async (sessionId: string, configId: string, value: string, failed: string) => {
    const answer = await ask("session/set_config_option", { sessionId, configId, value }, failed);
    if (optionOf(answer, configId) !== value) throw new Error(failed);
  };
  const set = async (sessionId: string, { id, effort }: ModelChoice) => {
    await setOption(sessionId, "model", id, `Kimi did not take the model "${id}"`);
    // After the model: which levels there are depends on it.
    if (effort !== undefined) {
      await setOption(sessionId, "thinking", effort, `Kimi did not take the effort "${effort}" for "${id}"`);
    }
  };
  const close = (sessionId: string) => ask("session/close", { sessionId }, "Kimi did not let go of the session");
  return { ask, set, close };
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

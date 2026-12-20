/**
 * What a 2.x launch lays over the user's `cli.json`, the TUI's own settings:
 * ONE `OPENCODE_CLI_CONFIG_CONTENT`, put together from its settings here,
 * since OpenCode reads it once.
 *
 * An env DEFAULT: a whole inline config set by the user's shell wins.
 */
import type { LaunchInput, OpencodeLaunch } from "./launch";

/** Some of the settings; each names keys of its own. */
export type CliSettings = (input: LaunchInput) => Promise<Record<string, unknown>>;

export const cliConfig = (...settings: CliSettings[]): OpencodeLaunch => ({
  async prepare(input, draft) {
    const config: Record<string, unknown> = {};
    for (const read of settings) Object.assign(config, await read(input));
    draft.envDefaults.push(["OPENCODE_CLI_CONFIG_CONTENT", JSON.stringify(config)]);
  },
});

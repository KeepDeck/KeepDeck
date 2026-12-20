/**
 * KeepDeck's screen plugin (resources/keepdeck-plugin/tui.js), named in the
 * TUI's own settings, so OpenCode Native runs it without asking.
 *
 * Native asks before it runs the TUI part of a plugin the server reports,
 * unless the USER's configuration names it, and what OPENCODE_CONFIG_CONTENT
 * names does not count (packages/cli-rs/crates/plugin/src/loader/mod.rs,
 * `vouched`, at cli-rs-v0.1.0-preview.6). An answer holds for one build of
 * the plugin's files, so KeepDeck's updates would ask again. The settings
 * laid over `cli.json` do count. The TypeScript client asks nothing.
 *
 * A list laid over `cli.json` REPLACES the file's own, so it carries the
 * user's plugins too, as they stand at launch. Limits:
 * - `plugin add` and `plugin remove` run inside the pane edit the laid-over
 *   list, so they can write KeepDeck's entry into the user's `cli.json`. It
 *   does nothing outside a pane, and is not repeated here.
 * - A first launch that makes `cli.json` from 1.x's `tui.json` runs without
 *   the TUI plugins named there. The next one has them.
 */
import { errorMessage, isJsonRecord, type PluginEnv, type PluginFs, type PluginLogger } from "@keepdeck/plugin-api";
import { parse, type ParseError } from "jsonc-parser";
import type { CliSettings } from "./cliConfig";

export interface ScreenPluginPorts {
  services: { env: PluginEnv; fs: Pick<PluginFs, "readDir" | "readFile"> };
  log: Pick<PluginLogger, "warn">;
}

const FILE = "cli.json";

/** OpenCode's global config directory, as it finds it: an empty variable is
 * an unset one. */
async function configDir(env: PluginEnv): Promise<string> {
  const own = await env.get("OPENCODE_CONFIG_DIR");
  if (own) return own;
  return `${(await env.get("XDG_CONFIG_HOME")) || "~/.config"}/opencode`;
}

const isEntry = (entry: unknown): boolean =>
  typeof entry === "string" || (isJsonRecord(entry) && typeof entry.package === "string");

/** The `plugins` of a `cli.json`. None in one OpenCode refuses: it then runs
 * none of them itself. */
function pluginsOf(text: string): unknown[] {
  const errors: ParseError[] = [];
  const config: unknown = parse(text, errors, { allowTrailingComma: true });
  if (errors.length > 0 || !isJsonRecord(config) || !Array.isArray(config.plugins)) return [];
  return config.plugins.every(isEntry) ? config.plugins : [];
}

/** The plugins the user's `cli.json` names; none without the file. Throws
 * when there is one that cannot be read. */
async function userPlugins({ env, fs }: ScreenPluginPorts["services"]): Promise<unknown[]> {
  const dir = await configDir(env);
  // The read's rejection does not say whether the file is there at all.
  const listing = await fs.readDir(dir).catch(() => []);
  if (!listing.some(({ name }) => name === FILE)) return [];
  const { text, truncated } = await fs.readFile(`${dir}/${FILE}`);
  if (text === null || truncated) throw new Error(`${FILE} is not readable as text`);
  return pluginsOf(text);
}

/** `pluginDir` answers null when this bundle does not ship the plugin. */
export const screenPlugin = (ctx: ScreenPluginPorts, pluginDir: () => Promise<string | null>): CliSettings => async () => {
  const dir = await pluginDir();
  if (!dir) return {};
  try {
    const own = await userPlugins(ctx.services);
    return { plugins: [...own.filter((entry) => entry !== dir), dir] };
  } catch (e) {
    // Better that OpenCode asks than that the user's plugins go missing.
    ctx.log.warn(`the user's OpenCode plugins are unknown; OpenCode may ask to approve KeepDeck's: ${errorMessage(e)}`);
    return {};
  }
};

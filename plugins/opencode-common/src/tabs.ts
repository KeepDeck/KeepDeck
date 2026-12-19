import type { PluginSettings, SettingsField } from "@keepdeck/plugin-api";
import type { OpencodeLaunch } from "./launch";

export const SESSION_TABS = {
  kind: "boolean",
  key: "sessionTabs",
  label: "Session tabs",
  description: "Show tabs inside OpenCode 2 panes. Changes apply the next time the client starts.",
  default: false,
} satisfies SettingsField;

// OpenCode merges CLI settings over cli.json separately from the server
// config. Preserve a whole inline config supplied by the user's shell.
export const sessionTabs = (settings: Pick<PluginSettings, "read">): OpencodeLaunch => ({
  async prepare(_input, draft) {
    const values = await settings.read();
    const mode = values[SESSION_TABS.key] === true ? "on" : "off";
    draft.envDefaults.push(["OPENCODE_CLI_CONFIG_CONTENT", JSON.stringify({ tabs: { mode } })]);
  },
});

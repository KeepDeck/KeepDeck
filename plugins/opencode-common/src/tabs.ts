import type { PluginSettings, SettingsField } from "@keepdeck/plugin-api";
import type { CliSettings } from "./cliConfig";

export const SESSION_TABS = {
  kind: "boolean",
  key: "sessionTabs",
  label: "Session tabs",
  description: "Show tabs inside OpenCode 2 panes. Changes apply the next time the client starts.",
  default: false,
} satisfies SettingsField;

export const sessionTabs = (settings: Pick<PluginSettings, "read">): CliSettings => async () => {
  const values = await settings.read();
  return { tabs: { mode: values[SESSION_TABS.key] === true ? "on" : "off" } };
};

// OpenCode merges CLI settings over cli.json separately from the server
// config. Preserve a whole inline config supplied by the user's shell.
export function tabsDefault(values: Record<string, unknown>): [string, string] {
  const mode = values[SESSION_TABS.key] === true ? "on" : "off";
  return ["OPENCODE_CLI_CONFIG_CONTENT", JSON.stringify({ tabs: { mode } })];
}

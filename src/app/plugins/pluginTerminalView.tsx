import { useContext, type ComponentType } from "react";
import { TerminalRetentionContext } from "../runtimeContext";
import type { TerminalViewProps } from "@keepdeck/plugin-api";
import type { SessionId } from "../../ipc/generated/lifecycle/SessionId";
import { TerminalView } from "../../components/terminal/TerminalView";

/**
 * The host's terminal view as `pluginId` is handed it (`ui.TerminalView`):
 * one of that plugin's terminals, as `terminalOf` answers whose session it
 * is, shown where the plugin renders it — and nothing for a terminal that is
 * not the plugin's, or not any more. Made once per activation: a component
 * made anew would remount its hole.
 */
export function pluginTerminalView(
  pluginId: string,
  terminalOf: (pluginId: string, terminal: string, workspace?: string) => SessionId | null,
): ComponentType<TerminalViewProps> {
  function PluginTerminalView({ terminal, input, autoFocus, cwd }: TerminalViewProps) {
    const owner = useContext(TerminalRetentionContext);
    const session = owner ? terminalOf(pluginId, terminal, owner.workspace) : terminalOf(pluginId, terminal);
    if (session === null) return null;
    return <TerminalView key={session} session={session} input={input} autoFocus={autoFocus} cwd={cwd} />;
  }
  return PluginTerminalView;
}

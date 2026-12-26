import "./styles.css";
import type { KeepDeckPlugin } from "@keepdeck/plugin-api";
import { createShellManager } from "./manager";
import { TerminalTab } from "./TerminalTab";

let dispose: (() => void) | undefined;

const plugin: KeepDeckPlugin = {
  activate(ctx) {
    const { sessions } = ctx.services;
    const { TerminalView } = ctx.ui;
    if (!sessions.spawnTerminal || !TerminalView) throw new Error("Terminal needs the host's terminal view");
    const manager = createShellManager(sessions.spawnTerminal.bind(sessions), ctx.log);
    dispose = manager.dispose;
    ctx.events.onWorkspaceClosed(({ workspace }) => manager.closeWorkspace(workspace));
    ctx.ui.registerDockTab({
      id: "terminal",
      label: "Terminal",
      Component: (props) => (
        <TerminalTab key={props.workspace.instance} {...props} manager={manager} TerminalView={TerminalView} />
      ),
    });
  },
  deactivate() {
    dispose?.();
    dispose = undefined;
  },
};

export default plugin;

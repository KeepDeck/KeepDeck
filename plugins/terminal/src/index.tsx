import "./styles.css";
import type { KeepDeckPlugin } from "@keepdeck/plugin-api";
import { createShellManager } from "./manager";
import { createTerminalView } from "./TerminalTab";

let dispose: (() => void) | undefined;

const plugin: KeepDeckPlugin = {
  activate(ctx) {
    const { sessions } = ctx.services;
    const { TerminalView } = ctx.ui;
    if (!sessions.spawnTerminal || !TerminalView) throw new Error("Terminal needs the host's terminal view");
    const manager = createShellManager(sessions.spawnTerminal.bind(sessions), ctx.log);
    dispose = manager.dispose;
    ctx.events.onWorkspaceClosed(({ workspace }) => manager.closeWorkspace(workspace));
    ctx.ui.registerView({
      id: "terminal",
      label: "Terminal",
      create: (initial) => createTerminalView(initial, manager, TerminalView),
    });
  },
  deactivate() {
    dispose?.();
    dispose = undefined;
  },
};

export default plugin;

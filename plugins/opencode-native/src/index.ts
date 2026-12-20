import type { KeepDeckPlugin } from "@keepdeck/plugin-api";
import { registerOpencode } from "@keepdeck-plugins/opencode-common";

// Keep activation independent. A manifest that requires both binaries
// would disable both clients on a machine that has only one.
const plugin: KeepDeckPlugin = {
  activate(ctx) {
    registerOpencode(ctx, {
      client: "opencode-native",
      label: "OpenCode Native (Preview)",
      async prepareLocal(input, output) {
        // Only OPENCODE_* variables reach the TUI JS host. Give it a
        // screen directory. Only a connected PTY also gets a bridge alias.
        const root = await ctx.workspaces.dir(input.workspace);
        const dir = `${root}/screen-${encodeURIComponent(input.paneId)}`;
        output.env.push(["OPENCODE_KEEPDECK_SCREEN_DIR", dir]);
      },
    });
  },
};

export default plugin;

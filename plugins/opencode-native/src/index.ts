import type { KeepDeckPlugin } from "@keepdeck/plugin-api";
import { registerOpencode } from "@keepdeck-plugins/opencode-common";

// Keep activation independent. A manifest that requires both binaries
// would disable both clients on a machine that has only one.
const plugin: KeepDeckPlugin = {
  activate(ctx) {
    let hinted = false;
    registerOpencode(ctx, {
      client: "opencode-native",
      label: "OpenCode Native (Preview)",
      async prepareLocal(input, output) {
        // Only OPENCODE_* variables reach the TUI JS host. Give it a
        // directory shared with the server, never the bridge token.
        const root = await ctx.workspaces.dir(input.workspace);
        const dir = `${root}/screen-${encodeURIComponent(input.paneId)}`;
        output.env.push(["OPENCODE_KEEPDECK_SCREEN_DIR", dir]);
        if (hinted) return;
        hinted = true;
        ctx.notify({
          title: "OpenCode Native (Preview)",
          body: "If OpenCode asks for approval, open /plugins and approve KeepDeck to follow the active chat and receive team mail.",
          tag: "native-plugin-approval",
          workspace: input.workspace,
        });
      },
    });
  },
};

export default plugin;

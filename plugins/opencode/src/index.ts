import type { KeepDeckPlugin } from "@keepdeck/plugin-api";
import { registerOpencode } from "@keepdeck-plugins/opencode-common";

const plugin: KeepDeckPlugin = {
  activate: (ctx) => registerOpencode(ctx),
};

export default plugin;

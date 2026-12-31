import type { KeepDeckPlugin } from "@keepdeck/plugin-api";
import { gitView } from "./client/view";

const plugin: KeepDeckPlugin = {
  activate(ctx) {
    const git = ctx.services.gitOperations;
    if (!git) throw new Error("The built-in Git view requires the Git operations service.");
    ctx.ui.registerView(gitView(git, ctx.services.clipboard, ctx.storage));
  },
};

export default plugin;

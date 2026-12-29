import { fileURLToPath } from "node:url";
import { build } from "esbuild";
import { toolKey } from "../plugins/opencode-common/resources/keepdeck-plugin/deck-tools.js";
import { isBuiltinTool } from "../plugins/opencode-common/resources/keepdeck-plugin/builtin-tools.js";
import { isLibraryTool } from "../plugins/opencode-common/resources/keepdeck-plugin/library-tools.js";
import { isEntryPoint } from "./lib/entry.mjs";

/** OpenCode omits deck tools whose key routes to its own library.
 * @param {Iterable<string>} names */
export function checkLibraryCollisions(names) {
  for (const name of names) {
    if (isLibraryTool(toolKey(name)) || isBuiltinTool(toolKey(name))) throw new Error(`MCP name "${name}" is reserved by OpenCode`);
  }
}

/** Load the same declarations as the app without starting its runtime.
 * Registration constructs closures. No command handler runs in the build. */
export async function checkBuiltinTools() {
  const { outputFiles } = await build({
    stdin: {
      resolveDir: fileURLToPath(new URL("../src/app/", import.meta.url)),
      contents: `
        export * as systemCommands from "./systemCommands";
        export { createCommandRegistry } from "./commands/registry";
        export { builtinTools } from "./mcp/builtinTools";
        export { checkToolNames } from "./mcp/builtinToolCatalog";
      `,
    },
    platform: "browser",
    format: "esm",
    bundle: true,
    write: false,
    // The handlers reference IPC. Registration must work without the bridge.
    plugins: [{
      name: "no-tauri",
      setup({ onResolve, onLoad }) {
        onResolve({ filter: /^@tauri-apps\// }, ({ path }) => ({ path, namespace: "no-tauri" }));
        onLoad({ filter: /.*/, namespace: "no-tauri" }, () => ({ contents: "module.exports = {}" }));
      },
    }],
  });
  const url = "data:text/javascript;base64," + Buffer.from(outputFiles[0].contents).toString("base64");
  const { systemCommands, createCommandRegistry, builtinTools, checkToolNames } = await import(url);
  const registry = createCommandRegistry();
  for (const [name, register] of Object.entries(systemCommands)) {
    const before = registry.list().length;
    register(registry, {});
    if (registry.list().length <= before) throw new Error(`${name} registered no system commands`);
  }
  /** @type {{ id: string }[]} */
  const system = registry.list();
  const names = checkToolNames([...system, ...builtinTools].map(({ id }) => id));
  checkLibraryCollisions(names);
  return system.map(({ id }) => id);
}

if (isEntryPoint(import.meta.url)) {
  try {
    await checkBuiltinTools();
  } catch (error) {
    console.error("MCP tool check failed", error instanceof Error ? error.message : error);
    process.exitCode = 1;
  }
}

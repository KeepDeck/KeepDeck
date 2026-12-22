// Loaded into each test process before anything else (`--import`): an import
// of happy-dom gets its one-file copy, whoever imports it — vitest for the
// test's DOM, or a test for the package itself. They must get the same one:
// a window of the one copy is no instance of the other's class.
import { registerHooks } from "node:module";
import { COPY_URL, ENTRY_URL } from "./copy.mjs";

registerHooks({
  resolve(specifier, context, next) {
    const found = next(specifier, context);
    return found.url === ENTRY_URL ? { ...found, url: COPY_URL, format: "module" } : found;
  },
});

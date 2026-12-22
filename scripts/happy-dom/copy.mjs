// happy-dom is some 600 files, and every test file with a DOM loads it anew,
// in a process of its own: most of what its DOM cost was reading them. The
// tests load a copy of it in one file instead: build.mjs writes it once,
// hook.mjs answers for happy-dom with it.
import { createRequire } from "node:module";
import { fileURLToPath, pathToFileURL } from "node:url";

const require = createRequire(import.meta.url);

/** happy-dom's own entry, as an import of it resolves. */
export const ENTRY = require.resolve("happy-dom");
export const ENTRY_URL = pathToFileURL(ENTRY).href;

/** The copy, one per version of happy-dom. A change to how build.mjs makes it
 *  shows only once this file is deleted. */
export const COPY_URL = new URL(
  `../../node_modules/.cache/happy-dom-${require("happy-dom/package.json").version}.mjs`,
  import.meta.url,
).href;
export const COPY = fileURLToPath(COPY_URL);

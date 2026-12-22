// happy-dom is some 600 files, and every test file with a DOM loads it anew,
// in a process of its own: most of what its DOM cost was reading them. The
// tests load a copy of it in one file instead: build.mjs writes it once,
// hook.mjs answers for happy-dom with it.
import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { fileURLToPath, pathToFileURL } from "node:url";

const require = createRequire(import.meta.url);

/** happy-dom's own entry, as an import of it resolves. */
export const ENTRY = require.resolve("happy-dom");
export const ENTRY_URL = pathToFileURL(ENTRY).href;

/** What the copy is made of: the installed versions, happy-dom's own and those
 *  of the packages it brings in, and how build.mjs puts them together. */
const made = createHash("sha256");
for (const file of ["../../pnpm-lock.yaml", "./build.mjs"]) made.update(readFileSync(new URL(file, import.meta.url)));

/** The copy, named by what it is made of: a change to either makes a new one. */
export const COPY_URL = new URL(
  `../../node_modules/.cache/happy-dom-${made.digest("hex").slice(0, 12)}.mjs`,
  import.meta.url,
).href;
export const COPY = fileURLToPath(COPY_URL);

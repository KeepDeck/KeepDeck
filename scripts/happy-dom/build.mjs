// Vitest's global setup: the one-file copy of happy-dom, made when missing.
import { existsSync, renameSync } from "node:fs";
import { COPY, ENTRY } from "./copy.mjs";

export default async function setup() {
  if (existsSync(COPY)) return;
  const { build } = await import("esbuild");
  // Written aside and renamed: two runs may start at once, and neither may
  // load half a file.
  const aside = `${COPY}.${process.pid}`;
  await build({
    entryPoints: [ENTRY],
    outfile: aside,
    bundle: true,
    platform: "node",
    format: "esm",
    // A class two modules both declare is renamed in one file: its `name`,
    // which a test's output shows, is not.
    keepNames: true,
    // happy-dom's CommonJS dependencies ask for Node's modules by `require`.
    banner: {
      js: 'import { createRequire as requireOf } from "node:module"; const require = requireOf(import.meta.url);',
    },
    logLevel: "error",
  });
  renameSync(aside, COPY);
}

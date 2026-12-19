// One editable copy of every reporter a spawned CLI runs — the shell hooks,
// and the JS wire the in-process reporters (opencode's plugins, claude's Mod)
// share.
//
// The reporters are shipped INSIDE each plugin (`ctx.resources.path` resolves
// them under `plugins/<id>/resources/`, and kimi's companion directory is
// copied wholesale onto the user's machine), so the same script has to exist
// as a real file in several places. Nothing about that requires it to be
// AUTHORED several times: the canonical text lives once under
// resources/reporters/ and this script writes the copies.
//
// Why copies rather than a symlink or a runtime `.`-include: the resource
// resolver canonicalizes, dev reads the source tree while a bundle reads
// Resources/, and kimi's companion is copied as a directory by a third path —
// three different packaging semantics that all keep working if, and only if,
// every destination is an ordinary file. So the duplication moves from the
// author to the build, where a test can hold it.
//
// `node scripts/sync-reporters.mjs` rewrites the copies; `--check` reports
// stale ones without touching disk (what reporterScripts.test.mjs runs).

import { readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { isEntryPoint } from "./lib/entry.mjs";

const ROOT = join(dirname(fileURLToPath(import.meta.url)), "..");
export const CANONICAL_DIR = join(ROOT, "resources", "reporters");

/** Canonical script -> every plugin resource directory that ships it. */
export const REPORTERS = [
  {
    name: "kd-session-hook.sh",
    destinations: [
      "plugins/claude/resources",
      "plugins/codex/resources",
      "plugins/kimi/resources/keepdeck-session-reporter",
    ],
  },
  {
    name: "kd-status-hook.sh",
    destinations: [
      "plugins/claude/resources",
      "plugins/codex/resources",
      "plugins/kimi/resources/keepdeck-session-reporter",
    ],
  },
  {
    name: "kd-usage-statusline.sh",
    destinations: ["plugins/claude/resources"],
  },
  {
    name: "keepdeck-wire.js",
    destinations: [
      "plugins/opencode-common/resources/keepdeck-plugin",
      "plugins/claude/resources/keepdeck-mod/hooks",
    ],
  },
];

/** The banner a copy carries and the canonical file does not — it is the only
 * difference between them, and it is what a reader who opens the wrong file
 * needs to see first. Sits under the shebang, which must stay line 1.
 * @param {string} name
 * @param {string} comment the comment leader of the reporter's language */
function banner(name, comment) {
  return [
    `${comment} GENERATED from resources/reporters/${name} — do not edit this copy.`,
    `${comment} Edit the canonical file and run \`node scripts/sync-reporters.mjs\`;`,
    `${comment} scripts/reporterScripts.test.mjs fails while a copy is stale.`,
  ].join("\n");
}

/**
 * `# @include lib/<file>` — the one way these scripts share anything.
 *
 * They cannot `.`-source a sibling at runtime: each ships into a different
 * plugin, and kimi's companion is copied onto the user's machine as a
 * directory, so a shared file would have to exist in three places anyway.
 * Expanding at generation time keeps ONE authored copy of a block three
 * reporters need — how a process names itself — without teaching the shipped
 * scripts a dependency they cannot resolve.
 *
 * @param {string} text
 * @param {string} name
 */
function expandIncludes(text, name) {
  return text.replace(/^# @include (\S+)[ \t]*$/gm, (_line, target) => {
    if (target.includes("..")) {
      throw new Error(`${name}: refusing to include outside the reporters dir`);
    }
    return readFileSync(join(CANONICAL_DIR, target), "utf8").trimEnd();
  });
}

/** Exactly what each destination must contain.
 * @param {string} name */
export function rendered(name) {
  const source = readFileSync(join(CANONICAL_DIR, name), "utf8");
  // A module has no interpreter line to protect and shares nothing by
  // include: it is copied whole, under its banner.
  if (name.endsWith(".js")) return `${banner(name, "//")}\n${source}`;
  const newline = source.indexOf("\n");
  if (!source.startsWith("#!") || newline === -1) {
    throw new Error(`${name}: a reporter must open with a shebang line`);
  }
  const body = expandIncludes(source.slice(newline + 1), name);
  return `${source.slice(0, newline)}\n${banner(name, "#")}\n${body}`;
}

/** Destinations whose contents differ from `rendered`, as repo-relative paths. */
export function stale() {
  const out = [];
  for (const { name, destinations } of REPORTERS) {
    const want = rendered(name);
    for (const destination of destinations) {
      const path = join(destination, name);
      let have = null;
      try {
        have = readFileSync(join(ROOT, path), "utf8");
      } catch {
        // Missing counts as stale; the writer creates it.
      }
      if (have !== want) out.push(path);
    }
  }
  return out;
}

function write() {
  for (const { name, destinations } of REPORTERS) {
    const want = rendered(name);
    for (const destination of destinations) {
      writeFileSync(join(ROOT, destination, name), want);
    }
  }
}

if (isEntryPoint(import.meta.url)) {
  const outdated = stale();
  if (process.argv.includes("--check")) {
    if (outdated.length > 0) {
      console.error(`stale reporter copies:\n${outdated.map((p) => `  ${p}`).join("\n")}`);
      process.exit(1);
    }
    console.log("reporter copies are in sync");
  } else {
    write();
    console.log(
      outdated.length > 0
        ? `synced ${outdated.length} reporter cop${outdated.length === 1 ? "y" : "ies"}`
        : "reporter copies were already in sync",
    );
  }
}

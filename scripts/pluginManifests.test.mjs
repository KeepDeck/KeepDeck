import { existsSync, readdirSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";
import { findPluginDirs } from "./lib/plugin-dirs.mjs";
import {
  API_VERSION,
  MIN_COMPATIBLE_API_VERSION,
  parseVersion,
  satisfiesApiFloor,
} from "../packages/plugin-api/src/manifest/version.ts";

/**
 * The API floor of every BUILT-IN plugin, checked against the host that
 * ships with it. `satisfiesApiFloor` is unit-tested against synthetic
 * numbers; nothing was reading the real manifests, so a floor raised past
 * the host's own revision — or an `API_VERSION` bumped while a manifest
 * already sat above it — would pass CI and only surface at runtime, where
 * the plugin is dropped with a host-log warning and the pane silently
 * loses whatever it contributed.
 */
/** Anchored to the repo, not to the process — a CWD-relative read would
 * quietly find nothing from anywhere but the root and pass every assertion
 * below on an empty list. */
const PLUGINS = join(dirname(fileURLToPath(import.meta.url)), "..", "plugins");

const MANIFESTS = findPluginDirs(PLUGINS).map((dir) => join(dir, "manifest.json"));

// Shared plugin code ships inside each consumer and counts toward its API floor.
function sharedSources(/** @type {string} */ dir) {
  const { dependencies } = JSON.parse(readFileSync(join(dir, "package.json"), "utf8"));
  return Object.keys(dependencies ?? {})
    .filter((name) => name.startsWith("@keepdeck-plugins/"))
    .map((name) => join(PLUGINS, name.split("/")[1], "src"));
}

/** What a cross-check reads of a plugin: every shipped `.ts`/`.tsx` under
 * its `src/`, as text, tests excluded — a test file mentioning a symbol is
 * not the plugin using it. One walk, because three checks each spelled it.
 * @param {string} manifestPath
 * @returns {string[]} */
function pluginSources(manifestPath) {
  const dir = dirname(manifestPath);
  return [join(dir, "src"), ...sharedSources(dir)]
    .flatMap((src) => readdirSync(src, { withFileTypes: true, recursive: true }))
    .filter((entry) => entry.isFile() && /\.tsx?$/.test(entry.name))
    .filter((entry) => !entry.name.includes(".test."))
    .map((entry) => readFileSync(join(entry.parentPath, entry.name), "utf8"));
}

/** The built-ins that ship today. A ROSTER, not a smoke test: an empty read
 * would make every assertion below vacuous, and a plugin quietly dropped
 * from the bundle is worth failing over. Adding one keeps this passing;
 * removing one should be a deliberate edit here too. */
const BUILT_INS = 10;

describe("built-in plugin manifests", () => {
  it("finds every built-in", () => {
    expect(MANIFESTS.length).toBeGreaterThanOrEqual(BUILT_INS);
  });

  it("shares code through libraries without depending on another built-in plugin", () => {
    for (const path of MANIFESTS) {
      for (const src of sharedSources(dirname(path))) {
        expect(existsSync(join(dirname(src), "manifest.json")), path).toBe(false);
      }
    }
  });

  // A floor inside the window is not by itself high enough for whatever
  // contract a built-in uses. The danger is a surface NEWER than the declared
  // floor (three plugins used the API-37 mail surface while declaring 31, 32
  // and 36): a host of an older revision would load the plugin and hand it a
  // context without the surface. The check after this one holds each surface
  // added above the floor, by symbol.
  it("declares a floor the shipped host can actually execute", () => {
    for (const path of MANIFESTS) {
      const { id, minApiVersion } = JSON.parse(readFileSync(path, "utf8"));
      expect(
        satisfiesApiFloor(minApiVersion),
        `${path} (${id}) declares minApiVersion ${minApiVersion}, outside the host's [${MIN_COMPATIBLE_API_VERSION}, ${API_VERSION}]`,
      ).toBe(true);
    }
  });

  it("declares at least the revision of every surface it uses that is newer than the floor", () => {
    // The surfaces added above the 86 floor that a plugin reaches for by
    // name, with the revision that brought each.
    const SURFACES = [
      { symbol: /\b(spawnTerminal|TerminalView)\b/, since: 88 },
      { symbol: /\b(expectedWorkspace|openPluginTerminal)\b|<TerminalView\b[^>]*\bautoFocus\b/, since: 98 },
    ];
    for (const path of MANIFESTS) {
      const { id, minApiVersion } = JSON.parse(readFileSync(path, "utf8"));
      const sources = pluginSources(path);
      for (const { symbol, since } of SURFACES) {
        if (!sources.some((text) => symbol.test(text))) continue;
        expect(
          minApiVersion,
          `${path} (${id}) uses ${symbol} (revision ${since}) but declares minApiVersion ${minApiVersion}`,
        ).toBeGreaterThanOrEqual(since);
      }
    }
  });

  it("declares mail features only where mail is actually implemented, and coherently", () => {
    // Presence means supported and absence means unsupported — that is the
    // whole contract behind the Settings row, and it is only worth anything
    // if the declaration and the code agree. Settings builds its catalog as
    // the UNION over installed plugins, so one agent declaring `mail.mid-turn`
    // is what makes every other agent's row say "Not supported" — a declared
    // feature nobody implements would quietly mislabel three panes.
    //
    // Reaching a RUNNING turn is checked as a pair rather than by symbol: no
    // signature separates the events that carry mail mid-turn from the ones
    // that carry it at a boundary — which of a CLI's events do that is the
    // plugin's own knowledge, and this file has no business learning it.
    // What it can check is the implication, which holds for every CLI: an
    // agent that can be handed mail mid-turn is by construction one that can
    // be handed mail when a turn ends.
    const MAIL_SURFACE = /\b(renderMail|frameTeammateMail)/;
    for (const path of MANIFESTS) {
      const { id, contributes } = JSON.parse(readFileSync(path, "utf8"));
      const rendersMail = pluginSources(path).some((text) => MAIL_SURFACE.test(text));
      for (const agent of contributes?.agents ?? []) {
        const ids = new Set((agent.features ?? []).map((/** @type {{ id: string }} */ feature) => feature.id));
        expect(
          ids.has("mail.turn-end"),
          `${path} (${id}/${agent.id}) ${rendersMail ? "renders mail but does not declare mail.turn-end" : "declares mail.turn-end with no renderer"}`,
        ).toBe(rendersMail);
        if (ids.has("mail.mid-turn")) {
          expect(
            ids.has("mail.turn-end"),
            `${path} (${id}/${agent.id}) declares mail.mid-turn without mail.turn-end`,
          ).toBe(true);
        }
      }
    }
  });

  it("declares settings wherever the source registers a section", () => {
    // `registerSection` throws on a manifest that does not say `settings:
    // true`, and activate() throwing lands the WHOLE plugin `failed` — for a
    // CLI plugin that is the agent gone, not a settings page missing. The
    // same symbol-grep as the mail check: a plugin that starts registering a
    // section fails here until its manifest says so. The converse (declared,
    // never registered) is a harmless dead declaration and is not checked.
    for (const path of MANIFESTS) {
      const { id, contributes } = JSON.parse(readFileSync(path, "utf8"));
      const registers = pluginSources(path).some((text) =>
        /\bsettings\.registerSection\(/.test(text),
      );
      if (!registers) continue;
      expect(
        contributes?.settings,
        `${path} (${id}) registers a settings section but does not declare contributes.settings`,
      ).toBe(true);
    }
  });

  it("carries a parseable own version", () => {
    // The plugin's DISPLAY version, which stays semver — distinct from the
    // integer API floor above.
    //
    // Parseability is ALL this checks. Whether the version was bumped for a
    // change is a question about two commits, which a unit test cannot see;
    // saying otherwise here would be worse than saying nothing, because a
    // reader would stop looking for the check that does not exist. Review is
    // what catches an unbumped plugin.
    for (const path of MANIFESTS) {
      const { id, version } = JSON.parse(readFileSync(path, "utf8"));
      expect(parseVersion(version), `${path} (${id}) version "${version}"`).not.toBeNull();
    }
  });
});

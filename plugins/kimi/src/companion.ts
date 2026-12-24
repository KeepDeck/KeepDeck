import reporterManifest from "../resources/keepdeck-session-reporter/kimi.plugin.json";
import mcpManifest from "../resources/keepdeck/kimi.plugin.json";
import type { KimiCompanionDescriptor } from "./manager";

/**
 * The plugins KeepDeck ships into Kimi Code, and why they are several.
 *
 * The REPORTER says who a session is and how its turns go, and brings it its
 * mail. The MCP plugin gives a pane its MCP servers, KeepDeck's own and the
 * library's, beside a `.kimi-code/mcp.json` of the user's (./mcp.ts). Separate zones, separate
 * manifests, separate versions: a change to one must not be able to break
 * another.
 *
 * The MCP plugin's name is short on purpose: kimi names a plugin's tool
 * `mcp__plugin-<plugin>_<server>__<tool>` and cuts what passes 64 characters,
 * ending it in a hash the model cannot read.
 *
 * To the person configuring Kimi they are still one decision — see
 * `createKimiCompanionFleet`.
 */
const REPORTER_DIRECTORY = "keepdeck-session-reporter";
const MCP_DIRECTORY = "keepdeck";

/** One file whose bytes the pane wire depends on, pinned by digest.
 *
 * The version in kimi.plugin.json is the version KIMI sees; these digests
 * are the version the WIRE sees. History proved the difference real: on
 * 2026-08-26 the reporter scripts switched from dropping envelope files to
 * posting them, kimi.plugin.json kept its 1.6.0, and every installed copy
 * kept speaking the dead protocol while the version check read "current".
 * The listed files are exactly those whose silent drift breaks the wire —
 * what runs in a pane, and the manifest that wires it. */
export interface CompanionScript {
  file: string;
  sha256: string;
}

const REPORTER_SCRIPTS: readonly CompanionScript[] = [
  { file: "kd-session-hook.sh", sha256: "5b21b565c5de9cd0c50dacb8ff6a47bac3ee3744e3303b57aeab6a348ddab159" },
  { file: "kd-status-hook.sh", sha256: "ab720eb796977bdd59a55f68ce3bfe82834cce567bea6312e6f8ed2511f955da" },
  { file: "kimi.plugin.json", sha256: "736e935604920efd766cb45d3ff0a1b2f63ddb56d671f2f335f76564981cd60c" },
];

const MCP_SCRIPTS: readonly CompanionScript[] = [
  { file: "mcp.sh", sha256: "0b23c21c951d3fdcedafbf0521267de93a9d1aaaf72387ac85286c1efa991f03" },
  { file: "kimi.plugin.json", sha256: "6f842616db3cb88390d22ca15c143019755186c5780d1dd40b2cd5095a1846f5" },
];

export const COMPANION_ID = reporterManifest.name;
export const COMPANION_VERSION = reporterManifest.version;
export const COMPANION_RESOURCE_DIRECTORY = REPORTER_DIRECTORY;
export const COMPANION_MANIFEST_RESOURCE =
  `${REPORTER_DIRECTORY}/kimi.plugin.json` as const;

/**
 * What "the setup is current" is reported as, once every companion sits at
 * its own expected version.
 *
 * The companions version independently, so no single manifest version can
 * stand for the setup. This marker does, and the controller only ever
 * compares against it — it is a sentinel, never something to show a person.
 */
export const SETUP_VERSION = COMPANION_VERSION;

export const COMPANION_DESCRIPTOR = {
  id: COMPANION_ID,
  version: COMPANION_VERSION,
  displayName: reporterManifest.interface.displayName,
  resourceDirectoryName: REPORTER_DIRECTORY,
  scripts: REPORTER_SCRIPTS,
} satisfies KimiCompanionDescriptor;

export const MCP_DESCRIPTOR = {
  id: mcpManifest.name,
  version: mcpManifest.version,
  displayName: mcpManifest.interface.displayName,
  resourceDirectoryName: MCP_DIRECTORY,
  scripts: MCP_SCRIPTS,
} satisfies KimiCompanionDescriptor;

/** Every companion, in install order. The reporter first: it is the one that
 * makes a pane resumable at all, so a setup interrupted halfway leaves the
 * more valuable half in place. */
export const COMPANION_DESCRIPTORS: readonly KimiCompanionDescriptor[] = [
  COMPANION_DESCRIPTOR,
  MCP_DESCRIPTOR,
];

/** Companions an earlier KeepDeck installed and this one no longer ships: the
 * setup takes them out of kimi. `keepdeck-teams` had a skill tell every
 * starting session to read its mail, from when kimi dropped what a
 * SessionStart hook answers; the reporter brings that mail itself now. */
export const RETIRED_DESCRIPTORS: readonly KimiCompanionDescriptor[] = [
  {
    id: "keepdeck-teams",
    version: "1.0.0",
    displayName: "KeepDeck Teams",
    resourceDirectoryName: "keepdeck-teams",
    scripts: [],
  },
];

/** PluginResources resolves files, while Kimi installs a directory. Derive
 * the containing folder without importing Node path utilities into the web
 * plugin bundle; both native separators are accepted. */
export function parentDirectory(path: string): string | null {
  const separator = Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\"));
  return separator > 0 ? path.slice(0, separator) : null;
}

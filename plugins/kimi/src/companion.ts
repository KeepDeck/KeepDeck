import reporterManifest from "../resources/keepdeck-session-reporter/kimi.plugin.json";
import teamsManifest from "../resources/keepdeck-teams/kimi.plugin.json";
import mcpManifest from "../resources/keepdeck/kimi.plugin.json";
import type { KimiCompanionDescriptor } from "./manager";

/**
 * The plugins KeepDeck ships into Kimi Code, and why they are several.
 *
 * The REPORTER says who a session is and how its turns go. The TEAMS plugin
 * tells a starting session that KeepDeck may have put it on a team — Kimi
 * discards whatever a SessionStart hook prints, so a plugin session-start
 * skill is the only door there is, and a hook reporter has no business
 * owning one. The MCP plugin gives a pane KeepDeck's own MCP server, beside a
 * `.kimi-code/mcp.json` of the user's (./mcp.ts). Separate zones, separate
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
const TEAMS_DIRECTORY = "keepdeck-teams";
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
  { file: "kd-session-hook.sh", sha256: "a582929f3eaf56510bbffeae4723f8c9607d4f5832676f71b2ae9e3fb26d6a42" },
  { file: "kd-status-hook.sh", sha256: "ab720eb796977bdd59a55f68ce3bfe82834cce567bea6312e6f8ed2511f955da" },
  { file: "kimi.plugin.json", sha256: "0d906c9bc0a3f6e203f11fdeeac2e860c22e9a4ea81850f22ba41d72d6288c24" },
];

const MCP_SCRIPTS: readonly CompanionScript[] = [
  { file: "mcp.sh", sha256: "07fd32c770ffa498589713ab3e81c13d6ec4ae1f61ae0d25c1872a882ae2516a" },
  { file: "kimi.plugin.json", sha256: "82aee83143b45765a84f737b88c8ff2999290d5c952aa201939c8d629cca9289" },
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

export const TEAMS_DESCRIPTOR = {
  id: teamsManifest.name,
  version: teamsManifest.version,
  displayName: teamsManifest.interface.displayName,
  resourceDirectoryName: TEAMS_DIRECTORY,
  // No pane wire: the teams plugin ships a skill, not hooks, and its drift
  // cannot silently break a running pane the way a stale reporter can.
  scripts: [],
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
  TEAMS_DESCRIPTOR,
  MCP_DESCRIPTOR,
];

/** PluginResources resolves files, while Kimi installs a directory. Derive
 * the containing folder without importing Node path utilities into the web
 * plugin bundle; both native separators are accepted. */
export function parentDirectory(path: string): string | null {
  const separator = Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\"));
  return separator > 0 ? path.slice(0, separator) : null;
}

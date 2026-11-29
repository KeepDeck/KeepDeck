/** The static half of a plugin: manifest, capabilities, API floor — what the
 * host reads and validates BEFORE any plugin code runs. */
export {
  CAPABILITY_KINDS,
  type Capability,
  type CredentialDirectory,
  type CredentialSource,
  type EnvDefault,
  type LegacyDownloadMigration,
  type NetDomain,
  type RpcServerDeclaration,
} from "./capabilities.ts";
export {
  declaredAgentBins,
  execCovers,
  probeableAgentBins,
  readManifest,
  type AgentContributionSummary,
  type AgentFeatureDeclaration,
  type AgentFeatureParameter,
  type ContributionSummary,
  type ManifestResult,
  type PluginCategory,
  type PluginManifest,
} from "./manifest.ts";
// What a command id and a `commands` pattern are, and whether a manifest's
// patterns cover an id — the registry, the manifest gate and the host's
// execute gate all read them here.
export { commandsCover, isCommandId, isCommandPattern } from "./commandIds.ts";
// Only the PREDICATE is contract surface (the manifest-name rule plugin
// authors validate against). The `strip` variant is the HOST's sanitizer —
// deliberately not advertised here ("the host sanitizes, the plugin
// doesn't"); host code reaches it via the `unsafe-text` subpath.
export { hasUnsafeText } from "./text.ts";
export {
  API_VERSION,
  GIT_DIFF_ANSWER_API,
  MIN_COMPATIBLE_API_VERSION,
  isApiVersion,
  parseVersion,
  satisfiesApiFloor,
} from "./version.ts";

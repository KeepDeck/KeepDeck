import type { Capability } from "./capabilities.ts";

/** A command id is dot-separated namespace segments: `team.create`,
 * `run.launch`, `keepdeck.voice.listen`. Each segment starts lowercase;
 * camelCase and hyphens are allowed after the first character (plugin ids
 * like `dev.example-preview` become namespaces verbatim). At least two
 * segments — a bare name would collide across contributors, and the first
 * segment IS the owner's namespace (core sets like `agent.*`, a plugin's
 * own id). The registry takes only such ids, and a manifest's `commands`
 * patterns are made of them. */
const SEGMENT = /^[a-z][a-zA-Z0-9-]*$/;

export function isCommandId(id: string): boolean {
  const segments = id.split(".");
  if (segments.length < 2) return false;
  return segments.every((segment) => SEGMENT.test(segment));
}

/** An execute-permission pattern: an exact command id, or a namespace prefix
 * with a trailing wildcard (`agent.*` covers `agent.focus` but also
 * `agent.x.y` — the wildcard spans the rest of the id, matching how consent
 * is granted per-owner, not per-depth). `*` alone is not a valid pattern:
 * all-commands access must be spelled as explicit namespaces so consent can
 * show what it actually covers. */
export function isCommandPattern(pattern: string): boolean {
  if (pattern.endsWith(".*")) return isCommandId(`${pattern.slice(0, -2)}.x`);
  return isCommandId(pattern);
}

function patternCovers(pattern: string, id: string): boolean {
  if (pattern.endsWith(".*")) return id.startsWith(pattern.slice(0, -1));
  return pattern === id;
}

/**
 * Whether `capabilities` let a plugin execute command `id`: one of its
 * `commands` patterns covers it. The one answer to "may this plugin run that
 * command" — the host's gate asks it before every call that is not the
 * plugin's own namespace, and a plugin's own tests can ask it of the
 * manifest it ships.
 */
export function commandsCover(capabilities: readonly Capability[], id: string): boolean {
  return capabilities.some((capability) => capability.kind === "commands" && capability.execute.some((pattern) => patternCovers(pattern, id)));
}

/**
 * Explicit remote targets and direct CLI plans outside the managed path.
 * Local KeepDeck panes use service.connect and the host supplies --remote.
 * A direct CLI must avoid the background daemon to keep its hooks and MCP
 * children in the PTY session. Codex rejects --no-daemon beside --remote.
 */
import type { SpawnPlanInput } from "@keepdeck/plugin-api";
import { releasedSince } from "@keepdeck/plugin-api";

/** The first codex release with `--no-daemon`. */
const NO_DAEMON_SINCE: readonly number[] = [0, 156, 0];

export function processArgs(
  input: Pick<SpawnPlanInput, "target" | "cliVersion">,
): string[] {
  if (input.target?.kind === "nativeServer") return ["--remote", input.target.endpoint];
  return releasedSince(input.cliVersion, NO_DAEMON_SINCE) === true ? ["--no-daemon"] : [];
}

/**
 * The plugin API's own revision: a plain integer, independent of the app's
 * version and of the package's npm semver. It moves by one whenever the
 * contract grows; a plugin's `minApiVersion` is the lowest revision it needs.
 * The host growing STRICTER about what the contract already required does
 * not move it — such a refusal is recorded below instead, so an author
 * meeting it finds out why.
 *
 * Revisions a loadable plugin can target (older ones: this file's history):
 *   99 — Launch hooks receive an optional pane role. A plan or shared
 *        client can report where it installed those instructions.
 *        `releasedSince` checks CLI support for a versioned flag.
 *        Mail renderers can opt into role delivery on verified hooks
 *        even when the answer carries no mail.
 *        `sealTag` keeps a text from ending the KeepDeck frame it sits in.
 *   98 — sessions.spawnTerminal accepts an optional expectedWorkspace
 *        to guard a launch after asynchronous preparation. openPluginTerminal
 *        handles early exits and late handles. TerminalView.autoFocus lets a
 *        dock view receive input without taking focus on mount.
 *   97 — `TailWatch.name`: a context record of its own beside the others.
 *        `UsageCall.tally.running`, `started` and `latest`: how long the
 *        processes of a running total ran, when the last one started, and the
 *        latest the total can have been written. Additive.
 *   96 — `CarriedRecord.next`: the context record after a call that states no
 *        time of its own. `UsageCall.tally.until`: up to when a call dated
 *        after a running total may be in it. Additive.
 *   95 — `AgentUsage.proof`: how the host reads all of one session's running
 *        totals and process starts out of the agent's own files. Built-ins
 *        only. Additive.
 *   94 — Local built-in fork preparation can observe cancellation and
 *        register a rollback scoped to an unbound launch attempt.
 *   93 — Per-pane clientConfig for built-in native service adapters.
 *   92 — MCP entries can opt into shareConnection. The host identifies
 *        managed stdio references with libraryToolServer so built-ins can
 *        route library tools through the terminal's authenticated socket.
 *   91 — Built-ins declaring service.connect require an authenticated local
 *        service. service.validate can reject before launch preparation.
 *        LaunchAdapter.fork receives the staged output and a handoff ID
 *        can link the operation's lease to its terminal. Built-in RPC
 *        requests and byte-stream utilities can use the same service.
 *   90 — Built-in service.connect can attach an authenticated PTY to a
 *        managed local service after spawn, resume or fork planning.
 *   89 — AgentStatus.program opts a built-in agent into OSC 7501 lifecycle
 *        reports from the pane's terminal. Additive.
 *   88 — `sessions.spawnTerminal` and `ui.TerminalView`: a built-in plugin's
 *        terminal, kept and drawn by the host (`PluginTerminalHandle`,
 *        `TerminalViewProps`). Additive; absent in an iframe.
 *   87 — `UsageWindow.startsAt` (where a window's current period began, for a
 *        period that is not a fixed length back from its reset), the
 *        contract's `windowBounds`, `utcMonthBefore`, `PERIOD_MINUTES`, and
 *        `allowanceWindow`'s `startsAt`, `toHundredths`; a `partial` account
 *        report (`reportedLimits`' option) that leaves the windows it does
 *        not name standing, each with its `readAt`; `UsageWindow.parts`,
 *        where a window's use went; an account's `extraUsage`, money it can
 *        spend beyond its plan (`reportedLimits`' option); `UsageWindow.meter`,
 *        the provider's stable name for a window's limit; `UsageWindow.readBy`,
 *        the latest moment a window can have been read. Additive.
 *   86 — the floor (BREAKING, user decision 2026-11-29): a plugin is built
 *        against this contract or is not loaded; the host keeps no shim.
 *
 * Stricter without a revision: a contributed action's `title` must be
 * non-empty and is trimmed to a label's length, and one id holds one live
 * registration — refusals at registration, naming the contribution.
 * The team.create and team.add commands now require an explicit agentType
 * for each new member. Their argument specs are available from the registry.
 */
export const API_VERSION = 99;

/** Oldest contract the current host can execute. Raise only for a breaking change. */
export const MIN_COMPATIBLE_API_VERSION = 86;

/**
 * Whether a manifest's floor falls inside the host's compatibility window.
 * Fails CLOSED — any non-integer (a malformed manifest, a stray `0.0.x` string
 * that slipped the reader) yields `false`, so it can never pass the gate. The
 * floor is taken as `unknown` because that is what it is checked for: whatever
 * the manifest's JSON held, whatever its declared type claims.
 */
export function satisfiesApiFloor(
  minApiVersion: unknown,
  apiVersion: number = API_VERSION,
  minCompatibleVersion: number = MIN_COMPATIBLE_API_VERSION,
): boolean {
  if (
    !isApiVersion(minApiVersion) ||
    !isApiVersion(apiVersion) ||
    !isApiVersion(minCompatibleVersion)
  ) {
    return false;
  }
  return minApiVersion >= minCompatibleVersion && minApiVersion <= apiVersion;
}

/** A valid API revision: a non-negative integer. */
export function isApiVersion(value: unknown): value is number {
  return typeof value === "number" && Number.isInteger(value) && value >= 0;
}

/** `major.minor.patch`, all numeric — the plugin's OWN version (display and
 * update bookkeeping), which stays semver; anything else is not a version. Not
 * used for the API floor (that's an integer, see `API_VERSION`). */
export function parseVersion(text: string): [number, number, number] | null {
  const m = /^(\d+)\.(\d+)\.(\d+)$/.exec(text);
  if (!m) return null;
  return [Number(m[1]), Number(m[2]), Number(m[3])];
}

/**
 * The plugin API's own revision: a plain integer, independent of the app's
 * version and of the package's npm semver. It moves by one whenever the
 * contract grows; a plugin's `minApiVersion` is the lowest revision it needs.
 * The host growing STRICTER about what the contract already required does
 * not move it — such a refusal is recorded below instead, so an author
 * meeting it finds out why.
 *
 * Revision history:
 *   114 — Breaking change. What the contract called a workspace is a project.
 *        The host rejects earlier revisions before loading, and the external
 *        wire moves to 114 with it. `ctx.workspaces` is `ctx.projects`,
 *        `storage.workspace()` is `storage.project()`, `onWorkspaceClosed` is
 *        `onProjectClosed` and `expectedWorkspace` is `expectedProject`.
 *        `WorkspaceRef` and `WorkspaceSnapshot` are `ProjectRef` and
 *        `ProjectSnapshot`, and a `workspace` field that held one is
 *        `project`. `GitProjectWorktree.workspace` is `projectFolder`. The
 *        `workspace` scope of `fs` and `git` is `project`. The `workspace.*`
 *        commands are `project.*`, their `workspace` argument is `project`
 *        and they answer with `projectId`.
 *   113 — Built-in views that run the user's shell or read project files
 *         receive the project's `places`, and `sessions.spawnTerminal` takes
 *         one as `place`. Built-in `fs` with the workspace scope reads each
 *         of the project's folders. The Git view receives the folders as
 *         `places`, and `gitOperations.folder` opens the one chosen.
 *   112 — A workspace snapshot has `cwd` only while the project has exactly
 *         one folder. The `workspace.list` command always returns `folders`
 *         with no project `cwd`. Pass `worktrees` with a project id or name
 *         to include its unambiguous linked worktree paths. `team.create`
 *         requires an absolute `directory`, even for one folder. It rejects
 *         `"root"` and never creates a worktree automatically.
 *   111 — Built-in Git can open a registered working tree in the current
 *         project and read the project catalog from a directory without Git.
 *         It lists registered working trees and observes changes to
 *         their project folder bindings.
 *   110 — Pane snapshots may include the member’s team role. Git can notify
 *        exact recipients about a published round, check or retry delivery,
 *        and include an optional private message when publishing or notifying.
 *        It can open the recorded comparison of a published current round,
 *        read its files and decide on its threads.
 *        Git can walk the first-parent history of a selected branch.
 *   109 — Built-in Git can use a branch comparison for review actions that
 *        require no file, including replies when the current diff is empty.
 *   108 — Status decoders may checkpoint observed reports at receipt and
 *        retract a verified program record when its replacement is confirmed.
 *        They can dismiss a cached terminal root and observe the loss of
 *        terminal reporting while a process is still live.
 *   107 — Visible dock views receive the open stage team, or null at the
 *        team cards, independently of the selected pane. The built-in Git
 *        plugin can read local sync options and start a single verified
 *        fetch, pull or push from its matching button. It can also read the
 *        checkout's recorded creation point, count branch divergence
 *        independently and search base..head.
 *   106 — A built-in agent says what its conversations run on in a part of its
 *        own, `model`. `runsOn` of a usage normalizer is removed. A listed
 *        model can say in `description` what it is for.
 *   105 — An agent can list its models (`models.list`), and say in an effort's
 *        `description` what that level does. Launch hooks receive an
 *        optional modelChoice. A plan or shared client reports in modelDelivery
 *        that it carries the choice. `launchPlans` takes a `start` that makes
 *        the conversation on it first. A usage normalizer can say in `runsOn`
 *        what a conversation runs on, and its next resume or fork gets that
 *        as `lastModel`. `services.exec.read` runs a declared command without a
 *        terminal and returns its stdout. The `team.add` and `team.create`
 *        commands take a model and an effort, optional for a plugin, and
 *        `agent.models` lists what an agent offers.
 *   104 — Git reports worktreePathUnresolved and worktreeArchived,
 *        distinguishes blocked replay steps and supports acknowledging an
 *        interrupted interactive rebase after external recovery. Empty picks
 *        and reverts remain distinguishable after reopening a checkout.
 *   103 — Request individual PDF pages in a file preview.
 *   102 — Built-ins with fs can render a versioned workspace file through
 *        the host's revocable preview service.
 *   101 — The built-in Git plugin can discover and inspect its selected
 *        checkout through the optional gitOperations service.
 *   100 — Views have per-workspace instances, visibility updates and explicit
 *        cleanup. Notifications use viewId. External bridges negotiate the
 *        revision before activation. Earlier revisions are incompatible.
 *   99 — Launch hooks receive an optional pane role. A plan or shared
 *        client can report where it installed those instructions.
 *        `releasedSince` checks CLI support for a versioned flag.
 *        Mail renderers can opt into role delivery on verified hooks
 *        even when the answer carries no mail.
 *        `sealTag` keeps a text from ending the KeepDeck frame it sits in.
 *   98 — Breaking change. The host rejects earlier revisions before loading.
 *        Replace carriedUsageRecord(payload) with carriedRecord(payload)?.record ?? null.
 *        Use isQuestionState for narrowing. Removed windowBounds (the host
 *        places windows), questionStateOf, collectTokenCounts and its
 *        TokenCounts type. Report call usage with CallTokens.
 *        Import watchMatches and watchProject from @keepdeck/plugin-api/testing.
 *        Removed tailPass, TailPass and SessionTailDialect.ignores.
 *        AgentHistory requires listing() and transcriptPage(). They replace
 *        list() and transcript() so partial reads can report missing data.
 *        sessions.spawnTerminal accepts an optional expectedWorkspace
 *        to guard a launch after asynchronous preparation. openPluginTerminal
 *        handles early exits and late handles. TerminalView.autoFocus lets a
 *        dock view receive input without taking focus on mount.
 *
 * Stricter without a revision: a contributed action's `title` must be
 * non-empty and is trimmed to a label's length, and one id holds one live
 * registration — refusals at registration, naming the contribution.
 * The team.create and team.add commands now require an explicit agentType
 * for each new member. Their argument specs are available from the registry.
 * agent.close, agent.stop, agent.restart, agent.suspend, agent.resume and
 * pane.write now require `agent`, a pane id: a title or the selected pane no
 * longer stands in for it.
 */
export const API_VERSION = 114;

/** Oldest contract the current host can execute. Raise only for a breaking change. */
export const MIN_COMPATIBLE_API_VERSION = 114;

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

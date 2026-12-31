// @ts-check
/**
 * KeepDeck's plugin on opencode 2.x — the `setup(context)` half of index.js.
 *
 * opencode 2.x hands a plugin domains instead of a client and a hook map
 * (packages/plugin/src/promise/plugin.ts at v2.1.2): `event.subscribe()` for
 * the bus, `session` for asking and writing, `session.hook` / `tool.hook` for
 * the moments a message can ride along, `tool` for the tools it offers. This
 * file is the adapter between those and the components: the reporter and the
 * courier (session-reporter-v2.js, mail-courier-v2.js), which share with 1.x
 * the pane's session, the wire, the mail ask and the doorbell, and the deck's
 * tools (deck-tools.js), which only 2.x has.
 *
 * With --standalone the TUI spawns a private server and the reporter
 * follows its parent's screen. With a managed shared service each TUI
 * hosts its own reporter, courier and authenticated deck client. The
 * service only implements the tool and mail hooks for those clients.
 */
import { mkdirSync, realpathSync } from "node:fs";
import { startComponents } from "./components.js";
import { isDeckToolsContext, startDeckTools } from "./deck-tools.js";
import { channelPath } from "./shared-channel.js";
import { servePanels } from "./shared-server.js";
import { nativeScreenDir } from "./foreground.js";
import { follower } from "./follower.js";
import { isRecord } from "./guards.js";
import { readBridge } from "./keepdeck-bridge.js";
import { startCourierV2 } from "./mail-courier-v2.js";
import { paneSession } from "./pane-session.js";
import { announceReady } from "./ready.js";
import { startReporterV2 } from "./session-reporter-v2.js";

/** @typedef {{ content?: unknown, output?: unknown }} ToolResult */
/** @typedef {{ sessionID?: string, parentID?: string, kind?: string, first?: boolean, messages?: unknown[], prompt?: { text?: string }, metadata?: Record<string, unknown>, status?: string, result?: ToolResult, system?: unknown[], tools?: Record<string, unknown> }} EventData */
/** @typedef {{ location?: { directory?: string }, event: { subscribe: () => AsyncIterable<unknown> }, model: { list: () => Promise<{ data?: Array<{ providerID: string, id: string, limit?: { context?: number } }> }> }, session: { get: (query: { sessionID: string }) => Promise<{ id?: string, parentID?: string, agent?: unknown, model?: unknown }>, create: (query: Record<string, unknown>) => Promise<{ id?: string } | undefined>, synthetic: (input: { sessionID: string, text: string, resume: boolean }) => Promise<unknown>, prompt: (input: { sessionID: string, text: string, metadata: Record<string, unknown> }) => Promise<unknown>, hook: (name: string, handler: (event: EventData) => Promise<void>) => Promise<unknown> }, tool: { hook: (name: string, handler: (event: EventData) => Promise<void>) => Promise<unknown> } }} V2Context */

/** Whether `context` is a 2.x host's: the domains this plugin uses.
 * @param {unknown} context
 * @returns {context is V2Context}
 */
export function isV2Context(context) {
  return (
    isRecord(context) && isRecord(context.event) && typeof context.event.subscribe === "function" &&
    isRecord(context.session) && typeof context.session.get === "function"
  );
}

/**
 * Ask a 2.x server whether a session has a parent: `{ parentID }`, or null
 * when it could not tell. The 2.x client throws on a failed call, which the
 * pane session treats as "could not tell" too.
 * @param {V2Context} context
 */
export const parentLookupV2 = (context) => async (/** @type {string} */ sessionID) => {
  const found = await context.session.get({ sessionID });
  if (!found?.id) return null;
  return { parentID: found.parentID };
};

/** The session KeepDeck resumed this pane in, when it did. The launch names
 * it twice — `-s` for the TUI, this for us: under `--standalone` this plugin
 * runs in the child `opencode serve`, whose arguments carry no `-s`, while
 * the environment passes through (task-382, measured). Mirrors
 * OPENCODE_SESSION_ENV in plugins/opencode-common/src/opening.ts. */
export const resumedSession = () => process.env.KEEPDECK_OPENCODE_SESSION ||
  (channelPath() && nativeScreenDir() ? process.env.OPENCODE_KEEPDECK_SESSION : undefined);

/** @param {string} directory */
function launchDirectory(directory) {
  try {
    return realpathSync(directory) === realpathSync(process.cwd());
  } catch {
    // Removing a worktree must not disable its reporter.
    return true;
  }
}

/**
 * Start the components on a 2.x host, feed them the bus, and follow the
 * TUI's screen. Returns the cleanup opencode 2.x calls when it reloads or
 * unloads the plugin: a reload starts everything afresh, and what the old
 * one left running — the bus, the doorbell, the screen watch, a call to the
 * deck — would answer twice.
 *
 * Inert outside a KeepDeck pane. A component that fails to start, or whose
 * handler throws, takes nothing else down — the same isolation index.js gives
 * the 1.x components.
 * @param {unknown} context
 */
export async function setupV2(context) {
  if (!isV2Context(context)) return;
  const path = channelPath(context.location?.directory);
  if (path) {
    if (!isDeckToolsContext(context)) return;
    return servePanels(context, path, parentLookupV2(context));
  }
  // The deck's tools first, and whether or not the pane has a bridge: the two
  // are separate facts. Their list is then on its way before READY lets the
  // deck deliver the pane its mail.
  const tools = await startComponents([startDeckTools], { context });
  const screenDir = nativeScreenDir();
  // Native loads the plugin for every open directory. All subscriptions
  // hear the same server events. Keep tools available in each location,
  // but bind the pane and count usage only once, in the launch directory.
  const secondary = screenDir && context.location?.directory && !launchDirectory(context.location.directory);
  const bridge = secondary ? null : readBridge();
  if (bridge && screenDir) {
    try {
      mkdirSync(screenDir, { recursive: true, mode: 0o700 });
    } catch {
      // The reporter can still serve the current conversation.
    }
  }
  const reporting = bridge ? await startReporting(context, bridge) : [];
  // The reporter and the courier have joined the follower by now (follower.js).
  const stopFollowing = bridge ? follower().start(screenDir ?? bridge.dir, process.ppid) : () => {};
  const components = [...tools, ...reporting].filter(isRecord);
  const listeners = components.filter((component) => typeof component.onEvent === "function");
  const stopFeed = listeners.length > 0 ? feed(context, listeners) : () => {};
  return () => {
    stopFollowing();
    stopFeed();
    for (const component of components) {
      if (!isRecord(component) || typeof component.stop !== "function") continue;
      try {
        component.stop();
      } catch {
        // Stopping one is not stopping the other.
      }
    }
  };
}

/**
 * The reporter, the courier and READY, for the pane `bridge` names.
 * @param {V2Context} context
 * @param {import("./keepdeck-wire.js").Bridge} bridge
 * @param {string} [directory] The pane's location, where a conversation the
 *   courier opens belongs. A shared server's TUI client carries none of its own.
 */
export async function startReporting(context, bridge, directory = context.location?.directory) {
  const pane = paneSession(parentLookupV2(context));
  // Bound before anything starts: a resumed session says nothing until it
  // works, and a ring already waiting on disk would otherwise find the pane
  // with no conversation to deliver into. KeepDeck resumes a pane's ROOT, so
  // binding needs no lookup: opencode is still loading, and nothing here waits
  // on it.
  const resumed = resumedSession();
  if (resumed) pane.bindFromChain(resumed);
  return startComponents([startReporterV2, startCourierV2, announceReady], {
    context,
    bridge,
    pane,
    directory,
    resumed,
  });
}

/**
 * Hand every bus event to every component, each through its own handler.
 * Returns the stop. Not awaited: the bus runs for the life of the plugin, and
 * `setup` must return for opencode to finish loading.
 * @param {V2Context} context
 * @param {Array<Record<string, unknown>>} components
 */
function feed(context, components) {
  /** @type {AsyncIterator<unknown> | undefined} */
  let iterator;
  // A generator mid-`next()` finishes that wait before it returns: what
  // arrives meanwhile is not handed on.
  let stopped = false;
  void (async () => {
    try {
      iterator = context.event.subscribe()[Symbol.asyncIterator]();
      for (;;) {
        const { value: event, done } = await iterator.next();
        if (done || stopped) return;
        for (const component of components) {
          if (typeof component.onEvent !== "function") continue;
          try {
            component.onEvent(event);
          } catch {
            // One component's mistake is not the other's.
          }
        }
      }
    } catch {
      // The bus closed — the process is going. Nothing to report it to.
    }
  })();
  return () => {
    stopped = true;
    void iterator?.return?.()?.catch?.(() => {});
  };
}

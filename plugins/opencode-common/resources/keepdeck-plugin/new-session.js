// @ts-check
/**
 * The user's `/new` and `/clear` in opencode 2.x, told to the courier with
 * the model and variant of the conversation they leave.
 *
 * opencode goes to its home screen, keeps the model and drops the variant:
 * the next conversation runs on the one last picked for that model anywhere.
 * The courier opens it on the pair left instead (mail-courier-v2.js). It has
 * to know that it was one of these commands: a closed tab leads to the home
 * screen too.
 *
 * So a keymap layer of ours covers both commands. A command that returns
 * `false` passes the call on to the client's own below it (measured on
 * 2.6.4, by slash, key and palette). Whatever happens here, `run` returns
 * `false`: anything else would leave the user with a dead `/new`.
 *
 * ONLY in opencode. In OpenCode Native (0.1.0-preview.6) a covered command
 * never reaches the client from the slash list or the palette, `false` or
 * not (measured), so there no layer is laid at all.
 */
import { POLL_MS, nativeScreenDir } from "./foreground.js";
import { isRecord } from "./guards.js";
import { visible } from "./shared-client.js";

const COMMANDS = ["session.new", "session.clear"];
/** Above the client's own layers. */
const PRIORITY = 1_000;
/** How often the client's list is read for commands that are not in it yet. */
const TRIES = 40;

/** @typedef {{ providerID: string, id: string, variant?: string }} Model */
/** @typedef {{ sessionID: string, model: Model, kept: () => boolean }} Left What the
 * user left, and whether the home screen's composer still has its pair. */

/** Whether this process is known to be opencode's own TUI. KeepDeck names the
 * bridge under this variable to every client, and Native hands its plugin
 * host none but `OPENCODE_*`. */
const inOpencode = () => !!process.env.KEEPDECK_BRIDGE && !nativeScreenDir();

/** The model the composer has, as a session is created with it.
 * @param {Record<string, unknown>} context @returns {Model | undefined} */
function composerModel(context) {
  const model = isRecord(context.ui) && isRecord(context.ui.model) ? context.ui.model : undefined;
  const now = typeof model?.current === "function" ? model.current() : undefined;
  if (!isRecord(now) || typeof now.providerID !== "string" || typeof now.modelID !== "string") return;
  // "default" is how opencode writes no variant.
  const variant = typeof now.variant === "string" && now.variant !== "default" ? now.variant : "";
  return { providerID: now.providerID, id: now.modelID, ...(variant && { variant }) };
}

/** @param {Model} a @param {Model | undefined} b */
const same = (a, b) => a.providerID === b?.providerID && a.id === b.id && a.variant === b.variant;

/** Tell `left` about each `/new` and `/clear` run in a conversation. Returns
 * the stop. The client itself takes a layer away with the plugin.
 * @param {Record<string, unknown>} context
 * @param {import("./shared-client.js").Router} router
 * @param {(left: Left) => void} left */
export function watchNewSession(context, router, left) {
  const { keymap } = context;
  if (!inOpencode() || !isRecord(keymap)) return () => {};
  const { layer, commands } = keymap;
  if (typeof layer !== "function" || typeof commands !== "function") return () => {};
  let stopped = false;

  const run = () => {
    try {
      const sessionID = stopped ? null : visible(router);
      const model = sessionID ? composerModel(context) : undefined;
      if (sessionID && model) left({ sessionID, model, kept: () => same(model, composerModel(context)) });
    } catch {
      // The variant is lost, as without KeepDeck. The command goes on.
    }
    return false;
  };

  /** The client's own entry with our `run`: it takes the place of that entry
   * in the palette and the slash list, so nothing of it may be missing. Its
   * key stays the client's.
   * @param {Record<string, unknown>} own */
  const cover = (own) => layer(() => ({
    mode: "global",
    priority: PRIORITY,
    commands: [{
      ...own,
      // The entry has the answer of one moment. The client suggests a new
      // conversation while one is on screen.
      ...(typeof own.suggested === "boolean" && { suggested: visible(router) !== null }),
      bind: false,
      run,
    }],
  }));

  const missing = new Set(COMMANDS);
  const look = () => {
    try {
      const listed = commands();
      for (const own of Array.isArray(listed) ? listed : []) {
        if (isRecord(own) && typeof own.id === "string" && missing.delete(own.id)) cover(own);
      }
    } catch {
      // A keymap of another shape: the commands stay the client's alone.
      missing.clear();
    }
  };
  look();
  let tries = TRIES;
  const timer = setInterval(() => {
    if (missing.size > 0) look();
    tries -= 1;
    if (missing.size === 0 || tries <= 0) clearInterval(timer);
  }, POLL_MS);
  timer.unref?.();
  return () => {
    stopped = true;
    clearInterval(timer);
  };
}

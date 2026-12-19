// @ts-check
import { isRecord } from "./guards.js";
import { follower } from "./follower.js";
import { nativeScreenDir } from "./foreground.js";
import { readBridge } from "./keepdeck-bridge.js";
import { connectPanel, visible } from "./shared-client.js";
import { paneSession } from "./pane-session.js";
import { startReporting } from "./opencode-v2.js";

/** Only events for the conversation on this screen enter this process's
 * reporter and courier. A server-wide session.created must never select it.
 * @param {string} path @param {unknown} context
 * @param {import("./shared-client.js").Router} router @param {string} dir
 * @param {() => boolean} hasDraft */
export function startPanel(path, context, router, dir, hasDraft) {
  const bridge = readBridge();
  if (!bridge || !isRecord(context) || !isRecord(context.client) || !isRecord(context.data)) return;
  const client = /** @type {import("./opencode-v2.js").V2Context & { session: {message:import("./shared-client.js").Messages} }} */ (/** @type {unknown} */ (context.client));
  const bus = /** @type {import("./shared-client.js").Bus} */ (/** @type {unknown} */ (context.data));
  /** @type {((id:string, tool:boolean)=>Promise<string>) | undefined} */
  let collect;
  const disconnect = connectPanel(path, router, client.session.message, bus, async (id, tool) => {
    if (!collect || visible(router) !== id) return "";
    await follower().showing(id, !tool);
    return !closed && visible(router) === id ? collect(id, tool) : "";
  });
  /** @type {Array<()=>void>} */
  const stops = [disconnect];
  let closed = false;
  void startReporting(client, bridge).then((components) => {
    const active = components.filter(isRecord);
    for (const component of active) {
      if (typeof component.boundary === "function") {
        collect = /** @type {(id:string, tool:boolean)=>Promise<string>} */ (component.boundary);
      }
      const stop = component.stop;
      if (typeof stop === "function") {
        if (closed) stop();
        else stops.push(() => stop());
      }
    }
    if (closed) return;
    // A fast first turn can finish before the screen file's next poll.
    stops.push(follower().start(dir, nativeScreenDir() ? process.ppid : process.pid, () => {
      const sessionID = visible(router);
      if (sessionID) return { kind: "session", sessionID };
      const page = router.current();
      return { kind: isRecord(page) && page.type === "home" && !hasDraft() ? "home" : "other" };
    }));
    let events = Promise.resolve();
    const pane = paneSession();
    const types = ["session.created", "session.execution.started", "session.execution.succeeded", "session.execution.failed",
      "session.execution.interrupted", "session.step.started", "session.step.ended", "session.step.failed",
      "permission.asked", "permission.replied", "form.created", "form.replied", "form.cancelled"];
    for (const type of types) {
      stops.push(bus.on(type, (event) => {
        const sessionID = visible(router);
        if (!sessionID || !isRecord(event.data)) return;
        const { form, parentID } = event.data;
        // A child contributes usage and can raise a blocking question, but
        // never claims a new root or receives its parent's KeepDeck tools.
        const source = type === "session.created" ? parentID :
          event.data.sessionID ?? (isRecord(form) ? form.sessionID : undefined);
        if (typeof source !== "string" || pane.rootOf(source) !== pane.rootOf(sessionID)) return;
        events = events.then(async () => {
          if (visible(router) !== sessionID || closed) return;
          await follower().showing(sessionID, type === "session.execution.started");
          if (visible(router) !== sessionID || closed) return;
          for (const component of active) {
            if (typeof component.onEvent === "function") component.onEvent(event);
          }
        }).catch(() => {});
      }));
    }
  }).catch(() => {});
  return () => {
    closed = true;
    for (const stop of stops) stop();
  };
}

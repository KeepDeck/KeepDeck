// @ts-check
import { isRecord } from "./guards.js";
import { follower } from "./follower.js";
import { terminalPid } from "./foreground.js";
import { readBridge } from "./keepdeck-bridge.js";
import { watchNewSession } from "./new-session.js";
import { connectPanel, visible } from "./shared-client.js";
import { paneSession } from "./pane-session.js";
import { startReporting } from "./opencode-v2.js";

/** @typedef {{keymap?: {mode?: {push:(name:string)=>()=>void},dispatch?:(command:string)=>void},
 * ui?: {dialog?: {alert:(options:{title:string,message:string})=>Promise<void>},
 * toast?: {show:(options:{title:string,message:string,variant:string})=>void}}}} PanelUI */

/** Both OpenCode TUIs implement exclusive input modes. Hold the prompt
 * until the server admits this terminal, including during reconnects.
 * @param {PanelUI} context */
export function skillGate(context) {
  /** @type {(()=>void) | undefined} */
  let release;
  let stopped = false;
  let open = false;
  return {
    /** Whether the prompt takes input now. Commands of a global layer run
     * while it does not. */
    isOpen: () => open,
    /** @param {import("./shared-skills.js").Decision|"waiting"} state */
    set(state) {
      if (stopped) return;
      open = state === "ready";
      if (open) {
        release?.();
        release = undefined;
        return;
      }
      release ??= context.keymap?.mode?.push("keepdeck.skills");
      if (state === "waiting") return;
      const title = "KeepDeck skills";
      const message = state === "conflict"
        ? "This directory already uses different KeepDeck skills. Open another directory or worktree."
        : "KeepDeck could not verify the skills for this directory. Check the workspace skills and reopen this pane.";
      const alert = context.ui?.dialog?.alert({ title, message });
      if (alert) {
        void alert.then(() => {
          if (!stopped) context.keymap?.dispatch?.("app.exit");
        }).catch(() => {});
      } else {
        context.ui?.toast?.show({ title, message, variant: "error" });
      }
    },
    stop() {
      stopped = true;
      open = false;
      release?.();
      release = undefined;
    },
  };
}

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
  // The client is the shared server's: only this TUI knows its location.
  const directory = isRecord(context.location) && typeof context.location.directory === "string"
    ? context.location.directory : undefined;
  /** @type {((id:string, tool:boolean, roleMissing:boolean)=>Promise<string>) | undefined} */
  let collect;
  /** @type {((left: import("./new-session.js").Left) => void) | undefined} */
  let began;
  const gate = skillGate(context);
  /** @type {Array<()=>void>} */
  const stops = [];
  let closed = false;
  let started = false;
  const stopWatching = watchNewSession(context, router, (left) => {
    if (gate.isOpen()) began?.(left);
  });
  const disconnect = connectPanel(path, router, client.session.message, bus, async (id, tool, roleMissing) => {
    if (!collect || visible(router) !== id) return "";
    await follower().showing(id, !tool);
    return !closed && visible(router) === id ? collect(id, tool, roleMissing) : "";
  }, (state) => {
    gate.set(state);
    if (state === "ready" && !started) {
      started = true;
      void startReporting(client, bridge, directory).then(report).catch(() => {});
    } else if (state === "conflict" || state === "invalid") {
      stopReporting();
    }
  });
  /** @param {Awaited<ReturnType<typeof startReporting>>} components */
  function report(components) {
    const active = components.filter(isRecord);
    for (const component of active) {
      if (typeof component.boundary === "function") {
        collect = /** @type {(id:string, tool:boolean, roleMissing:boolean)=>Promise<string>} */ (component.boundary);
      }
      if (typeof component.began === "function") {
        began = /** @type {(left: import("./new-session.js").Left) => void} */ (component.began);
      }
      const stop = component.stop;
      if (typeof stop === "function") {
        if (closed) stop();
        else stops.push(() => stop());
      }
    }
    if (closed) return;
    // A fast first turn can finish before the screen file's next poll.
    stops.push(follower().start(dir, terminalPid(), () => {
      const sessionID = visible(router);
      if (sessionID) return { kind: "session", sessionID };
      const page = router.current();
      return { kind: isRecord(page) && page.type === "home" && !hasDraft() ? "home" : "other" };
    }));
    let events = Promise.resolve();
    const pane = paneSession();
    const types = ["session.created", "session.execution.started", "session.execution.succeeded", "session.execution.failed",
      "session.execution.interrupted", "session.step.started", "session.step.ended", "session.step.failed",
      "session.model.selected", "permission.asked", "permission.replied", "form.created", "form.replied", "form.cancelled"];
    // Whatever is on screen: a conversation can be compacted after the user
    // left it, and the courier has to know when they come back.
    stops.push(bus.on("session.compaction.ended", (event) => {
      for (const component of active) {
        if (typeof component.onEvent === "function") component.onEvent(event);
      }
    }));
    for (const type of types) {
      stops.push(bus.on(type, (event) => {
        const sessionID = visible(router);
        if (!sessionID || !isRecord(event.data)) return;
        const { form, parentID } = event.data;
        // A child contributes usage and can raise a blocking question, but
        // never claims a new root or receives its parent's KeepDeck tools.
        const source = type === "session.created" ? parentID :
          event.data.sessionID ?? (isRecord(form) ? form.sessionID : undefined);
        if (typeof source !== "string") return;
        events = events.then(async () => {
          if (visible(router) !== sessionID || closed) return;
          if (!(await pane.sameConversation(source, sessionID))) return;
          if (visible(router) !== sessionID || closed) return;
          await follower().showing(sessionID, type === "session.execution.started");
          if (visible(router) !== sessionID || closed) return;
          for (const component of active) {
            if (typeof component.onEvent === "function") component.onEvent(event);
          }
        }).catch(() => {});
      }));
    }
  }
  function stopReporting() {
    closed = true;
    stopWatching();
    for (const stop of stops.splice(0)) stop();
  }
  return () => {
    disconnect();
    gate.stop();
    stopReporting();
  };
}

// @ts-check
// Runs in the TUI. Only this process holds the pane's deck credentials.
import { connect } from "node:net";
import { isDeepStrictEqual } from "node:util";
import { decodeDeckSocket, DECK_SOCKET_ENV, LIBRARY_ENV, ROLE_ENV } from "./deck-socket.js";
import { NAMESPACE, oneAtATime, request, toolKey } from "./deck-tools.js";
import { deckCatalog, instructionsOf, invokeLibrary, isLibraryTool, selectedServers } from "./library-tools.js";
import { invokeBuiltin, isBuiltinTool } from "./builtin-tools.js";
import { isRecord } from "./guards.js";
import { channelPath, readFrames, send } from "./shared-channel.js";
import { readBridge } from "./keepdeck-bridge.js";

/** @typedef {{sessionID:string, messageID:string, id:string, name:string, args:Record<string,unknown>}} Call */
/** @typedef {{current:()=>unknown}} Router */
/** @typedef {{get:(key:{sessionID:string,messageID:string})=>Promise<unknown>}} Messages */
/** @typedef {{on:(name:string, listener:(event:{type:string,data:Record<string,unknown>})=>void)=>()=>void}} Bus */

/** No server-selected pane, role or arbitrary MCP method. Require the exact
 * uncompleted action in the conversation visible to this terminal.
 * @param {unknown} message @param {Call} call */
export function matchesCall(message, call) {
  if (!isRecord(message) || message.type !== "assistant" || message.id !== call.messageID ||
      !Array.isArray(message.content)) return false;
  const parts = message.content.filter((part) => isRecord(part) && part.type === "tool" && part.id === call.id);
  if (parts.length !== 1) return false;
  const part = parts[0];
  return part.name === NAMESPACE + "_" + toolKey(call.name) &&
    part.executed === false && isRecord(part.state) && part.state.status === "running" &&
    isDeepStrictEqual(part.state.input, call.args);
}

/** @param {Record<string,unknown>} value @returns {value is Record<string,unknown> & Call} */
function isCall(value) {
  return typeof value.id === "string" && !!value.id && typeof value.name === "string" &&
    typeof value.messageID === "string" && !!value.messageID && typeof value.sessionID === "string" &&
    !!value.sessionID && isRecord(value.args) && !Array.isArray(value.args);
}

/** @param {Router} router */
export function visible(router) {
  const page = router.current();
  return isRecord(page) && page.type === "session" && typeof page.sessionID === "string" ? page.sessionID : null;
}

/** @param {string} path @param {Router} router @param {Messages} messages @param {Bus} bus
 * @param {(sessionID:string, afterTool:boolean, roleMissing:boolean)=>Promise<string>} [boundary]
 * @param {(state:import("./shared-skills.js").Decision|"waiting")=>void} [admission] */
export function connectPanel(path, router, messages, bus, boundary, admission) {
  const deck = decodeDeckSocket(process.env[DECK_SOCKET_ENV] ?? process.env.OPENCODE_KEEPDECK_DECK);
  const token = deck?.client ?? readBridge()?.token;
  if (!deck || !token) throw new Error("Missing KeepDeck client");
  const library = selectedServers(process.env[LIBRARY_ENV]);
  const role = process.env[ROLE_ENV];
  let staged;
  try {
    staged = JSON.parse(process.env.OPENCODE_KEEPDECK_SKILLS ?? "null");
  } catch {
    staged = false;
  }
  if (staged !== null && (!isRecord(staged) || typeof staged.cwd !== "string" ||
      channelPath(staged.cwd) !== path || typeof staged.dir !== "string" || !staged.dir.startsWith("/"))) {
    admission?.("invalid");
    return () => {};
  }
  const skills = staged?.dir ?? null;
  /** @type {Set<import("node:net").Socket>} */
  const open = new Set();
  const client = { path: deck.path, token, open };
  /** @type {Map<number,AbortController>} */
  const pending = new Map();
  // The host considers mail delivered once the terminal receives it.
  // Keep the text here until this exact session's server hook accepts it.
  /** @type {Map<string, {text: Promise<string>, seq?: number}>} */
  const mail = new Map();
  /** @type {Set<string>} */
  const used = new Set();
  /** @type {Set<string>} */
  let names = new Set();
  /** What each library server said about itself, kept across reconnects.
   * @type {Map<string, string>} */
  const said = new Map();
  /** @type {import("node:net").Socket | null} */
  let connection = null;
  let admitted = false;
  let closed = false;
  /** @type {string|null|undefined} */
  let session;
  let revision = 0;
  const cancel = () => {
    for (const controller of pending.values()) controller.abort();
    pending.clear();
  };
  const publish = () => {
    if (!admitted) return;
    const current = visible(router);
    if (session === current) return;
    session = current;
    revision++;
    cancel();
    if (connection) send(connection, { kind: "route", revision, session });
  };
  /** One fetch at a time, so this terminal's lists reach the server in the
   * order it asked for them. */
  const catalog = oneAtATime(fetchCatalog, () => closed);
  async function fetchCatalog() {
    const socket = connection;
    if (!socket || !admitted) return;
    try {
      const reply = await request({ ...client, method: "tools/list", params: {} });
      if (socket !== connection) return;
      const offered = deckCatalog(reply).map((tool) => tool.name);
      const keys = offered.map(toolKey);
      names = new Set(offered.filter((_, i) => keys.indexOf(keys[i]) === keys.lastIndexOf(keys[i])));
      send(socket, { kind: "catalog", reply, library: library.size > 0 });
    } catch { socket.destroy(); }
  }

  /** Name this pane's library servers at once, and pass on what each says
   * about itself as it answers. One that fails is only named: library_list
   * asks it again. */
  async function guide() {
    const socket = connection;
    /** @param {boolean} settled */
    const tell = (settled) => {
      if (!socket || socket !== connection) return;
      send(socket, {
        kind: "guide", settled,
        servers: [...library].map((name) => ({ name, instructions: said.get(name) })),
      });
    };
    const unread = [...library].filter((name) => !said.has(name));
    tell(unread.length === 0);
    if (unread.length === 0) return;
    await Promise.all(unread.map(async (name) => {
      try {
        said.set(name, await instructionsOf(client, name));
        tell(false);
      } catch { /* the name alone stands */ }
    }));
    tell(true);
  }

  /** @param {Record<string,unknown>} frame @param {AbortSignal} signal */
  async function run(frame, signal) {
    publish();
    if (frame.kind === "mail") {
      if (!session || frame.sessionID !== session || frame.revision !== revision ||
          typeof frame.afterTool !== "boolean" || signal.aborted) return;
      const id = session;
      if (!boundary || typeof frame.seq !== "number") return;
      const item = mail.get(id) ?? { text: boundary(id, frame.afterTool, frame.roleMissing === true) };
      if (item.seq !== undefined) return "";
      mail.set(id, item);
      item.seq = frame.seq;
      const text = await item.text.catch(() => "");
      publish();
      if (item.seq !== frame.seq) return;
      if (!text) mail.delete(id);
      if (signal.aborted || session !== id || revision !== frame.revision) {
        item.seq = undefined;
        return;
      }
      return text;
    }
    if (!isCall(frame) || frame.revision !== revision || frame.sessionID !== session) return;
    const { sessionID, messageID, id, name, args } = frame;
    if (isLibraryTool(name) ? !library.size : !isBuiltinTool(name) && !names.has(name)) return;
    const key = JSON.stringify([sessionID, messageID, id]);
    if (used.has(key)) return;
    const running = async () => {
      const message = await messages.get({ sessionID, messageID });
      publish();
      return !signal.aborted && frame.revision === revision && session === sessionID && matchesCall(message, frame);
    };
    if (!await running() || used.has(key)) return;
    // Bound the replay cache for long-lived terminals. The SDK check
    // above rejects completed tool parts independently of this cache.
    if (used.size >= 4096) used.delete(used.values().next().value ?? "");
    used.add(key);
    if (isBuiltinTool(name)) return invokeBuiltin(name, args, sessionID, { ...client, signal }, running);
    if (isLibraryTool(name)) return invokeLibrary(library, name, args, { ...client, signal }, running);
    return request({ ...client, method: "tools/call", params: { name, arguments: args }, signal });
  }

  /** @type {ReturnType<typeof setTimeout>|undefined} */
  let retry;
  function start() {
    if (closed) return;
    admission?.("waiting");
    const socket = connect(path);
    connection = socket;
    socket.on("connect", () => {
      send(socket, { kind: "skills", dir: skills });
    });
    readFrames(socket, (frame) => {
      if (closed || socket !== connection) return;
      if (frame.kind === "skills") {
        if (frame.state !== "ready") {
          disconnect();
          admission?.(frame.state === "conflict" ? "conflict" : "invalid");
        } else if (!admitted) {
          admitted = true;
          session = undefined;
          // Before the route: no request of the conversation shown here may
          // find this terminal without its role.
          if (role) send(socket, { kind: "role", text: role });
          publish();
          void guide();
          void catalog();
          admission?.("ready");
        }
        return;
      }
      if (!admitted) return;
      // The server heard a newer list than this terminal's: fetch again.
      if (frame.kind === "refresh") return void catalog();
      const seq = frame.seq;
      if (typeof seq !== "number") return;
      if (frame.kind === "receipt" && typeof frame.sessionID === "string") {
        const item = mail.get(frame.sessionID);
        if (item?.seq === seq) {
          if (frame.accepted === true) mail.delete(frame.sessionID);
          else item.seq = undefined;
        }
        return;
      }
      if (frame.kind === "cancel") return pending.get(seq)?.abort();
      if ((frame.kind !== "call" && frame.kind !== "mail") || pending.has(seq)) return;
      const controller = new AbortController();
      pending.set(seq, controller);
      void run(frame, controller.signal).catch(() => undefined).then((reply) => {
        if (pending.get(seq) !== controller) return;
        pending.delete(seq);
        if (!socket.destroyed) send(socket, { kind: "answer", seq, revision: frame.revision, reply });
      });
    });
    socket.on("close", () => {
      connection = null;
      admitted = false;
      cancel();
      for (const item of mail.values()) item.seq = undefined;
      if (!closed) {
        admission?.("waiting");
        retry = setTimeout(start, 250);
      }
    });
  }
  const timer = setInterval(publish, 100);
  const off = bus.on("session.execution.started", (event) => {
    publish();
    if (session && event.data.sessionID === session) void catalog();
  });
  function disconnect() {
    if (closed) return;
    closed = true;
    admitted = false;
    clearTimeout(retry);
    clearInterval(timer);
    off();
    cancel();
    connection?.destroy();
    for (const socket of open) socket.destroy();
  }
  start();
  return disconnect;
}

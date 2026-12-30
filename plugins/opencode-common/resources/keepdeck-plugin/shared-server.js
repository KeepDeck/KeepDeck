// @ts-check
// The server proposes calls. It never has a deck socket or credential. A role
// is its terminal's: the server only repeats it to the conversation shown there.
import { createServer } from "node:net";
import { isDeepStrictEqual } from "node:util";
import { setTimeout as wait } from "node:timers/promises";
import { installMailHooks } from "./mail-courier-v2.js";
import { registerTools } from "./deck-tools.js";
import { deckCatalog, isLibraryTool, LIBRARY_TOOLS, permissionResource } from "./library-tools.js";
import { BUILTIN_TOOLS, builtinResource, isBuiltinTool } from "./builtin-tools.js";
import { guideOf, libraryGuide } from "./library-guide.js";
import { sharedRole, systemChannel } from "./role-prompt.js";
import { readFrames, send } from "./shared-channel.js";
import { locationSkills } from "./shared-skills.js";
import { installSystemTexts } from "./system-text.js";

/** @typedef {{ socket: import("node:net").Socket, session: string | null, revision: number, viewers: number,
 * release?:()=>void, library:boolean, tools: ReturnType<typeof deckCatalog>, fetched: number,
 * guide: import("./library-guide.js").Guide | null, guideAwaited: boolean, role: string,
 * refreshing: boolean, pending: Map<number,(reply?: unknown)=>void> }} Peer */

/** @param {import("./opencode-v2.js").V2Context & import("./deck-tools.js").DeckToolsContext & {skill?:import("./shared-skills.js").Domain}} context
 * @param {string} path @param {import("./pane-session.js").Lookup} lookup */
export async function servePanels(context, path, lookup) {
  /** @type {Set<Peer>} */
  const peers = new Set();
  const skills = await locationSkills(context.skill);
  /** @type {Set<import("node:net").Socket>} */
  const sockets = new Set();
  let next = 0;
  /** Stamps each catalog in the order the terminals fetched it. */
  let fetches = 0;
  let closed = false;
  let catalogReady = false;
  const reload = async () => {
    if (closed) return;
    try {
      await context.tool.reload();
      catalogReady = [...peers].some((peer) => peer.tools.length > 0 || peer.library);
    } catch { /* the next catalog retries registration */ }
  };
  /** @param {string} session */
  const viewers = (session) => [...peers].filter((peer) => peer.session === session && !peer.socket.destroyed);
  /** @param {string} session */
  function owner(session) {
    const matches = viewers(session);
    return matches.length === 1 ? matches[0] : null;
  }
  /** Undefined while nobody shows the conversation. Terminals that disagree
   * give it no role, not even the one it had.
   * @param {string} session */
  function shownRole(session) {
    const roles = new Set(viewers(session).map((peer) => peer.role));
    return roles.size > 1 ? "" : [...roles][0];
  }

  /** A new session's prompt can reach the server before the TUI has
   * navigated to it. Never choose between two viewers.
   * @param {string} id @param {AbortSignal} [signal] */
  async function waitForRoute(id, signal) {
    for (let i = 0; i < 20 && !closed && !signal?.aborted; i++) {
      if ([...peers].some((peer) => peer.session === id)) return;
      await wait(25);
    }
  }

  /** Pin a reply to this connection and route, even across a reload.
   * @param {Peer} peer @param {string} sessionID
   * @param {Record<string, unknown>} frame @param {AbortSignal} [signal]
   * @returns {Promise<unknown>} */
  function exchange(peer, sessionID, frame, signal) {
    const seq = ++next;
    const revision = peer.revision;
    return new Promise((resolve, reject) => {
      /** @param {unknown} [reply] */
      const finish = (reply) => {
        clearTimeout(timer);
        signal?.removeEventListener("abort", cancel);
        peer.pending.delete(seq);
        const accepted = reply !== undefined && owner(sessionID) === peer && revision === peer.revision;
        if (frame.kind === "mail" && !peer.socket.destroyed) {
          send(peer.socket, { kind: "receipt", seq, sessionID, accepted });
        }
        if (!accepted) {
          reject(new Error("KeepDeck could not verify this call in the active terminal"));
        } else resolve(reply);
      };
      const cancel = () => {
        send(peer.socket, { kind: "cancel", seq });
        finish();
      };
      const timer = setTimeout(cancel, frame.kind === "mail" ? 5000 : 120_000);
      signal?.addEventListener("abort", cancel, { once: true });
      peer.pending.set(seq, finish);
      send(peer.socket, { ...frame, seq, revision, sessionID });
    });
  }

  const listener = createServer((socket) => {
    /** @type {Peer} */
    const peer = { socket, session: null, revision: 0, viewers: 0, tools: [], library: false, guide: null, guideAwaited: false, role: "", fetched: 0, refreshing: false, pending: new Map() };
    sockets.add(socket);
    readFrames(socket, (frame) => {
      if (frame.kind === "skills" && !peer.release) {
        if (frame.dir !== null && !(typeof frame.dir === "string" && frame.dir.startsWith("/"))) {
          send(socket, { kind: "skills", state: "invalid" });
          socket.end();
          return;
        }
        peer.release = skills.claim(frame.dir, (state) => {
          if (closed || socket.destroyed) return;
          if (state === "ready") peers.add(peer);
          else {
            if (peers.delete(peer)) void reload();
            for (const fail of peer.pending.values()) fail();
          }
          send(socket, { kind: "skills", state });
          if (state !== "ready") socket.end();
        });
        return;
      }
      if (!peers.has(peer)) return;
      if (frame.kind === "route" && typeof frame.revision === "number" && frame.revision > peer.revision) {
        peer.session = typeof frame.session === "string" ? frame.session : null;
        peer.revision = frame.revision;
        for (const fail of peer.pending.values()) fail();
        // Another viewer ends the earlier sole-owner approval, including
        // when the second viewer leaves before permission returns.
        if (peer.session) for (const viewer of viewers(peer.session)) {
          if (viewer === peer) continue;
          viewer.viewers++;
          for (const [seq, fail] of viewer.pending) {
            send(viewer.socket, { kind: "cancel", seq });
            fail();
          }
        }
      } else if (frame.kind === "guide") {
        peer.guide = guideOf(frame);
      } else if (frame.kind === "role") {
        peer.role = typeof frame.text === "string" ? frame.text : "";
      } else if (frame.kind === "catalog") {
        peer.tools = deckCatalog(frame.reply);
        peer.library = frame.library === true;
        // An empty list — a refused or failed listing — says nothing of what
        // the deck offers: it is never the newest and asks no one to fetch.
        peer.fetched = peer.tools.length > 0 ? ++fetches : 0;
        // The deck's list is the same for every caller but changes at run
        // time (a feature turned on, its socket up). The newest fetch is
        // what the deck offers now: a terminal holding another list fetches
        // again, so the calls its session is offered are ones it takes. The
        // fetch a refresh asked for asks none in turn: a list that stayed
        // different per terminal must not set them asking each other.
        const answersRefresh = peer.refreshing;
        peer.refreshing = false;
        for (const other of answersRefresh || peer.fetched === 0 ? [] : peers) {
          if (other === peer || other.fetched === 0 || other.socket.destroyed ||
              isDeepStrictEqual(other.tools, peer.tools)) continue;
          other.refreshing = true;
          send(other.socket, { kind: "refresh" });
        }
        void reload();
      } else if (frame.kind === "answer" && typeof frame.seq === "number" && frame.revision === peer.revision) {
        peer.pending.get(frame.seq)?.(frame.reply);
      }
    });
    socket.on("close", () => {
      sockets.delete(socket);
      if (!closed) peer.release?.();
      for (const fail of peer.pending.values()) fail();
      if (peers.delete(peer)) void reload();
    });
  });
  listener.on("error", () => { for (const socket of sockets) socket.destroy(); });
  /** The newest list any live terminal fetched — never the first one
   * admitted, which may have fetched before the deck listed everything. */
  function catalog() {
    const live = [...peers];
    const newest = live.filter((peer) => peer.fetched > 0).sort((a, b) => b.fetched - a.fetched)[0];
    const tools = newest ? [...newest.tools, ...BUILTIN_TOOLS] : [];
    return live.some((peer) => peer.library) ? [...tools, ...LIBRARY_TOOLS] : tools;
  }
  /** @param {Peer} peer @param {string} name */
  function offers(peer, name) {
    if (isBuiltinTool(name)) return peer.fetched > 0;
    return isLibraryTool(name) ? peer.library : peer.tools.some((tool) => tool.name === name);
  }
  await registerTools(context, catalog,
    async (name, args, call) => {
      const peer = owner(call.sessionID);
      if (!peer || call.signal?.aborted || !offers(peer, name)) {
        throw new Error("KeepDeck needs the active conversation in one live terminal");
      }
      return exchange(peer, call.sessionID, {
        kind: "call", name, args, messageID: call.messageID, id: call.id,
      }, call.signal);
    }, async (call, name, args) => {
      await waitForRoute(call.sessionID, call.signal);
      const peer = owner(call.sessionID);
      if (!peer || closed || call.signal?.aborted) throw new Error("KeepDeck needs one active terminal");
      if (!offers(peer, name)) throw new Error("KeepDeck tool unavailable in the active conversation");
      const revision = peer.revision;
      const viewers = peer.viewers;
      return {
        current: () => owner(call.sessionID) === peer && peer.revision === revision && peer.viewers === viewers,
        resource: isBuiltinTool(name) ? builtinResource(name, args) : permissionResource(name, args),
      };
    });
  if (typeof context.session?.hook === "function" && typeof context.tool.hook === "function") {
    const channel = systemChannel();
    await installSystemTexts(context.session, [
      sharedRole(shownRole, lookup, channel),
      libraryGuide((id) => owner(id)?.guide ?? null),
    ]);
    await context.session.hook("model.request", async ({ sessionID, kind }) => {
      if (sessionID && kind === "primary") channel.sent(sessionID);
    });
    /** The input box can be available a few milliseconds before the terminal
     * has registered its catalog, and its library servers take a moment to
     * say what they are for. Gate a terminal's first prompt only: a server
     * that never answers holds up no other.
     * @param {string} id */
    const introduced = async (id) => {
      const peer = () => {
        const shown = owner(id);
        return shown && !shown.guideAwaited && !shown.guide?.settled ? shown : null;
      };
      for (let n = 0; (!catalogReady || peer()) && !closed && n < 100; n++) await wait(20);
      const late = peer();
      if (late) late.guideAwaited = true;
    };
    /** @param {string} id @param {boolean} afterTool */
    const deliver = async (id, afterTool) => {
      const peer = owner(id);
      if (!peer) return "";
      const roleMissing = peer.role !== "" && channel.missing(id);
      const result = await exchange(peer, id, { kind: "mail", afterTool, roleMissing }).catch(() => "");
      return typeof result === "string" ? result : "";
    };
    // Native can only navigate to a new session once "prompt" returns.
    // Wait for that route before the first model step, never inside prompt.
    /** @type {Set<string>} */
    const deferred = new Set();
    await installMailHooks(context, async (id, afterTool) => {
      if (!afterTool) {
        await introduced(id);
        const sender = owner(id);
        await skills.ready();
        if (sender && !peers.has(sender)) throw new Error("KeepDeck skills changed for this directory");
      }
      if (!afterTool && !owner(id)) {
        // An interrupted prompt may never reach a first step.
        if (deferred.size >= 512) deferred.delete(deferred.values().next().value ?? "");
        deferred.add(id);
        return "";
      }
      if (!afterTool) deferred.delete(id);
      return deliver(id, afterTool);
    });
    await context.session.hook("experimental.step", async (event) => {
      const id = event.sessionID;
      if (!id || !event.first || !Array.isArray(event.messages) || !deferred.delete(id)) return;
      await waitForRoute(id);
      // A newly created session can outlive a rejected or disconnected
      // terminal. Only expose staged skills after an admitted TUI shows it.
      if (skills.hasSkills() && ![...peers].some((peer) => peer.session === id && !peer.socket.destroyed)) {
        throw new Error("KeepDeck needs a terminal with matching skills for this directory");
      }
      await introduced(id);
      const text = await deliver(id, false);
      if (text) event.messages.push({ text, metadata: { keepdeck: "mail" } });
    });
  }
  listener.listen(path);
  return () => {
    closed = true;
    for (const socket of sockets) socket.destroy();
    listener.close();
  };
}

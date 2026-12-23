// @ts-check
/**
 * What both components of KeepDeck's opencode plugin have to agree about: which session
 * in this process is the pane's conversation.
 *
 * ONE OBJECT, NOT ONE RULE. The rule was shared already — a factory both
 * components called — and that was the defect, because a factory hands out a
 * fresh answer to each caller. The reporter kept its own root and its own
 * index, the courier kept another pair, and the two derived the same fact
 * from the same event stream by different paths: one preserved the ancestry
 * on binding, the other cleared it; one told a continuing conversation from a
 * new one, the other took the first answer to arrive. Their comment said
 * "shared with the reporter beside this file", and it described an intention
 * the code did not carry out.
 *
 * Two answers here means mail delivered into a conversation whose turns the
 * deck is not watching — the failure the courier's own comment records as
 * having happened. It has not fired since, because every later read checks
 * against the active root and a stale one is quietly filtered; the drift is
 * guaranteed by the construction rather than by anything observed.
 *
 * ONE INSTANCE PER PROCESS. Both components import this module, and within
 * one plugin a module runs once. That is the whole mechanism; there is no
 * registry in the plugin input to share through. It is also why the two are
 * ONE plugin entry: opencode 1.x happened to share a sibling module between
 * two entries, but 2.x gives each entry its own copy — measured, task-425 —
 * and two copies of this object are two answers (see index.js).
 *
 * EVERY WRITE IS IDEMPOTENT, on purpose. Each event reaches BOTH
 * components, so anything either of them tells this object, it may be told
 * twice. Assigning rather than counting, and refusing a generation that is
 * already current, is what makes the second telling harmless — and it is
 * cheaper than teaching this object to recognise an event it has already
 * seen.
 *
 * NOTHING HERE TALKS TO THE SERVER AT CREATION. A plugin whose init waits on
 * a client call deadlocks the TUI: boot waits for the plugin, the plugin
 * waits for a reply that boot has not started serving. Measured — a blank
 * screen. Every request below hangs off an event instead.
 */

/** The one instance, and how it asks the server about a session. */
/** @typedef {(sessionID: string) => Promise<{ parentID?: string } | null>} Lookup */
/** @typedef {"root" | "child" | "unknown"} Classification */
/** @type {ReturnType<typeof create> | undefined} */
let shared;
/** @type {Lookup | undefined} */
let sharedLookup;

/**
 * This process's pane session.
 *
 * `lookup(sessionID)` asks the server about one session and answers
 * `{ parentID }` (no parentID for a root), or null when it could not tell —
 * the one thing that differs between opencode generations, so each host
 * adapter supplies its own (opencode-v1.js, opencode-v2.js).
 *
 * The lookup is ADOPTED rather than captured: whichever component starts
 * first may have none — the reporter does not treat a missing client as a
 * reason to stay quiet — and a later, fuller one has to be able to take
 * over. Every request below reads it through the holder for that reason; a
 * closure over the first one would leave this permanently unable to ask
 * anything, with an index answering "unknown" forever and nothing to say why.
 * @param {Lookup | undefined} [lookup]
 */
export function paneSession(lookup) {
  if (lookup && !sharedLookup) sharedLookup = lookup;
  if (!shared) shared = create();
  return shared;
}

function create() {
  /** child session id → its IMMEDIATE parent. One hop each, exactly as the
   * server reports it; `rootOf` walks the links rather than pre-compressing
   * them, so a hop learned later fixes every descendant at once. */
  /** @type {Map<string, string>} */
  const parents = new Map();
  /** Sessions confirmed to have no parent. Kept apart from `parents` because
   * "is a root" and "we have not asked" must not look alike: an answer we
   * could not get has to be asked again, and one we got must not be. */
  /** @type {Set<string>} */
  const roots = new Set();
  /** The pane's conversation, once one is known. */
  /** @type {string | undefined} */
  let root;
  /** The conversation the user LEFT for none at all (`/new`, task-435): no
   * longer the pane's, and nothing it or its subagents still say may make it
   * the pane's again — with no root, the first-evidence rules below would
   * otherwise bind the pane straight back to it. */
  /** @type {string | undefined} */
  let left;

  /** Record one hop the caller already knows — a `session.created` carrying
   * `parentID` is the server's own word, and needs no round trip. */
  /** @param {string} childID @param {string | undefined} parentID */
  const note = (childID, parentID) => {
    if (childID && parentID) parents.set(childID, parentID);
  };

  /** Walk to the end of the chain. An id with no recorded parent is as far
   * as this index can see; whether that is a root or merely unasked is the
   * caller's question, answered by `classify`. */
  /** @param {string} sessionID */
  const rootOf = (sessionID) => {
    let at = sessionID;
    // Bounded by the map: every step consumes one recorded link, and a link
    // is only ever written for a child, so a cycle cannot outlive the count.
    for (let hops = parents.size; hops > 0 && parents.has(at); hops -= 1) {
      at = parents.get(at) ?? at;
    }
    return at;
  };

  /** Every hop from `sessionID` up to its root, as `[child, parent]` pairs.
   * What a new generation is about to destroy, so a caller that still needs
   * the chain can put it back. */
  /** @param {string} sessionID */
  const chain = (sessionID) => {
    /** @type {Array<[string, string]>} */
    const hops = [];
    let at = sessionID;
    for (let left = parents.size; left > 0 && parents.has(at); left -= 1) {
      const parent = parents.get(at);
      if (!parent) break;
      hops.push([at, parent]);
      at = parent;
    }
    return hops;
  };

  /**
   * Ask the server about one session and record what it says, walking up
   * until the chain reaches something already known.
   *
   * An unanswerable id is recorded NOWHERE, which is what makes the next
   * call ask again instead of inheriting a guess.
   *
   * In flight per id, so two events racing on the same session make one
   * request and get the same answer.
   */
  /** @type {Map<string, Promise<Classification>>} */
  const pending = new Map();
  /** @param {string} sessionID @returns {Promise<Classification>} */
  const ask = (sessionID) => {
    const already = pending.get(sessionID);
    if (already) return already;
    /** @type {Promise<Classification>} */
    const work = (async () => {
      if (!sharedLookup) return "unknown";
      let found;
      try {
        found = await sharedLookup(sessionID);
      } catch {
        return "unknown";
      }
      if (!found) return "unknown";
      const parentID = found.parentID;
      if (!parentID) {
        roots.add(sessionID);
        return "root";
      }
      note(sessionID, parentID);
      // The parent may itself be a subagent this index has never met. One hop
      // is not enough on a pane resumed mid-task, where the whole chain
      // arrives unseen — and stopping early roots the pane in a leaf.
      await classify(parentID);
      return "child";
    })().finally(() => pending.delete(sessionID));
    pending.set(sessionID, work);
    return work;
  };

  /** Whether this session is a subagent's. `"root"` and `"child"` are
   * answers; `"unknown"` means the client could not say, and is remembered
   * nowhere so the next caller asks again. Both callers treat `"unknown"` as
   * a root — a pane bound to nothing is never reachable again — but they do
   * so out loud rather than by having it look like one. */
  /** @param {string} sessionID @returns {Promise<Classification>} */
  const classify = async (sessionID) => {
    if (!sessionID) return "unknown";
    if (roots.has(sessionID)) return "root";
    if (parents.has(sessionID)) {
      // Known to be a child, but its ancestors may not be. Resolving now is
      // what stops `rootOf` stopping at a middle link.
      const top = rootOf(sessionID);
      if (top !== sessionID && !roots.has(top)) await classify(top);
      return "child";
    }
    return ask(sessionID);
  };

  /** Whether two sessions are of one conversation. A subagent that was
   * running before this process began, or before the pane moved to its
   * conversation, was named to nobody here: the server is asked for its
   * parents. One it cannot place is of no other session's conversation. */
  /** @param {string} sessionID @param {string} other */
  const sameConversation = async (sessionID, other) => {
    if (rootOf(sessionID) === rootOf(other)) return true;
    await classify(sessionID);
    return rootOf(sessionID) === rootOf(other);
  };

  return {
    note,
    rootOf,
    chain,
    classify,
    sameConversation,
    get root() {
      return root;
    },
    /**
     * Whether this object has a conversation yet.
     *
     * Asked apart from "is the root empty", because before this is true the
     * pane accepts the first non-child session it sees — a status edge that
     * beats `session.created` should bind the pane rather than strand it. A
     * caller cannot tell an unbound pane from an unfed one by looking at the
     * root alone, and one object serving two components has to be able to say
     * which it is.
     */
    get bound() {
      return root !== undefined;
    },
    /** The conversation the user left for none at all, until the next one. */
    get left() {
      return left;
    },
    /**
     * Take a session as the pane's conversation, KEEPING what is known about
     * its ancestry.
     *
     * For binding through evidence of a descendant: the chain is open at the
     * moment of binding and is this generation's. Clearing it would leave
     * every sibling resolving to itself, failing the root check its events
     * are measured against, and their spend never reaching the pane's total.
     *
     * First answer wins. Two events can both find this unbound and both go
     * away to ask, and the slower one — an unrelated subagent, whose chain
     * takes an extra hop — would otherwise land last and rebind the pane to
     * somebody else's conversation for the life of the process. That happened.
     */
    /** @param {string} sessionID @param {Array<[string, string]>} [keep] */
    bindFromChain(sessionID, keep = []) {
      if (root !== undefined || !sessionID || sessionID === left) return false;
      root = sessionID;
      for (const [child, parent] of keep) note(child, parent);
      return true;
    },
    /**
     * A NEW root conversation — `/new`, or a fresh pane's first session.
     *
     * Its own generation: nothing from the old one rolls up to it, and the
     * old one's child ids answer about a session that has ended. Refused when
     * it is already the current root, because both components see the event that
     * causes it and either may say so.
     */
    /** @param {string} sessionID */
    newGeneration(sessionID) {
      if (!sessionID || root === sessionID) return false;
      parents.clear();
      roots.clear();
      // A session created with no parent IS a root — the evidence the
      // classification would otherwise go back to the client for.
      roots.add(sessionID);
      root = sessionID;
      left = undefined;
      return true;
    },
    /**
     * The user left the pane's conversation for none at all: the pane has no
     * conversation until the next root one begins (`newGeneration`). The
     * ancestry is KEPT — it is what recognises the left session's subagents
     * as its own, and so as not the pane's.
     */
    detach() {
      if (root === undefined) return false;
      left = root;
      root = undefined;
      return true;
    },
    /**
     * Whether a session-scoped event describes the PANE's conversation: the
     * active root itself — never a subagent child, whose going busy or idle
     * is not the pane's turn boundary — and any non-child session before a
     * root is known.
     */
    /** @param {string} sessionID */
    concernsPane(sessionID) {
      if (!sessionID || rootOf(sessionID) !== sessionID) return false;
      if (sessionID === left) return false;
      return root === undefined || sessionID === root;
    },
  };
}

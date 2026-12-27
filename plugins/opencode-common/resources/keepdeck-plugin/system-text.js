// @ts-check
/**
 * KeepDeck's own texts in the system prompt of a conversation on opencode
 * 2.x. They go with each request and are stored in no conversation.
 */

/** @typedef {import("./opencode-v2.js").EventData & { sessionID: string }} RequestEvent */
/** The text for one request, or "" for none.
 * @typedef {(event: RequestEvent) => string | Promise<string>} SystemText */

/** Conversations remembered at once; the one said longest ago goes first. */
const REMEMBERED = 512;

/** The requests that carry a conversation's tools and system prompt. Each has a
 * hook of its own, and a compaction reuses the prompt cache of the requests
 * before it only while their prompts are the same. A title has a hook apart. */
const REQUESTS = ["context", "compaction", "generate"];

/** What each conversation was last told. It stays while the user looks at
 * another one mid-turn or the terminal reconnects: a prompt that changes and
 * changes back costs the whole prompt cache twice. */
export function toldTexts() {
  /** @type {Map<string, string>} */
  const told = new Map();
  return {
    /** @param {string} id */
    get: (id) => told.get(id),
    /** @param {string} id @param {string} text */
    set(id, text) {
      told.delete(id);
      told.set(id, text);
      if (told.size > REMEMBERED) told.delete(told.keys().next().value ?? "");
      return text;
    },
  };
}

/**
 * Add each text to every request, in this order.
 * @param {{ hook: (name: string, handler: (event: import("./opencode-v2.js").EventData) => Promise<void>) => Promise<unknown> }} session
 * @param {SystemText[]} texts
 */
export async function installSystemTexts(session, texts) {
  for (const request of REQUESTS) {
    await session.hook(request, async (event) => {
      const { sessionID } = event ?? {};
      if (!sessionID) return;
      for (const textFor of texts) {
        // opencode fails the turn over a hook that throws.
        const text = await Promise.resolve({ ...event, sessionID }).then(textFor).catch(() => "");
        if (text && Array.isArray(event.system)) event.system = [...event.system, { type: "text", text }];
      }
    });
  }
}

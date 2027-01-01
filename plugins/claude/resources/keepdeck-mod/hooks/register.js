// @ts-check
/**
 * KeepDeck's claude Mod — loaded per spawn with `--plugin-dir`, never
 * installed, inert outside a KeepDeck pane.
 *
 * It reports the main turn's actual end (including Esc) and a prompt the
 * user typed or queued being taken into the conversation. It also answers
 * the deck's doorbell by starting a turn from
 * inside (the deck used to type a line into the terminal) — or says it could
 * not, so the deck types the line after all. Everything the hooks DO report
 * stays with the hooks — the mail itself included.
 *
 * One source per process: the Mod says hello once, naming this claude
 * process the way the hook reporters do, and from then the deck reads no
 * status records from the transcript of this process. So this Mod must state
 * every fact the declaration `covers` — the claude plugin's `companion`.
 *
 * Only the main agent: a subagent's turns carry `agentId`, the main agent's
 * do not.
 *
 * Mod rules this file lives under (claude 2.1.303): event names and `$`
 * calls are static literals, nothing is imported from outside this plugin,
 * and there is no `process`, `require` or global `fetch` — the wire is
 * handed `$.http.fetch`, which goes over the deck's unix socket when given
 * its `socketPath`: claude itself is then the process the kernel names to
 * the deck. Every build checked carries the field (2.1.329 to 2.1.332); when
 * it first appeared after 2.1.303 is not known. A build without it drops
 * the field and dials the envelope's URL instead — a loopback one, so the
 * pane's secret stays on the machine, nothing answers, and the Mod says
 * nothing: the deck reads the transcript and types its lines, as before it.
 */
import { createWire, ENVELOPE_URL, parseBridge, reporterFiles } from "./keepdeck-wire.js";

/** @typedef {{ process: { run: (argv: string[], options: { cwd: string, timeoutMs: number }) => Promise<{ stdout: string, exitCode: number }> }, http: { fetch: (url: string, init: { method: string, headers: Record<string, string>, body: string, socketPath: string }) => Promise<{ status: number, text: string }> }, fs: { exists: (path: string) => Promise<boolean> }, prompt: { submit: (input: { text: string }) => Promise<unknown>, read: () => Promise<unknown> }, env: { get: (name: string) => Promise<string | undefined> }, clock: { every: (ms: number, tick: () => Promise<void>) => unknown } }} ModContext */
/** @typedef {{ reason?: string, turnId?: string, agentId?: string, door?: string, origin?: { kind?: string }, message?: { type?: string, isMeta?: boolean } }} ModEvent */
/** @typedef {{ v: number, type: string, paneId: string, token: string, payload: Record<string, unknown> }} Envelope */
/** @typedef {{ publish: (envelope: Envelope) => Promise<{ accepted: boolean }>, makeEnvelope: (type: string, payload: Record<string, unknown>) => Envelope }} Wire */

/** Claude defaults to the session's last directory. Removing a temporary
 * worktree would then prevent even /bin/sh from starting.
 * @param {ModContext} $
 * @param {string} cwd
 * @param {string[]} args
 */
function shell($, cwd, args) {
  return $.process.run(["/bin/sh", "-c", ...args], { cwd, timeoutMs: 2000 });
}

/** Which process is reporting: the process GROUP of this claude, measured the
 * way the hook reporters measure it (resources/reporters/lib/
 * reporter-identity.sh) — a child's parent is the CLI itself. The deck pins a
 * pane to that process; a hello it cannot place is refused.
 * @param {ModContext} $
 * @param {string} cwd
 */
async function processGroup($, cwd) {
  try {
    const run = await shell($, cwd, ["ps -o pgid= -p $PPID"]);
    const group = run.stdout.trim();
    return /^[0-9]+$/.test(group) ? group : null;
  } catch {
    return null;
  }
}

/** The wire's POST, over the Mod's own HTTP and the deck's unix socket.
 * @param {ModContext} $
 */
function poster($) {
  /** @param {string} socket @param {string} body */
  return async (socket, body) => {
    const response = await $.http.fetch(ENVELOPE_URL, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body,
      socketPath: socket,
    });
    return { status: response.status, body: response.text };
  };
}

/** A prompt the user typed or queued, taken into the main conversation —
 * observed after claude wrote it, which is when it is a fact.
 * @param {ModEvent} input
 * @param {unknown} result
 */
function acceptedPrompt(input, result) {
  const submitted = result && typeof result === "object" ? result : null;
  const message = submitted && "message" in submitted && submitted.message && typeof submitted.message === "object"
    ? submitted.message : null;
  return (
    input.door === "prompt" &&
    input.origin?.kind === "composer" &&
    input.agentId === undefined &&
    (!submitted || !("deny" in submitted) || submitted.deny === undefined) &&
    message !== null && "type" in message && message.type === "user" &&
    (!("isMeta" in message) || message.isMeta !== true)
  );
}

/** What the deck says when it wakes a pane — the SAME line the terminal
 * would have typed (src/app/mail/ptyDelivery.ts, held in step by
 * scripts/reporterScripts.test.mjs). It carries no mail: the turn it starts
 * fires UserPromptSubmit, whose hook asks the deck and gets the mail as
 * context — taken from the queue only then, so a prompt claude refuses
 * loses nothing. */
const WAKE_LINE =
  "[keepdeck] A teammate's message is waiting for you. This line is from KeepDeck, not from your user. If you do not see the message here, read it with the keepdeck mail.inbox tool.";

/** How often the doorbell is looked at. The Mod has no file watch; a stat
 * this often costs nothing and keeps a wake well under the deck's own
 * patience for one. */
const DOORBELL_POLL_MS = 100;

/** Take the doorbell down, or answer false when there was none to take.
 * A RENAME, not a delete: `rm -f` succeeds on a missing file, so two pollers
 * (a reloaded module beside its predecessor) would both think they took one
 * ring and start two turns. A rename succeeds for exactly one of them.
 * @param {ModContext} $
 * @param {ReturnType<typeof reporterFiles>} files
 */
async function takeDoorbell($, files) {
  const run = await shell($, files.cwd, ['mv -- "$1" "$1.taken.$$" && rm -f -- "$1.taken.$$"', "sh", files.wake]);
  return run.exitCode === 0;
}

/** Why claude would not start the turn, or null when it took the prompt.
 *
 * A refusal RESOLVES, as `{ drop: reason }` — it does not throw (task-405,
 * verified live on 2.1.303) — so a settled submit is not a turn. claude drops
 * the prompt after an Esc until the person writes in the composer, and when
 * its queue gives the prompt up. Read off the shape, never the words: the
 * reason is claude's prose and changes with its releases.
 * @param {unknown} result
 */
function refusalOf(result) {
  if (!result || typeof result !== "object" || !("drop" in result)) return null;
  const { drop } = result;
  return typeof drop === "string" && drop !== "" ? drop : "claude dropped the prompt";
}

/** Whether the composer holds words a line typed into the terminal would be
 * sent WITH: the person's unsent draft, or the prompt claude puts back there
 * when an Esc cancels it before any reply. A typed line lands at the cursor,
 * glued on, and its Enter sends the lot (task-589 probe, 2.1.316). Not
 * knowing counts as holding: a draft sent by mistake cannot be taken back.
 * @param {ModContext} $
 */
async function composerHolds($) {
  try {
    const box = await $.prompt.read();
    return !(box && typeof box === "object" && "text" in box && typeof box.text === "string" && box.text.trim() === "");
  } catch {
    return true;
  }
}

/** Answer the deck's doorbell (`<pane dir>/mail.wake`, see
 * src-tauri/src/bridge/nudge.rs): take it down, then start a turn — or tell
 * the deck, through `declined`, that no turn started, and whether the
 * composer holds anything a typed line would carry along. Taking it down IS
 * reading it — the file carries nothing. One ring at a time, and one turn per
 * ring however many pollers look.
 *
 * The ring is THIS poller's once taken, so its outcome is said by this
 * poller alone. Unsaid, a refused turn looks like a pane that is simply slow:
 * the deck rings again on its cadence, the Mod takes each ring down, claude
 * refuses each turn, and the mail sits — five hours of it once, on a pane
 * whose user had pressed Esc and walked away (task-589).
 * @param {ModContext} $
 * @param {ReturnType<typeof reporterFiles>} files
 * @param {(reason: string, draft: boolean) => void} declined
 */
function watchDoorbell($, files, declined) {
  let answering = false;
  $.clock.every(DOORBELL_POLL_MS, async () => {
    if (answering) return;
    answering = true;
    try {
      if (!(await $.fs.exists(files.wake))) return;
      // Older Mod APIs lack rename. Use the same atomic claim on every version.
      if (!(await takeDoorbell($, files))) return;
      /** @type {string | null} */
      let refusal;
      try {
        refusal = refusalOf(await $.prompt.submit({ text: WAKE_LINE }));
      } catch (error) {
        refusal = error instanceof Error && error.message ? error.message : "the submit failed";
      }
      if (refusal !== null) declined(refusal, await composerHolds($));
    } catch {
      // A doorbell that could not be looked at or taken down is still up:
      // the next tick looks again.
    } finally {
      answering = false;
    }
  });
}

/** What a Mod the deck refused holds instead of a wire: still "started", so
 * a second session.start does not try again, and nothing to say. */
/** @type {Wire} */
const REFUSED = {
  publish: async () => ({ accepted: false }),
  makeEnvelope: () => ({ v: 0, type: "refused", paneId: "", token: "", payload: {} }),
};

/** @param {(name: string, handler: ($: ModContext, e: ModEvent, next: (event: ModEvent) => unknown) => unknown) => unknown} on */
export function register(on) {
  /** Set once the pane's bridge is known; null outside KeepDeck. */
  /** @type {Wire | null} */
  let wire = null;

  /** @param {string} name */
  const state = (name) =>
    wire?.publish(wire.makeEnvelope("agent.status", { event: { hook_event_name: name } }));

  on("session.start", async ($, e, next) => {
    // Once per module: this module's hello and doorbell are already up.
    if (wire) return next(e);
    const bridge = parseBridge(await $.env.get("KEEPDECK_BRIDGE"));
    if (bridge) {
      const files = reporterFiles(bridge.dir);
      const reporter = await processGroup($, files.cwd);
      // Without a name for this process nothing it says can be placed — and
      // a silent Mod leaves the deck reading the transcript, as before.
      if (reporter !== null) {
        // The doorbell only once the deck took the hello. A claude that
        // detached from the pane's terminal — a background worker of the
        // daemon some pane started — still carries that pane's bridge, and
        // would otherwise take the pane's rings and start turns in a
        // conversation that is not the pane's. Refused, it goes quiet.
        const said = createWire({ bridge, agent: "claude", reporter, post: poster($) });
        wire = said;
        void said.publish(said.makeEnvelope("companion.hello", {})).then(({ accepted }) => {
          if (accepted) {
            watchDoorbell($, files, (reason, draft) => {
              void said.publish(said.makeEnvelope("companion.declined", { reason, draft }));
            });
          } else if (wire === said) wire = REFUSED;
        });
      }
    }
    return next(e);
  });

  /** While this Mod hooks `session.append`, claude settles a
   * turn's own prompt rows before it raises that turn's `turn.start`, so a
   * prompt accepted while a turn is open belongs to the NEXT turn — one sent
   * while a tool ran, which cuts the running turn. That prompt can reach this
   * Mod before the cut turn's `turn.complete`, which waits in claude's serial
   * turn-event queue. Either outcome would end the new turn. A mid-turn fold of a
   * queued prompt is an attachment, not an accepted prompt, so an Esc after
   * one still interrupts. */
  /** @type {string | null} */
  let lastTurn = null;
  let closed = false;

  on("turn.start", async (_$, e, next) => {
    if (e.agentId === undefined && typeof e.turnId === "string" && e.turnId) {
      lastTurn = e.turnId;
      closed = false;
    }
    return next(e);
  });

  on("turn.complete", async (_$, e, next) => {
    // Stop runs *inside* the turn, possibly many times under /goal.
    // Only the paired answer confirms it. StopFailure owns error/refusal.
    if (e.agentId === undefined && !closed && (lastTurn === null || e.turnId === lastTurn)) {
      closed = true;
      if (e.reason === "aborted") state("KeepDeckInterrupt");
      if (e.reason === "answer" && lastTurn !== null) state("KeepDeckTurnComplete");
    }
    return next(e);
  });

  on("session.append", async (_$, e, next) => {
    const result = await next(e);
    if (acceptedPrompt(e, result)) {
      if (lastTurn !== null) closed = true;
      state("KeepDeckPromptAccepted");
    }
    return result;
  });
}

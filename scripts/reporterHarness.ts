/**
 * A stand-in deck for the reporter suites.
 *
 * The reporters used to be testable by looking in a directory: they wrote a
 * file, and the test read it back. Since the cutoff they post to the deck, so
 * a test that wants to see what a reporter said has to be something a
 * reporter can post TO.
 *
 * Shared rather than copied into each plugin's suite for the reason the
 * reporters themselves are: four copies of one stand-in is four chances for
 * one of them to answer differently from the deck.
 */
import { spawn } from "node:child_process";
import { createServer } from "node:http";
import {
  closeSync,
  mkdtempSync,
  openSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

/** The stand-in deck's own clock, taken before any suite fakes timers or the
 * date: a suite that drives the PLUGIN's clock by hand must still get the
 * deck's replies, and its wait for quiet, on real time. */
const realSetTimeout = globalThis.setTimeout;
const realNow = Date.now.bind(Date);
const realSetImmediate = globalThis.setImmediate;

/** Turns of the event loop with nothing said and nothing asked that count as
 * quiet for a reporter in this process: a post is a few of them from its
 * start to its answer. */
const QUIET_TURNS = 50;

/**
 * Start one. `answer` decides what to reply with, given the envelope just
 * received — default 204, which is what the deck says when a report needs
 * nothing back and is what every non-asking reporter gets.
 *
 * The server runs in the TEST's process, so a reporter must be run with the
 * async `execFile`: a synchronous spawn blocks this event loop, and the
 * request would never be served by the process waiting for it.
 *
 * It answers on a unix socket of its own, as the deck's door does: what a
 * reporter is handed is a socket, and posting there is what it must do.
 */
/** What the stand-in deck answers one envelope with. */
export interface DeckAnswer {
  status: number;
  body?: string;
  /** Hold THIS response open this long, instead of the deck's `holdMs`. */
  holdMs?: number;
  /** Told the moment the response is given, just before it is written:
   * what the sender may do only after it is the sender's to do from then. */
  onGiven?: () => void;
}

export async function startDeck(
  answer: (envelope: any, nth: number) => DeckAnswer | undefined = () => ({
    status: 204,
  }),
  /** How long to hold each response open. Zero by default — only a suite
   * asserting SEND ORDER needs a window wide enough for a second post to
   * appear inside it. */
  holdMs = 0,
) {
  /** Every envelope posted, parsed. Raw text if it would not parse — a
   * reporter emitting malformed JSON is a failure worth SEEING rather than
   * one that disappears into a catch. */
  const envelopes: any[] = [];
  const paths: string[] = [];
  /** The most posts this deck ever had open at once.
   *
   * A reporter that fires without waiting can have two in flight, and then
   * the deck — a thread per connection, here and in the real one — is free to
   * read the second first. So "never more than one" is what ORDER means on
   * this wire: it is the property to assert, not the arrival sequence, which
   * looks right by luck most of the time. */
  let inFlight = 0;
  let maxInFlight = 0;
  const server = createServer((request, response) => {
    inFlight += 1;
    maxInFlight = Math.max(maxInFlight, inFlight);
    paths.push(request.url ?? "");
    let body = "";
    request.setEncoding("utf8");
    request.on("data", (chunk) => (body += chunk));
    request.on("end", () => {
      let parsed;
      try {
        parsed = JSON.parse(body);
      } catch {
        parsed = { unparseable: body };
      }
      envelopes.push(parsed);
      const reply = answer(parsed, envelopes.length) ?? { status: 204 };
      const headers = reply.body
        ? { "content-type": "text/plain; charset=utf-8" }
        : {};
      // Held open briefly on purpose: a sender that queues cannot start the
      // next post inside this window, and one that does not, will.
      realSetTimeout(() => {
        reply.onGiven?.();
        response.writeHead(reply.status, headers);
        response.end(reply.body ?? "");
        inFlight -= 1;
      }, reply.holdMs ?? holdMs);
    });
  });
  // A directory of its own, short: a unix socket's path is at most 104 bytes
  // on macOS, and a test's temp dir is already deep.
  const home = mkdtempSync(join(tmpdir(), "kd-deck-"));
  const socket = join(home, "s");
  await new Promise<void>((resolve) => {
    server.listen(socket, () => resolve());
  });
  return {
    socket,
    /** The paths posted to, in order — the route a reporter names itself. */
    paths,
    envelopes,
    /**
     * Wait until nothing more is arriving — for asserting what WAS reported,
     * and for asserting that nothing was, where there is no count to wait for.
     *
     * Quiet, not a fixed nap. A sender that posts one envelope at a time
     * spends a round trip on each, so a run of them takes as long as it takes;
     * a timer generous enough for the slowest machine is a timer everybody
     * else waits out on every assertion.
     */
    idle: async () => {
      const quietFor = 30;
      const deadline = realNow() + 2000;
      let seen = -1;
      let settledAt = 0;
      for (;;) {
        if (envelopes.length !== seen) {
          seen = envelopes.length;
          settledAt = realNow();
        } else if (realNow() - settledAt >= quietFor) {
          return;
        }
        if (realNow() > deadline) return;
        await new Promise((resolve) => realSetTimeout(resolve, 5));
      }
    },
    /**
     * The same for a reporter that runs in THIS process, without a wait on
     * the clock: whatever it still has to say comes through this event loop,
     * so quiet is counted in its turns. What the reporter does on a timer or
     * a file watcher's word is not on its way yet: wait for that itself.
     */
    settled: async () => {
      let seen = envelopes.length;
      for (let quiet = 0; quiet < QUIET_TURNS; quiet++) {
        await new Promise<void>((resolve) => realSetImmediate(resolve));
        if (inFlight === 0 && envelopes.length === seen) continue;
        seen = envelopes.length;
        quiet = -1;
      }
    },
    /** The most posts open at once over this deck's life. One means the
     * sender waited for each before starting the next. */
    peakInFlight: () => maxInFlight,
    close: () =>
      new Promise((resolve) => {
        server.close((error) => {
          rmSync(home, { recursive: true, force: true });
          resolve(error);
        });
        // A sender in this process keeps its connection for the next post,
        // and one still busy as the server closes would hold it for seconds.
        server.closeAllConnections();
      }),
  };
}

/**
 * Run one reporter against a deck, the way a spawned pane runs it.
 *
 * Stdin comes from a FILE, never a pipe. The scripts check their
 * preconditions and exit BEFORE reading stdin, so a guard that exits first
 * closes the read end under a writing harness and the HARNESS fails with
 * EPIPE although the reporter itself succeeded.
 *
 * `dir` is still handed over because `KEEPDECK_BRIDGE` still carries it — it
 * is where the deck's doorbell lands — but no reporter writes there any more,
 * which is what `leaves nothing behind in the run directory` checks.
 */
export interface RunOptions {
  /** The deck's socket, as KEEPDECK_BRIDGE names it. */
  socket?: string;
  stdin?: string | Buffer;
  args?: string[];
  dir?: string;
  env?: Record<string, string | undefined>;
  armed?: boolean;
  baseEnv?: Record<string, string | undefined>;
}

export function runReporter(
  script: string,
  { socket, stdin = "", args = [], dir, env = {}, armed = true, baseEnv }: RunOptions,
): Promise<{ stdout: string; stderr: string; code: number | null }> {
  const scratch = mkdtempSync(join(tmpdir(), "kd-reporter-run-"));
  const payload = join(scratch, "stdin");
  writeFileSync(payload, stdin);
  const fd = openSync(payload, "r");
  return new Promise((resolve) => {
    // `spawn`, not `execFile`: only spawn honours an explicit `stdio` array,
    // and execFile given one hangs instead of saying so.
    const child = spawn("/bin/sh", [script, ...args], {
      stdio: [fd, "pipe", "pipe"],
      env: ({
        // `baseEnv` for a suite that composes the whole environment itself —
        // HOME isolation, deleted vars — where inheriting this process's
        // would make the assertions machine-dependent.
        ...(baseEnv ?? process.env),
        ...env,
        // `armed: false` is a pane KeepDeck did not spawn. The var is absent
        // rather than empty: an empty one is a different case (a deck that
        // published nothing), and a reporter may tell them apart.
        ...(armed
          ? {
              KEEPDECK_BRIDGE: JSON.stringify({
                v: 3,
                dir: dir ?? scratch,
                pane: "pane-3",
                token: "tok",
                socket,
              }),
            }
          : {}),
      } as NodeJS.ProcessEnv),
    });
    let stdout = "";
    let stderr = "";
    child.stdout?.setEncoding("utf8");
    child.stderr?.setEncoding("utf8");
    child.stdout?.on("data", (chunk: string) => (stdout += chunk));
    child.stderr?.on("data", (chunk: string) => (stderr += chunk));
    child.on("close", (code) => {
      closeSync(fd);
      rmSync(scratch, { recursive: true, force: true });
      resolve({ stdout, stderr, code });
    });
  });
}

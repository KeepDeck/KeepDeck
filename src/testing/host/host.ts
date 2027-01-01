// The page's tests on the real host: the app itself (kd-host, on Tauri's
// test runtime) in a process of its own, with a fresh home per test. The one
// stand-in is the transport — a pipe instead of a window's IPC — behind
// Tauri's own `mockIPC` seam, so the page's `invoke`, `Channel` and `listen`
// run as they are.
import { spawn, type ChildProcessWithoutNullStreams } from "node:child_process";
import { mkdtempSync, readdirSync, realpathSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createInterface } from "node:readline";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, inject } from "vitest";
import { fetchAppInfo } from "../../ipc/app";
import "./build";

/** One line of the pipe or the host's log, with its time since the start. */
export interface TapeLine {
  ms: number;
  way: "page →" | "← host" | "host log" | "page log";
  line: string;
}

/** What to hold: a request by its command before it reaches the host — of
 * those whose line carries `carrying`, with it; the host's reply to a
 * command before it reaches the page; or the first message on a channel
 * that carries `heard` — and, the channel delivering in order, every later
 * one on it with it. A named window event can be held for one delivery. */
export type Hold = { request: string; carrying?: string } | { reply: string } | { heard: string } | { nextEvent: string };

/** Messages held until released, in their order. */
export interface Held {
  /** Settles once a first matching message is held. */
  caught: Promise<void>;
  /** Let everything held go, and hold nothing more. */
  release(): void;
}

/** How the app ends before it is launched again: quit as the person quits
 * it — its sessions stopped, its work left as it stands — or crashed:
 * killed, nothing of it finishing. */
export type Ending = "quit" | "crash";

export interface Host {
  /** The test's own KeepDeck home. */
  home: string;
  /** The process id of the app's current launch. */
  pid(): number;
  /** A folder for the test's workspaces and repositories. */
  work: string;
  /** An independent folder for a second workspace. */
  otherWork: string;
  /** A folder for the worktrees the test's teams are given. */
  trees: string;
  tape: TapeLine[];
  /** Where on the tape the app's current launch begins. */
  launchedAt(): number;
  hold(what: Hold): Held;
  /** Fail every call of `cmd` at the transport — the IPC broken under it,
   * the app never reached — until the answer is called. */
  fail(cmd: string): () => void;
  /** Choose the native menu's item `id`, as the person does: the app takes
   * it in where its menu's events come in. */
  menu(id: string): void;
  /** Wait for `ok` to hold, polling — a question to the app is awaited
   * before the next; fail as "never: `label`" past `ms`. */
  until(label: string, ok: () => boolean | Promise<boolean>, ms?: number): Promise<void>;
  /** Whether the machine's journal holds no operation: nothing it began is
   * still owed. A row that ends on what an operation did on disk — a folder
   * or a branch gone — ends here too: git runs in its own process group, so
   * a command the operation still waits on outlives kd-host's quit and goes
   * on writing into the repository the teardown removes. */
  journalEmpty(): boolean;
  /** End the app as `how` says, and launch it again on the same home and
   * folders — `meanwhile` run while it is down, as what changes on disk
   * between two launches. The page it served is gone with it: start a deck
   * anew. */
  relaunch(how: Ending, meanwhile?: () => void): Promise<void>;
  stop(): Promise<void>;
}

interface Holding {
  what: Hold;
  queued: (() => void)[];
  caught: () => void;
  released: boolean;
}

/** One launch of the app: its process, and when it has exited. */
interface Launch {
  child: ChildProcessWithoutNullStreams;
  exited: Promise<void>;
}

/** The Tauri internals `mockIPC` installs: channel and event callbacks. */
function runCallback(id: number, data: unknown): void {
  const internals: unknown = Reflect.get(globalThis, "__TAURI_INTERNALS__");
  if (typeof internals !== "object" || internals === null || !("runCallback" in internals) || typeof internals.runCallback !== "function") {
    throw new Error("no Tauri internals: mockIPC is not installed");
  }
  Reflect.apply(internals.runCallback, internals, [id, data]);
}

function field(value: object, key: string): unknown {
  return Reflect.get(value, key);
}

function text(value: unknown): string {
  return typeof value === "string" ? value : JSON.stringify(value);
}

/** Every call of `cmd` the page made, from `mark` on the tape, in their
 * order: its id on the pipe, and its arguments. */
function asked(host: Pick<Host, "tape">, cmd: string, mark: number): { id: unknown; args: unknown }[] {
  const calls: { id: unknown; args: unknown }[] = [];
  for (const { way, line } of host.tape.slice(mark)) {
    if (way !== "page →" || !line.includes(`"cmd":"${cmd}"`)) continue;
    const call: unknown = JSON.parse(line);
    if (typeof call === "object" && call !== null && field(call, "cmd") === cmd) calls.push({ id: field(call, "id"), args: field(call, "args") });
  }
  return calls;
}

/** The arguments of every call of `cmd` the page made, from `mark` on the
 * tape, in their order. */
export function callsOf(host: Pick<Host, "tape">, cmd: string, mark = 0): unknown[] {
  return asked(host, cmd, mark).map(({ args }) => args);
}

/** The app's answer to the call `id` on the pipe, as its line says it —
 * null while it has not answered. */
function answerTo(host: Pick<Host, "tape">, id: unknown): object | null {
  if (typeof id !== "number") return null;
  // The pipe sends two fields. Serde can put the id after the error.
  // Check either end before parsing potentially large channel messages.
  const first = `{"id":${id},`;
  const last = `,"id":${id}}`;
  for (const { way, line } of host.tape) {
    if (way !== "← host" || (!line.startsWith(first) && !line.endsWith(last))) continue;
    const reply: unknown = JSON.parse(line);
    if (typeof reply === "object" && reply !== null && field(reply, "id") === id
      && ("ok" in reply || "error" in reply)) return reply;
  }
  return null;
}

type SettledCall = { args: unknown; ok: unknown } | { args: unknown; error: unknown };

/** Match each answered request with its outcome by pipe id, in call order. */
export function settledCalls(host: Pick<Host, "tape">, cmd: string, mark = 0): SettledCall[] {
  return asked(host, cmd, mark).flatMap<SettledCall>(({ id, args }) => {
    const reply = answerTo(host, id);
    if (reply === null) return [];
    return "error" in reply ? [{ args, error: reply.error }] : [{ args, ok: field(reply, "ok") }];
  });
}

/** Arguments of all answered calls, including those the app rejected. */
export function repliedTo(host: Pick<Host, "tape">, cmd: string, mark = 0): unknown[] {
  return settledCalls(host, cmd, mark).map(({ args }) => args);
}

/** What the app carried out each call of `cmd` from `mark` on with, in the
 * order they were made — the value of each it has answered, and not
 * failed. */
export function answersTo(host: Pick<Host, "tape">, cmd: string, mark = 0): unknown[] {
  return settledCalls(host, cmd, mark).flatMap(reply => "ok" in reply ? [reply.ok] : []);
}

/** The id of the first machine command of `kind` the page heard, as the
 * page sends it back with its answer. */
export function commandId(host: Pick<Host, "tape">, kind: string): string {
  for (const { way, line } of host.tape) {
    if (way !== "← host" || !line.includes(`"kind":"${kind}"`)) continue;
    const commands: unknown = Reflect.get(Reflect.get(Reflect.get(Reflect.get(JSON.parse(line), "message"), "versioned"), "snapshot"), "commands");
    if (!Array.isArray(commands)) continue;
    const due: unknown = commands.find((entry: unknown) => typeof entry === "object" && entry !== null && JSON.stringify(Reflect.get(entry, "cmd")).includes(`"kind":"${kind}"`));
    if (typeof due === "object" && due !== null) return JSON.stringify(Reflect.get(due, "id"));
  }
  throw new Error(`no ${kind} command was heard`);
}

/** The machine's commands in a line the page heard — none in a line that
 * is not its snapshot. */
function commandsIn(line: string): unknown[] {
  let at: unknown = JSON.parse(line);
  for (const key of ["message", "versioned", "snapshot", "commands"]) at = typeof at === "object" && at !== null ? field(at, key) : undefined;
  return Array.isArray(at) ? at : [];
}

/** Every machine command of `kind` the page heard from `mark` on, with
 * its id, once each — a command stays in each snapshot until it is
 * answered — in the order they first came. */
export function commandsHeardById(host: Pick<Host, "tape">, kind: string, mark = 0): { id: unknown; cmd: object }[] {
  const heard = new Map<string, { id: unknown; cmd: object }>();
  for (const { way, line } of host.tape.slice(mark)) {
    if (way !== "← host" || !line.includes(`"kind":"${kind}"`)) continue;
    for (const entry of commandsIn(line)) {
      if (typeof entry !== "object" || entry === null) continue;
      const id = field(entry, "id");
      const cmd = field(entry, "cmd");
      if (typeof cmd === "object" && cmd !== null && field(cmd, "kind") === kind) heard.set(JSON.stringify(id), { id, cmd });
    }
  }
  return [...heard.values()];
}

/** Every second measure of a pane's start the page heard from `mark` on —
 * one taken with the permit in hand — with its id. */
export function afterMeasuresHeard(host: Pick<Host, "tape">, mark = 0): { id: unknown; cmd: object }[] {
  return commandsHeardById(host, "measure", mark).filter(({ cmd }) => {
    const pass = field(cmd, "pass");
    return typeof pass === "object" && pass !== null && field(pass, "kind") === "after";
  });
}

/** Every machine command of `kind` the page heard from `mark` on, once
 * each, in the order they first came. */
export function commandsHeard(host: Pick<Host, "tape">, kind: string, mark = 0): unknown[] {
  return commandsHeardById(host, kind, mark).map(({ cmd }) => cmd);
}

/** What the page answered the machine's command `id` with, from `mark` on
 * — undefined while it has not. */
export function outcomeOf(host: Pick<Host, "tape">, id: unknown, mark = 0): unknown {
  const said = JSON.stringify(id);
  const applied = callsOf(host, "lifecycle_applied", mark).find((args) => typeof args === "object" && args !== null && JSON.stringify(field(args, "id")) === said);
  return typeof applied === "object" && applied !== null ? field(applied, "outcome") : undefined;
}

/** The lines of the page's own log that carry `text`, from `mark` on the
 * tape, in order. A line says what its writer had done by then: what the
 * writer does after it, and what waits its turn elsewhere, may still come. */
export function pageLogged(host: Pick<Host, "tape">, text: string, mark = 0): string[] {
  return host.tape.slice(mark).flatMap(({ way, line }) => (way === "page log" && line.includes(text) ? [line] : []));
}

/** The channel a `pty_open` of the page's, its `args` as `callsOf` reads
 * them, hears its process on. */
export function channelOf(args: unknown): string {
  const channel = typeof args === "object" && args !== null ? field(args, "onEvent") : undefined;
  return String(channel).replace("__CHANNEL__:", "");
}

/** Where on the tape `channel` told the page, in the app's current launch,
 * that its process exited; -1 before. */
export function exitOn(host: Pick<Host, "tape" | "launchedAt">, channel: string): number {
  const from = host.launchedAt();
  const at = host.tape.slice(from).findIndex(({ way, line }) => way === "← host" && line.startsWith(`{"channel":${channel},`) && line.includes('"type":"exit"'));
  return at < 0 ? -1 : from + at;
}

/** One question of the page's to the app, answered: whatever the page had
 * begun and carries on without waiting — in the same turn, or in promises
 * already settled — is done, and what it asked of the app for it is on the
 * tape. Still on their way may be the app's answers to calls made before,
 * as it answers in no order; what the app tells the page by itself; a
 * timer; and whatever waits on any of these. */
export async function roundTrip(): Promise<void> {
  await fetchAppInfo();
}

/** How long a quit has to end the app before it is killed — a little more
 * than its sessions' own stop. */
const QUIT_WAIT_MS = 10_000;

/** What a removal left in `folder`: the late writer's own files, named. */
function leftIn(folder: string): string {
  try {
    return readdirSync(folder, { recursive: true }).slice(0, 20).join(", ") || "nothing";
  } catch (error) {
    return `unreadable (${String(error)})`;
  }
}

/** How long a test's app waits, where a test says it. */
export interface HostOptions {
  /** How long an agent asked to stop is given before it is killed: for a
   * test of one that never stops by itself, which waits it out. Too short
   * for the others — on a loaded machine a polite stop would become a kill. */
  stopGraceMs?: number;
}

/** Start the host on a fresh home and wait until the app's setup has run. */
export async function startHost({ stopGraceMs }: HostOptions = {}): Promise<Host> {
  if (typeof Reflect.get(globalThis, "window") === "undefined") Reflect.set(globalThis, "window", globalThis);
  const home = realpathSync(mkdtempSync(join(tmpdir(), "kd-host-home-")));
  const work = realpathSync(mkdtempSync(join(tmpdir(), "kd-host-work-")));
  const otherWork = realpathSync(mkdtempSync(join(tmpdir(), "kd-host-work-")));
  const trees = realpathSync(mkdtempSync(join(tmpdir(), "kd-host-trees-")));
  const started = performance.now();
  const tape: TapeLine[] = [];
  const note = (way: TapeLine["way"], line: string) => tape.push({ ms: Math.round(performance.now() - started), way, line });
  const replies = new Map<number, { cmd: string; settle(reply: object): void }>();
  const listeners = new Map<string, number[]>();
  const holdings: Holding[] = [];
  let nextId = 0;
  let nextEvent = 0;
  let launchedAt = 0;
  /** Whether the app is up to be written to: not between an end and the
   * launch after it. */
  let running = false;
  /** The commands whose calls fail at the transport, as an IPC that broke
   * fails them. */
  const failing = new Set<string>();

  /** Write a line to the app, if it is up; whether it was. */
  function write(line: string): boolean {
    if (!running) return false;
    current.child.stdin.write(`${line}\n`);
    return true;
  }

  /** Run `go` now, or queue it on the first holding it matches. */
  function through(matches: (what: Hold) => boolean, go: () => void): void {
    const holding = holdings.find((candidate) => !candidate.released &&
      (!("nextEvent" in candidate.what) || candidate.queued.length === 0) && matches(candidate.what));
    if (!holding) return go();
    holding.queued.push(go);
    holding.caught();
  }

  /** Launch the app on the test's home, and wait until its setup has run. */
  async function launch(): Promise<Launch> {
    launchedAt = tape.length;
    // Its window is settled at once: the app's own wait for quiet would hold
    // up every deck, which is up only in a settled window. And it reads a
    // session's file again soon, not every two seconds.
    const waits = ["--window-quiet-ms", "0", "--tail-poll-ms", "50", ...(stopGraceMs === undefined ? [] : ["--stop-grace-ms", String(stopGraceMs)])];
    // With no login shell to ask, the app looks programs up on this
    // process's own PATH: it would run the person's shell, with all its
    // startup files, once a launch.
    const { SHELL: _, ...env } = process.env;
    const child = spawn(inject("hostBinary"), waits, { env: { ...env, KEEPDECK_HOME: home }, stdio: ["pipe", "pipe", "pipe"] });
    const exited = new Promise<void>((resolve) => child.once("exit", () => resolve()));
    // A pipe to a process killed under it breaks: said on the tape, not
    // thrown into the test.
    child.stdin.on("error", (error) => note("host log", `the pipe to the app broke: ${String(error)}`));
    let readySignal = () => {};
    const ready = new Promise<void>((resolve) => (readySignal = resolve));
    createInterface({ input: child.stderr }).on("line", (line) => note("host log", line));
    createInterface({ input: child.stdout }).on("line", (line) => {
      note("← host", line);
      let said: unknown;
      try {
        said = JSON.parse(line);
      } catch (error) {
        // A kill ends the app wherever it is, mid-line included: the last
        // line it cut is no message. Any other line that does not read is
        // the wire broken.
        if (child.killed && child.stdout.readableEnded) return;
        throw error;
      }
      if (typeof said !== "object" || said === null) return;
      if (field(said, "ready") === true) return readySignal();
      const channel = field(said, "channel");
      if (typeof channel === "number") {
        return through(
          (what) => "heard" in what && line.includes(what.heard),
          () => runCallback(channel, { index: field(said, "index"), message: field(said, "message") }),
        );
      }
      const event = field(said, "event");
      if (typeof event === "string") {
        const handlers = [...(listeners.get(event) ?? [])];
        return through(
          (what) => "nextEvent" in what && what.nextEvent === event,
          () => {
            for (const handler of handlers) runCallback(handler, { event, payload: field(said, "payload"), id: ++nextEvent });
          },
        );
      }
      const id = field(said, "id");
      if (typeof id !== "number") return;
      const waiting = replies.get(id);
      if (!waiting) return;
      replies.delete(id);
      through((what) => "reply" in what && what.reply === waiting.cmd, () => waiting.settle(said));
    });
    const failed = new Promise<never>((_, reject) => child.once("error", reject));
    await Promise.race([ready, failed, exited.then(() => Promise.reject(new Error(`kd-host exited before it was ready:\n${tapeText(tape)}`)))]);
    running = true;
    return { child, exited };
  }

  /** End the current launch as `how` says; whether it ended in time. */
  async function end(how: Ending): Promise<boolean> {
    running = false;
    // What was held for this launch goes with it, unsent.
    for (const holding of holdings.splice(0)) {
      holding.released = true;
      holding.queued.length = 0;
    }
    if (how === "crash") {
      current.child.kill("SIGKILL");
      await current.exited;
      return true;
    }
    current.child.stdin.end();
    const ended = await Promise.race([current.exited.then(() => true), new Promise<boolean>((resolve) => setTimeout(() => resolve(false), QUIT_WAIT_MS))]);
    if (!ended) current.child.kill("SIGKILL");
    return ended;
  }

  let current = await launch();

  mockIPC((cmd, args) => {
    const payload: Record<string, unknown> = typeof args === "object" && args !== null && !Array.isArray(args) ? { ...args } : {};
    // The event plugin: the page's own listen names the event, and the host
    // is asked to forward it — no list of event names is kept anywhere.
    // On the tape as the page asks them: what it listens to, and lets go of.
    if (cmd === "plugin:event|listen" || cmd === "plugin:event|unlisten") note("page →", JSON.stringify({ cmd, args: payload }));
    if (cmd === "plugin:event|listen") {
      const event = text(payload.event);
      const handler = Number(payload.handler);
      if (!listeners.has(event)) {
        const line = JSON.stringify({ watch: event });
        note("page →", line);
        write(line);
      }
      listeners.set(event, [...(listeners.get(event) ?? []), handler]);
      return Promise.resolve(handler);
    }
    if (cmd === "plugin:event|unlisten") {
      const event = text(payload.event);
      listeners.set(event, (listeners.get(event) ?? []).filter((handler) => handler !== Number(payload.eventId)));
      return Promise.resolve();
    }
    // The page's log goes on the tape.
    if (cmd.startsWith("plugin:log|")) {
      note("page log", text(payload.message));
      return Promise.resolve();
    }
    // The window shell's plugins (dialogs, the clipboard, the updater) have
    // no window here: said as a refusal, never answered as if they did.
    if (cmd.startsWith("plugin:")) return Promise.reject(new Error(`no window shell in the host: ${cmd}`));
    if (failing.has(cmd)) {
      note("page →", JSON.stringify({ cmd, failed: "the IPC failed" }));
      return Promise.reject(new Error(`the IPC failed: ${cmd}`));
    }
    return new Promise((resolve, reject) => {
      const id = ++nextId;
      replies.set(id, {
        cmd,
        settle: (reply) => ("error" in reply ? reject(field(reply, "error")) : resolve(field(reply, "ok"))),
      });
      // JSON.stringify writes a Channel as "__CHANNEL__:<id>", as Tauri's IPC does.
      const line = JSON.stringify({ id, cmd, args: payload });
      through(
        (what) => "request" in what && what.request === cmd && line.includes(what.carrying ?? ""),
        () => {
          note("page →", line);
          // An app that is down answers nothing: said as the failure it is.
          if (!write(line)) {
            replies.delete(id);
            reject(new Error(`the app is not running: ${cmd}`));
          }
        },
      );
    });
  });

  return {
    home,
    pid: () => current.child.pid ?? -1,
    work,
    otherWork,
    trees,
    tape,
    launchedAt: () => launchedAt,
    journalEmpty: () => readdirSync(join(home, "lifecycle")).every((name) => !name.startsWith("op-")),
    hold(what) {
      let caught = () => {};
      const holding: Holding = { what, queued: [], caught: () => caught(), released: false };
      const promise = new Promise<void>((resolve) => (caught = resolve));
      holdings.push(holding);
      return {
        caught: promise,
        release() {
          holding.released = true;
          for (const go of holding.queued.splice(0)) go();
        },
      };
    },
    fail(cmd) {
      failing.add(cmd);
      return () => failing.delete(cmd);
    },
    menu(id) {
      const line = JSON.stringify({ menu: id });
      note("page →", line);
      if (!write(line)) throw new Error(`the app is not running: menu ${id}`);
    },
    async until(label, ok, ms = 5000) {
      const start = performance.now();
      while (!(await ok())) {
        if (performance.now() - start > ms) throw new Error(`never: ${label}`);
        await new Promise((resolve) => setTimeout(resolve, 5));
      }
    },
    async relaunch(how, meanwhile) {
      if (!(await end(how))) throw new Error(`kd-host did not quit within ${QUIT_WAIT_MS} ms`);
      meanwhile?.();
      // The page that heard the old launch is gone: nothing it waited on or
      // listened for carries over.
      replies.clear();
      listeners.clear();
      note("host log", `— ${how === "crash" ? "crashed" : "quit"}; launched again on the same home —`);
      current = await launch();
    },
    async stop() {
      const ended = await end("quit");
      clearMocks();
      const unremoved = [home, work, otherWork, trees].flatMap((folder) => {
        try {
          rmSync(folder, { recursive: true, force: true });
          return [];
        } catch (error) {
          return [`${String(error)}; still in it: ${leftIn(folder)}`];
        }
      });
      // Whether the app had ended comes first: a folder written to under a
      // live app is that, not a late writer.
      if (!ended) throw new Error([`kd-host did not end within ${QUIT_WAIT_MS} ms of its pipe closing`, ...unremoved].join("\n"));
      if (unremoved.length > 0) throw new Error(["something wrote into a test folder after kd-host had ended:", ...unremoved].join("\n"));
    },
  };
}

/** The tape, one line each, as a failed test prints it. */
export function tapeText(tape: TapeLine[]): string {
  return tape.map(({ ms, way, line }) => `${String(ms).padStart(6)} ms  ${way.padEnd(8)}  ${line}`).join("\n");
}

/** A fresh host for each test of the calling file, stopped after it; a
 * failed test prints the host's tape. */
export function useHost(options?: HostOptions): () => Host {
  let host: Host | null = null;
  beforeEach(async () => {
    host = await startHost(options);
  });
  afterEach(async (context) => {
    const ended = host;
    host = null;
    if (!ended) return;
    if (context.task.result?.state === "fail") console.log(`the host's tape:\n${tapeText(ended.tape)}`);
    await ended.stop();
  });
  return () => {
    if (!host) throw new Error("no host: useHost's host lives inside a test");
    return host;
  };
}

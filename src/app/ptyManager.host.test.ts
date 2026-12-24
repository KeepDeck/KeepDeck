// @vitest-environment happy-dom
import { join } from "node:path";
import { afterEach, describe, expect, it } from "vitest";
import type { PaneSink, PaneSpawnSpec, PtyManager } from "./ptyManager";
import { bytesFromBase64 } from "../domain/terminal/base64";
import { answersTo, callsOf, channelOf, exitOn, pageLogged, roundTrip, useHost } from "../testing/host/host";
import { startDeck, type Deck } from "../testing/host/deck";
import { claimTerminals, hex, paneShell } from "../testing/host/terminals";

/**
 * The page's session registry over the app's own sessions machine: a real
 * process in a real PTY behind every pane id, started on a lease the machine
 * grants. What the registry owes the views attached to a pane — readiness,
 * the launch, a death, a failed spawn — and what it owes the processes: one spawn per identity, a close that
 * stops and silences, writes landing one at a time in order — and their
 * terminals: every close lets its session's terminal go, and nothing else
 * does.
 */
describe("the page's session registry, on the host", () => {
  const host = useHost();
  let deck: Deck | null = null;

  afterEach(() => {
    deck?.dispose();
    deck = null;
  });


  /** A deck with a workspace to lease launches in, and a registry of its own. */
  async function rig() {
    const d = (deck = await startDeck(host()));
    await d.workspaceUp();
    return { d, registry: d.sessionRegistry() };
  }

  /** A view's ears: what it heard, in order, and the words of each failed
   * spawn it was told of. A throwing view throws on hearing the launch. */
  function view(opts: { throwing?: boolean } = {}) {
    const heard: string[] = [];
    const failures: string[] = [];
    const sink: PaneSink = {
      onExit: (code, replayed) => heard.push(`exit ${String(code)}${replayed ? ", replayed" : ""}`),
      onSpawnError(message, replayed) {
        heard.push(`spawn error${replayed ? ", replayed" : ""}`);
        failures.push(message);
      },
      onReady: () => heard.push("ready"),
      onLaunched() {
        heard.push("launched");
        if (opts.throwing) throw new Error("the view broke");
      },
    };
    return { sink, heard, failures };
  }

  /** What the processes printed, as text in the order the host sent it down
   * their channels: a Bytes session's output reaches the page, and no view. */
  const output = () =>
    host()
      .tape.flatMap(({ way, line }) => {
        if (way !== "← host" || !line.includes('"type":"output"')) return [];
        const said: unknown = JSON.parse(line);
        const message: unknown = typeof said === "object" && said !== null ? Reflect.get(said, "message") : undefined;
        const data: unknown = typeof message === "object" && message !== null ? Reflect.get(message, "data") : undefined;
        return typeof data === "string" ? [new TextDecoder().decode(bytesFromBase64(data))] : [];
      })
      .join("");

  /** Whether a process printed `said` as a line of its own — not the
   * terminal echoing the cue that asked for it (`say …`). The echo's line
   * end comes first, so the line printed opens with it. */
  const printed = (said: string) => output().includes(`\n${said}\r`);

  const opens = () => callsOf(host(), "pty_open");
  const stops = () => callsOf(host(), "pty_stop");
  /** What the page wrote to the processes, each write as text, in order. */
  const written = () =>
    callsOf(host(), "pty_write").map((args) => {
      const data: unknown = typeof args === "object" && args !== null ? Reflect.get(args, "data") : undefined;
      return Array.isArray(data) && data.every((byte) => typeof byte === "number") ? new TextDecoder().decode(Uint8Array.from(data)) : "";
    });
  const logged = (line: string) => pageLogged(host(), line).length;
  const stateOf = (registry: PtyManager, id: string) => registry.state(id).kind;
  const until = (label: string, ok: () => boolean) => host().until(label, ok, 15_000);
  /** Start the stub program as `id`, on a lease the machine grants now. */
  const start = async (d: Deck, registry: PtyManager, id: string, silent = false) => registry.acquire(id, d.stubProcess(silent), await d.leaseLaunch());
  const startLive = async (d: Deck, registry: PtyManager, id: string, silent = false) => {
    await start(d, registry, id, silent);
    await until(`${id} is live`, () => stateOf(registry, id) === "live");
  };
  /** Type a cue into the process's terminal. */
  const cue = (registry: PtyManager, id: string, line: string) => registry.write(id, `${line}\r`);
  /** The same program under another identity — its command another path to
   * it — as a pane moved elsewhere gets. */
  const anotherIdentity = (spec: PaneSpawnSpec): PaneSpawnSpec => ({ ...spec, command: "/usr/bin/env", args: [spec.command ?? "", ...(spec.args ?? [])] });

  describe("acquiring a pane", () => {
    it("spends the lease it was handed at the spawn door — the permit, and the owner it names", async () => {
      const { d, registry } = await rig();
      const launch = await d.leaseLaunch();
      registry.acquire("t-1", d.stubProcess(), launch);
      await until("it is live", () => stateOf(registry, "t-1") === "live");
      expect(opens()).toEqual([expect.objectContaining({ permit: launch.permit, owner: launch.owner })]);
    });

    it("spawns once for a double acquire with the same identity", async () => {
      const { d, registry } = await rig();
      const launch = await d.leaseLaunch();
      registry.acquire("t-1", d.stubProcess(), launch);
      registry.acquire("t-1", d.stubProcess(), launch);
      await until("it is live", () => stateOf(registry, "t-1") === "live");
      registry.acquire("t-1", d.stubProcess(), launch);
      await roundTrip();
      expect(opens()).toHaveLength(1);
    });

    it("does not respawn an exited session on re-acquire: a restart is asked for", async () => {
      const { d, registry } = await rig();
      await startLive(d, registry, "t-1");
      cue(registry, "t-1", "exit 0");
      await until("it exited", () => stateOf(registry, "t-1") === "exited");
      await start(d, registry, "t-1");
      await roundTrip();
      expect(opens()).toHaveLength(1);
      expect(stateOf(registry, "t-1")).toBe("exited");
    });

    it("respawns exactly once after a close, and the retired run reaches no view of the new one", async () => {
      const { d, registry } = await rig();
      await startLive(d, registry, "t-1");
      const first = view();
      registry.attach("t-1", first.sink);
      // The retired run's own end comes after its close: it reaches no view,
      // the one that showed it or the one shown the next run.
      const closing = registry.close("t-1");
      await start(d, registry, "t-1");
      const restarted = view();
      registry.attach("t-1", restarted.sink);
      await closing;
      await until("the new one is live", () => stateOf(registry, "t-1") === "live");
      cue(registry, "t-1", "say the second run");
      await until("the new run takes the write", () => printed("the second run"));
      expect(opens()).toHaveLength(2);
      expect([...first.heard, ...restarted.heard].filter((event) => event.startsWith("exit"))).toEqual([]);
      expect(stateOf(registry, "t-1")).toBe("live");
    });

    it("stops the old session and spawns again when the identity changes", async () => {
      const { d, registry } = await rig();
      await startLive(d, registry, "t-1");
      registry.acquire("t-1", anotherIdentity(d.stubProcess()), await d.leaseLaunch());
      await until("the new one is live", () => opens().length === 2 && stateOf(registry, "t-1") === "live");
      expect(stops()).toHaveLength(1);
      expect(opens()[1]).toMatchObject({ spec: expect.objectContaining({ command: "/usr/bin/env" }) });
    });
  });

  describe("attaching a view", () => {
    it("announces readiness when the spawn resolves, and again to a view attached late", async () => {
      const { d, registry } = await rig();
      await start(d, registry, "t-1");
      const early = view();
      registry.attach("t-1", early.sink);
      expect(early.heard).not.toContain("ready");
      await until("it is live", () => stateOf(registry, "t-1") === "live");
      expect(early.heard.filter((event) => event === "ready")).toHaveLength(1);
      const late = view();
      registry.attach("t-1", late.sink);
      expect(late.heard.filter((event) => event === "ready")).toHaveLength(1);
    });

    it("takes a view that arrives before the session, and feeds it from the first event", async () => {
      // The view mounts when the deck renders it; the process starts when the
      // orchestrator decides it should. Neither waits for the other.
      const { d, registry } = await rig();
      const first = view();
      registry.attach("t-1", first.sink);
      await start(d, registry, "t-1", true);
      await until("it is ready", () => first.heard.includes("ready"));
      cue(registry, "t-1", "say from the first event");
      await until("the view hears it launched", () => first.heard.includes("launched"));
      expect(first.heard.filter((event) => event === "launched")).toHaveLength(1);
    });

    it("keeps the view across a session replaced under it", async () => {
      // A restart closes the process and spawns another into the same pane;
      // its terminal is not remounted for that.
      const { d, registry } = await rig();
      await start(d, registry, "t-1");
      const kept = view();
      registry.attach("t-1", kept.sink);
      await registry.close("t-1");
      await startLive(d, registry, "t-1");
      cue(registry, "t-1", "exit 6");
      await until("the kept view hears the replacement end", () => kept.heard.includes("exit 6"));
    });

    it("hands a death nobody heard to its first view as it happened, and to later views as replayed", async () => {
      const { d, registry } = await rig();
      await startLive(d, registry, "t-1");
      await until("it printed", () => registry.isLaunched("t-1"));
      cue(registry, "t-1", "exit 1");
      await until("it exited", () => stateOf(registry, "t-1") === "exited");
      const first = view();
      registry.attach("t-1", first.sink);
      expect(first.heard).toContain("exit 1");
      const second = view();
      registry.attach("t-1", second.sink);
      expect(second.heard).toContain("exit 1, replayed");
    });

    it("tells the death it saw apart from its re-announcements to a view mounted again", async () => {
      const { d, registry } = await rig();
      const seen = view();
      await start(d, registry, "t-1");
      registry.attach("t-1", seen.sink);
      await until("it is live", () => stateOf(registry, "t-1") === "live");
      cue(registry, "t-1", "exit 137");
      await until("the view saw it die", () => seen.heard.includes("exit 137"));
      // Mounted again over the same exited pane: the entry is reused, and
      // the death re-announced as a replay — once.
      await start(d, registry, "t-1");
      const remounted = view();
      registry.attach("t-1", remounted.sink);
      expect(remounted.heard.filter((event) => event.startsWith("exit"))).toEqual(["exit 137, replayed"]);
    });

    it("tells the views attached of a spawn that failed — as it happened once, replayed after", async () => {
      const { d, registry } = await rig();
      registry.acquire("t-1", { ...d.stubProcess(), command: join(host().work, "no-such-cli") }, await d.leaseLaunch());
      const attached = view();
      registry.attach("t-1", attached.sink);
      await until("the view is told", () => attached.heard.includes("spawn error"));
      // In the host's own words: what could not start, and why.
      expect(attached.failures).toEqual([expect.stringMatching(/no-such-cli.*ENOENT/)]);
      const late = view();
      registry.attach("t-1", late.sink);
      expect(late.heard).toContain("spawn error, replayed");
      expect(late.failures).toEqual(attached.failures);
    });

    it("hands a spawn failure nobody heard to its first view as it happened", async () => {
      const { d, registry } = await rig();
      registry.acquire("t-1", { ...d.stubProcess(), command: join(host().work, "no-such-cli") }, await d.leaseLaunch());
      await until("it failed", () => stateOf(registry, "t-1") === "failed");
      const first = view();
      registry.attach("t-1", first.sink);
      expect(first.heard).toContain("spawn error");
      expect(first.failures).toEqual([expect.stringMatching(/no-such-cli.*ENOENT/)]);
      const second = view();
      registry.attach("t-1", second.sink);
      expect(second.heard).toContain("spawn error, replayed");
      expect(second.failures).toEqual(first.failures);
    });

    it("keeps the newer view when an older one detaches after it attached — StrictMode's order", async () => {
      const { d, registry } = await rig();
      await startLive(d, registry, "t-1");
      const older = view();
      const detachOlder = registry.attach("t-1", older.sink);
      const newer = view();
      registry.attach("t-1", newer.sink);
      detachOlder();
      cue(registry, "t-1", "exit 2");
      await until("the newer view hears it end", () => newer.heard.includes("exit 2"));
      expect(older.heard.filter((event) => event.startsWith("exit"))).toEqual([]);
    });
  });

  describe("its startup on the log", () => {
    it("says the spawn resolved once, and only once it has", async () => {
      const { d, registry } = await rig();
      const opening = host().hold({ reply: "pty_open" });
      await start(d, registry, "t-1");
      await opening.caught;
      await roundTrip();
      expect(logged("t-1: spawn resolved")).toBe(0);
      opening.release();
      await until("it resolved", () => stateOf(registry, "t-1") === "live");
      await until("the log says so", () => logged("t-1: spawn resolved") === 1);
      await roundTrip();
      expect(logged("t-1: spawn resolved")).toBe(1);
    });

    it("says the first output once, not once per chunk, and never what it was", async () => {
      const { d, registry } = await rig();
      await startLive(d, registry, "t-1");
      await until("it printed", () => registry.isLaunched("t-1"));
      cue(registry, "t-1", "say more after the first");
      await until("more printed", () => printed("more after the first"));
      expect(logged("t-1: first output")).toBe(1);
      expect(logged("stub: ready")).toBe(0);
    });
  });

  describe("the launch", () => {
    it("is said on the first output only, and the pane counts as launched", async () => {
      const { d, registry } = await rig();
      const attached = view();
      await start(d, registry, "t-1", true);
      registry.attach("t-1", attached.sink);
      await until("it is live", () => stateOf(registry, "t-1") === "live");
      expect(registry.isLaunched("t-1")).toBe(false);
      cue(registry, "t-1", "say one");
      cue(registry, "t-1", "say two");
      await until("both printed", () => printed("two"));
      expect(attached.heard.filter((event) => event === "launched")).toHaveLength(1);
      expect(registry.isLaunched("t-1")).toBe(true);
    });

    it("counts the pane launched even when its view throws on hearing it", async () => {
      const { d, registry } = await rig();
      const broken = view({ throwing: true });
      await start(d, registry, "t-1", true);
      registry.attach("t-1", broken.sink);
      await until("it is live", () => stateOf(registry, "t-1") === "live");
      cue(registry, "t-1", "say into a broken view");
      await until("it launched", () => registry.isLaunched("t-1"));
      expect(broken.heard.filter((event) => event === "launched")).toHaveLength(1);
      await until("the log says the view threw", () => logged("onLaunched threw") > 0);
    });

    it("is not said before any output: a spawned terminal has not painted yet", async () => {
      const { d, registry } = await rig();
      const attached = view();
      await start(d, registry, "t-1", true);
      registry.attach("t-1", attached.sink);
      await until("it is ready", () => attached.heard.includes("ready"));
      await roundTrip();
      expect(attached.heard).not.toContain("launched");
      expect(registry.isLaunched("t-1")).toBe(false);
      // Nor to a view attached to it live, before it has painted.
      const late = view();
      registry.attach("t-1", late.sink);
      expect(late.heard).toEqual(["ready"]);
    });

    it("is told a view attached late at once, so it opens without the overlay", async () => {
      const { d, registry } = await rig();
      await startLive(d, registry, "t-1");
      await until("it printed", () => registry.isLaunched("t-1"));
      const late = view();
      registry.attach("t-1", late.sink);
      expect(late.heard).toEqual(["ready", "launched"]);
    });

    it("is forgotten when the identity changes: the new session shows its own overlay", async () => {
      const { d, registry } = await rig();
      await start(d, registry, "t-1");
      await until("it printed", () => registry.isLaunched("t-1"));
      registry.acquire("t-1", anotherIdentity(d.stubProcess(true)), await d.leaseLaunch());
      expect(registry.isLaunched("t-1")).toBe(false);
    });

    it("is never said for an unknown pane or a closed one", async () => {
      const { d, registry } = await rig();
      expect(registry.isLaunched("t-none")).toBe(false);
      await start(d, registry, "t-1");
      await until("it printed", () => registry.isLaunched("t-1"));
      void registry.close("t-1");
      expect(registry.isLaunched("t-1")).toBe(false);
    });
  });

  describe("closing a pane", () => {
    it("stops its live session and forgets it: a write after goes nowhere", async () => {
      const { d, registry } = await rig();
      await startLive(d, registry, "t-1");
      await registry.close("t-1");
      expect(stops()).toHaveLength(1);
      registry.write("t-1", "say too late\r");
      await roundTrip();
      expect(written()).toEqual([]);
    });

    it("reaps a spawn that resolves after the pane was closed", async () => {
      const { d, registry } = await rig();
      const opening = host().hold({ reply: "pty_open" });
      await start(d, registry, "t-1");
      await opening.caught;
      void registry.close("t-1");
      opening.release();
      await until("the late session is stopped", () => stops().length === 1);
    });

    it("silences a closed pane: its process ending reaches no view", async () => {
      const { d, registry } = await rig();
      const attached = view();
      await start(d, registry, "t-1");
      registry.attach("t-1", attached.sink);
      await until("it is live", () => stateOf(registry, "t-1") === "live");
      const channel = channelOf(opens()[0]);
      await registry.close("t-1");
      await until("the page is told it ended", () => exitOn(host(), channel) >= 0);
      expect(attached.heard.filter((event) => event.startsWith("exit"))).toEqual([]);
    });
  });

  describe("letting a pane's terminal go", () => {
    /** What the core answered each release the page asked for, in order. */
    const released = () => answersTo(host(), "pty_release");
    /** Where on the tape the page first asked for `cmd`. */
    const askedAt = (cmd: string) => host().tape.findIndex(({ way, line }) => way === "page →" && line.includes(`"cmd":"${cmd}"`));

    /** A rig whose page has claimed the window's terminals: a Pane session
     * opens only then. */
    async function claimed() {
      const r = await rig();
      return { ...r, facts: await claimTerminals() };
    }

    it("keeps an exited program's terminal, its history with it, until the close releases it", async () => {
      const { d, registry } = await claimed();
      registry.acquire("t-1", paneShell(String.raw`printf 'a history\r\n'`), await d.leaseLaunch());
      // With its session known: it may end before its spawn is answered, and
      // until then a close has no terminal to release.
      await until("it exited", () => {
        const state = registry.state("t-1");
        return state.kind === "exited" && state.session !== null;
      });
      await roundTrip();
      expect(callsOf(host(), "pty_release")).toEqual([]);
      await registry.close("t-1");
      expect(released()).toEqual(["freed"]);
      // Over already: nothing to stop.
      expect(stops()).toEqual([]);
    });

    it("gives a restarted pane an empty terminal — a restart and a resume alike: the old one released, the new program's cursor at home", async () => {
      const { d, registry, facts } = await claimed();
      // It asks where its cursor is, prints two lines, and asks again.
      const program = paneShell(String.raw`printf '\033[6n'; title "cpr $(upto 52)"; printf 'one\r\ntwo\r\n'; printf '\033[6n'; title "cpr $(upto 52)"; exec sleep 30`);
      const runs = () => [...new Set(facts.heard.flatMap((fact) => ("session" in fact ? [fact.session] : [])))];
      registry.acquire("t-1", program, await d.leaseLaunch());
      await until("the first run asked twice", () => stateOf(registry, "t-1") === "live" && runs().length === 1 && facts.titles(runs()[0]).length === 2);
      expect(facts.titles(runs()[0])).toEqual([`cpr ${hex("\x1b[1;1R")}`, `cpr ${hex("\x1b[3;1R")}`]);
      await registry.close("t-1");
      registry.acquire("t-1", program, await d.leaseLaunch());
      await until("the second run asked", () => runs().length === 2 && facts.titles(runs()[1]).length > 0);
      expect(facts.titles(runs()[1])[0]).toBe(`cpr ${hex("\x1b[1;1R")}`);
      expect(released()).toEqual(["freed"]);
    });

    it("stops a spawn that lands after its pane closed, then releases its terminal", async () => {
      const { d, registry } = await claimed();
      const opening = host().hold({ reply: "pty_open" });
      registry.acquire("t-1", paneShell("exec sleep 30"), await d.leaseLaunch());
      await opening.caught;
      void registry.close("t-1");
      opening.release();
      await until("its terminal is released", () => released().length === 1);
      expect(released()).toEqual(["freed"]);
      expect(askedAt("pty_stop")).toBeGreaterThan(-1);
      expect(askedAt("pty_stop")).toBeLessThan(askedAt("pty_release"));
    });

    it("frees nothing for a session whose bytes went to the page: it has no terminal", async () => {
      const { d, registry } = await claimed();
      await startLive(d, registry, "t-1");
      await registry.close("t-1");
      expect(released()).toEqual(["nothing"]);
    });
  });

  describe("writing to a pane", () => {
    it("writes through to its live session", async () => {
      const { d, registry } = await rig();
      await startLive(d, registry, "t-1");
      cue(registry, "t-1", "say written through");
      await until("its process answers", () => printed("written through"));
      expect(written()).toEqual(["say written through\r"]);
    });

    it("drops a write to an unknown pane, or to one whose spawn is still out", async () => {
      const { d, registry } = await rig();
      expect(() => registry.write("t-none", "x")).not.toThrow();
      const opening = host().hold({ reply: "pty_open" });
      await start(d, registry, "t-1");
      await opening.caught;
      expect(() => registry.write("t-1", "say too soon\r")).not.toThrow();
      opening.release();
      await until("it is live", () => stateOf(registry, "t-1") === "live");
      await roundTrip();
      expect(written()).toEqual([]);
    });
  });

  describe("the order of writes", () => {
    it("lands two writes made in one tick in the order they were made, one at a time", async () => {
      // The submit gesture is exactly this shape: the paste, then a bare CR,
      // both out in one breath. A CR that overtakes its paste spends itself
      // on an empty composer.
      const { d, registry } = await rig();
      await startLive(d, registry, "t-1");
      const landing = host().hold({ reply: "pty_write" });
      registry.write("t-1", "say the paste\r");
      registry.write("t-1", "say the return\r");
      await landing.caught;
      await roundTrip();
      // One at a time: the second waits for the first to land.
      expect(written()).toEqual(["say the paste\r"]);
      landing.release();
      await until("both landed", () => printed("the return"));
      expect(written()).toEqual(["say the paste\r", "say the return\r"]);
      expect(printed("the paste")).toBe(true);
      expect(output().indexOf("\nthe paste\r")).toBeLessThan(output().indexOf("\nthe return\r"));
    });

    it("drops a write still queued when the pane closes, rather than sending it late", async () => {
      const { d, registry } = await rig();
      await startLive(d, registry, "t-1");
      const landing = host().hold({ reply: "pty_write" });
      registry.write("t-1", "say first\r");
      registry.write("t-1", "say second\r");
      await landing.caught;
      await registry.close("t-1");
      landing.release();
      await roundTrip();
      expect(written()).toEqual(["say first\r"]);
    });
  });
});

import { describe, expect, it, vi } from "vitest";
import type { ProjectRef } from "@keepdeck/plugin-api";
import type { Reply } from "../../ipc/generated/lifecycle/Reply";
import type { Session } from "../../ipc/session";
import { refusalText } from "../../presentation/lifecycleWords";
import { createPluginSessions, type PluginSessionsDeps } from "./pluginSessions";

const OPTS = { command: "make", args: ["run"], cwd: "/repo", cols: 80, rows: 24 };

/** Two projects on the deck, each in its lifetime. */
const PROJECT_A: ProjectRef = { id: "ws-a", instance: "lifetime-a" };
const PROJECT_B: ProjectRef = { id: "ws-b", instance: "lifetime-b" };

/** What the sessions a rig opened were told, in order. */
type Said = string[];

function sessionOf(id: number, said: Said = []): Session {
  return {
    id,
    write: vi.fn(async () => {}),
    resize: vi.fn(async () => {}),
    stop: vi.fn(async () => {
      said.push(`stop ${id}`);
      return "exited" as const;
    }),
    release: vi.fn(async () => {
      said.push(`release ${id}`);
      return "freed" as const;
    }),
  };
}

function rig(reply: Reply, project: ProjectRef | null = PROJECT_A) {
  const said: Said = [];
  // The first session opened is 12, each next one the next id.
  const session = sessionOf(12, said);
  let opened = 0;
  let screen: () => void = () => {};
  const claim = new Promise<void>((resolve) => (screen = resolve));
  const on = { project };
  const deps = {
    lease: vi.fn(async () => reply),
    project: () => on.project,
    claimed: vi.fn(() => claim),
    open: vi.fn<PluginSessionsDeps["open"]>(async () => {
      opened += 1;
      return opened === 1 ? session : sessionOf(11 + opened, said);
    }),
  };
  const releaseView = vi.fn();
  return { deps, session, said, on, releaseView, claimIn: () => screen(), sessions: createPluginSessions(deps, releaseView) };
}

const LEASED: Reply = { kind: "answered", answer: { kind: "leased", permit: 3 } };

describe("createPluginSessions", () => {
  it("launches a plugin's process under the plugin's lease in the project on screen, in the folder it starts in, its bytes its own", async () => {
    const r = rig({ kind: "answered", answer: { kind: "leased", permit: 3 } });
    const handle = await r.sessions.spawn("p.run", OPTS, () => {});
    const owner = { kind: "plugin", plugin: "p.run", project: "ws-a" };
    // The spawn door admits it only into the folder its lease names.
    expect(r.deps.lease).toHaveBeenCalledWith({ kind: "launch", project: "ws-a", owner, dir: "/repo" });
    expect(r.deps.open).toHaveBeenCalledWith(expect.objectContaining({ command: "make", cwd: "/repo", mode: "bytes" }), 3, owner, expect.any(Function));
    expect(handle.id).toBe("12");
  });

  it("binds a service utility and its handoff to the plugin that owns the lease", async () => {
    const r = rig(LEASED);
    const service = {
      plugin: "other", key: "local", command: "make", args: ["serve"], env: [],
      ready: { kind: "jsonLine" as const, field: "url", passwordEnv: "FIXTURE_PASSWORD" },
      clientFlag: "--connect", clientArgIndex: 1, handoff: "operation",
    };
    await r.sessions.spawn("p.run", { ...OPTS, service }, () => {});
    expect(r.deps.open).toHaveBeenCalledWith(
      expect.objectContaining({ mode: "bytes", service: { ...service, plugin: "p.run" } }),
      3,
      { kind: "plugin", plugin: "p.run", project: PROJECT_A.id },
      expect.any(Function),
    );
  });

  it("closes the exact session it started", async () => {
    const r = rig({ kind: "answered", answer: { kind: "leased", permit: 3 } });
    const handle = await r.sessions.spawn("p.run", OPTS, () => {});
    await handle.close();
    expect(r.session.stop).toHaveBeenCalledTimes(1);
  });

  it("starts nothing the machine will not lease, and says why in the lifecycle's words", async () => {
    const r = rig({ kind: "answered", answer: { kind: "refused", refusal: { kind: "archived" } } });
    await expect(r.sessions.spawn("p.run", OPTS, () => {})).rejects.toThrow(refusalText({ kind: "archived" }));
    expect(r.deps.open).not.toHaveBeenCalled();
  });

  it("starts nothing with no project open to own it", async () => {
    const r = rig({ kind: "answered", answer: { kind: "leased", permit: 3 } }, null);
    await expect(r.sessions.spawn("p.run", OPTS, () => {})).rejects.toThrow(/no project is open/);
    expect(r.deps.lease).not.toHaveBeenCalled();
  });

  it("hands the plugin its process's output and exit in the plugin API's shape", async () => {
    const r = rig({ kind: "answered", answer: { kind: "leased", permit: 3 } });
    const seen: unknown[] = [];
    await r.sessions.spawn("p.run", OPTS, (event) => seen.push(event));
    const deliver = r.deps.open.mock.calls[0][3];
    deliver({ type: "output", bytes: Uint8Array.from([104]) });
    deliver({ type: "exit", success: false, code: 2 });
    expect(seen).toEqual([
      { type: "output", bytes: Uint8Array.from([104]) },
      { type: "exit", code: 2 },
    ]);
  });
});

describe("a plugin's terminal", () => {
  /** A terminal of `pluginId`'s, started with the window's claim in. */
  async function started(r: ReturnType<typeof rig>, pluginId = "p.run", onExit: (code: number | null) => void = () => {}) {
    r.claimIn();
    return r.sessions.spawnTerminal(pluginId, OPTS, onExit);
  }

  it("does not lease a different project after asynchronous launch preparation", async () => {
    const r = rig(LEASED, { ...PROJECT_A, instance: PROJECT_B.instance });
    r.claimIn();
    const opts = { ...OPTS, expectedProject: PROJECT_A };
    await expect(r.sessions.spawnTerminal("p.run", opts, () => {})).rejects.toThrow();
    expect(r.deps.lease).not.toHaveBeenCalled();
  });

  it("waits for the window's claim before it asks for a lease: a terminal opened before it has no screen", async () => {
    const r = rig(LEASED);
    const spawning = r.sessions.spawnTerminal("p.run", OPTS, () => {});
    await Promise.resolve();
    expect(r.deps.lease).not.toHaveBeenCalled();
    r.claimIn();
    const handle = await spawning;
    expect(r.deps.lease).toHaveBeenCalledWith({ kind: "launch", project: "ws-a", owner: { kind: "plugin", plugin: "p.run", project: "ws-a" }, dir: "/repo" });
    expect(handle.id).toBe("12");
  });

  it("asks for the very place it was given, and never starts as an independent process instead", async () => {
    const r = rig({ kind: "answered", answer: { kind: "refused", refusal: { kind: "notFound" } } });
    r.claimIn();
    const place = { instance: "lifetime-a", at: { kind: "folder", id: "b", assignedAt: 4 } };
    const start = (given: string | undefined) => r.sessions.spawnTerminal("p.run", { ...OPTS, place: given }, () => {});
    await expect(start(JSON.stringify(place))).rejects.toThrow(refusalText({ kind: "notFound" }));
    expect(r.deps.lease.mock.calls).toEqual([[{ kind: "project", project: "ws-a", plugin: "p.run", place, dir: "/repo" }]]);
    await expect(start("")).rejects.toThrow();
    await expect(start(undefined)).rejects.toThrow();
    expect(r.deps.lease).toHaveBeenCalledOnce();
    expect(r.deps.open).not.toHaveBeenCalled();
  });

  it("is opened for the window's terminals, its exit alone told to the plugin", async () => {
    const r = rig(LEASED);
    const exits: (number | null)[] = [];
    await started(r, "p.run", (code) => exits.push(code));
    expect(r.deps.open).toHaveBeenCalledWith(expect.objectContaining({ command: "make", cwd: "/repo", mode: "pane" }), 3, { kind: "plugin", plugin: "p.run", project: "ws-a" }, expect.any(Function));
    const deliver = r.deps.open.mock.calls[0][3];
    deliver({ type: "exit", success: false, code: 2 });
    expect(exits).toEqual([2]);
  });

  it("closes by stopping its program, then releasing it — once, however often it is closed", async () => {
    const r = rig(LEASED);
    const handle = await started(r);
    await Promise.all([handle.close(), handle.close()]);
    await handle.close();
    expect(r.said).toEqual(["stop 12", "release 12"]);
  });

  it("releases nothing on a stop or on its program's exit: the terminal and its history stay", async () => {
    const r = rig(LEASED);
    const handle = await started(r);
    await handle.stop();
    r.deps.open.mock.calls[0][3]({ type: "exit", success: true, code: 0 });
    expect(r.said).toEqual(["stop 12"]);
    expect(r.sessions.terminalOf("p.run", handle.id)).toBe(12);
  });

  it("is released when the lifecycle forgets the project it was started in, and only that project's are", async () => {
    const r = rig(LEASED);
    const here = await started(r);
    r.on.project = PROJECT_B;
    const there = await started(r);
    expect(await r.sessions.releaseProject(PROJECT_A.id)).toBe(true);
    expect(r.said).toEqual(["stop 12", "release 12"]);
    expect(r.sessions.terminalOf("p.run", here.id)).toBeNull();
    expect(r.sessions.terminalOf("p.run", there.id)).toBe(13);
    // Its handle's close after that is spent.
    await here.close();
    expect(r.said).toEqual(["stop 12", "release 12"]);
  });

  it("says there was nothing to let go of in a project its plugins kept no terminal in, asked once or again", async () => {
    const r = rig(LEASED);
    r.on.project = PROJECT_B;
    await started(r);
    expect(await r.sessions.releaseProject(PROJECT_A.id)).toBe(false);
    expect(await r.sessions.releaseProject(PROJECT_A.id)).toBe(false);
    expect(r.said).toEqual([]);
  });

  it("never leases a delayed launch in a replacement project with the same id", async () => {
    const r = rig(LEASED);
    const spawning = r.sessions.spawnTerminal("p.run", OPTS, () => {});
    expect(await r.sessions.releaseProject(PROJECT_A.id)).toBe(false);
    r.on.project = { ...PROJECT_A, instance: "next" };
    r.claimIn();
    await expect(spawning).rejects.toThrow("project closed");
    expect(r.deps.lease).not.toHaveBeenCalled();
    expect(r.deps.open).not.toHaveBeenCalled();
    const fresh = await started(r);
    expect(r.sessions.terminalOf("p.run", fresh.id, "next")).toBe(12);
  });

  it("releases an opening already past the claim when its project is forgotten", async () => {
    const r = rig(LEASED);
    r.claimIn();
    const spawning = r.sessions.spawnTerminal("p.run", OPTS, () => {});
    await Promise.resolve();
    expect(r.deps.lease).toHaveBeenCalledOnce();
    expect(await r.sessions.releaseProject(PROJECT_A.id)).toBe(false);
    const handle = await spawning;
    expect(r.said).toEqual(["stop 12", "release 12"]);
    expect(r.sessions.terminalOf("p.run", handle.id)).toBeNull();
    // Its handle is spent.
    await handle.close();
    expect(r.said).toEqual(["stop 12", "release 12"]);
  });

  it("retires a terminal view only on close and permits the next instance of the same project id", async () => {
    const r = rig(LEASED);
    const old = await started(r);
    expect(r.sessions.terminalOf("p.run", old.id, "next")).toBeNull();
    await old.stop();
    expect(r.releaseView).not.toHaveBeenCalled();
    await r.sessions.releaseProject(PROJECT_A.id);
    await old.close();
    expect(r.releaseView.mock.calls).toEqual([[12]]);
    r.on.project = { ...PROJECT_A, instance: "next" };
    const fresh = await started(r);
    expect(r.sessions.terminalOf("p.run", fresh.id, "next")).toBe(13);
    expect(r.sessions.terminalOf("p.run", fresh.id, PROJECT_A.instance)).toBeNull();
  });

  it("is named to nobody once its close begins, yet a release of its project waits for that close to end", async () => {
    const r = rig(LEASED);
    let free = () => {};
    r.session.release = vi.fn(
      () =>
        new Promise<"freed">((resolve) => {
          free = () => {
            r.said.push("release 12");
            resolve("freed");
          };
        }),
    );
    const handle = await started(r);
    // The plugin closes it as its project goes, before the machine asks.
    const closing = handle.close();
    expect(r.sessions.terminalOf("p.run", handle.id)).toBeNull();
    let over = false;
    const releasing = r.sessions.releaseProject(PROJECT_A.id).then((kept) => ((over = true), kept));
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(over).toBe(false);
    free();
    expect(await releasing).toBe(true);
    await closing;
    expect(r.said).toEqual(["stop 12", "release 12"]);
  });

  it("fails a release whose terminal could not be let go of, once every other close has ended", async () => {
    const r = rig(LEASED);
    const first = await started(r);
    const second = await started(r);
    r.session.release = vi.fn(() => Promise.reject(new Error("the core is gone")));
    // The other terminal's release is slow to be answered.
    const slow = await r.deps.open.mock.results[1].value;
    let free = () => {};
    slow.release = vi.fn(
      () =>
        new Promise<"freed">((resolve) => {
          free = () => {
            r.said.push("release 13");
            resolve("freed");
          };
        }),
    );
    let over = false;
    const releasing = r.sessions.releaseProject(PROJECT_A.id).finally(() => (over = true));
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(over).toBe(false);
    free();
    await expect(releasing).rejects.toThrow("the core is gone");
    expect(r.said).toContain("release 13");
    expect(r.sessions.terminalOf("p.run", first.id)).toBeNull();
    expect(r.sessions.terminalOf("p.run", second.id)).toBeNull();
  });

  it("is shown to the plugin that opened it alone, until it is closed", async () => {
    const r = rig(LEASED);
    const handle = await started(r, "p.run");
    expect(r.sessions.terminalOf("p.run", handle.id)).toBe(12);
    expect(r.sessions.terminalOf("p.other", handle.id)).toBeNull();
    expect(r.sessions.terminalOf("p.run", "99")).toBeNull();
    await handle.close();
    expect(r.sessions.terminalOf("p.run", handle.id)).toBeNull();
  });

  it("starts nothing the machine will not lease, nor with no project open", async () => {
    const refused = rig({ kind: "answered", answer: { kind: "refused", refusal: { kind: "archived" } } });
    await expect(started(refused)).rejects.toThrow(refusalText({ kind: "archived" }));
    const nowhere = rig(LEASED, null);
    await expect(started(nowhere)).rejects.toThrow(/no project is open/);
    expect(refused.deps.open).not.toHaveBeenCalled();
    expect(nowhere.deps.lease).not.toHaveBeenCalled();
  });
});

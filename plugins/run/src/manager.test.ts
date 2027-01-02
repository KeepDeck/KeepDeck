import { beforeEach, describe, expect, it, vi } from "vitest";
import type {
  PluginLogger,
  PluginSpawnOptions,
  PluginTerminalHandle,
  ProjectRef,
} from "@keepdeck/plugin-api";
import { createRunManager, type RunManager, type RunManagerServices } from "./manager";

/** One fake terminal per spawn, as the host keeps it: what it was asked to
 * run, its exit to tell, and its handle — a stop that ends the program (the
 * exit told, as the real backend does), a close that stops and releases it.
 * `said` is what every terminal was told, in order. */
const host = (() => {
  const said: string[] = [];
  const spawned: Array<{
    opts: PluginSpawnOptions;
    exit: (code: number | null) => void;
    stop: ReturnType<typeof vi.fn<() => Promise<void>>>;
    close: ReturnType<typeof vi.fn<() => Promise<void>>>;
  }> = [];
  const spawnTerminal = vi.fn(
    async (opts: PluginSpawnOptions, onExit: (code: number | null) => void): Promise<PluginTerminalHandle> => {
      const id = `t${spawned.length + 1}`;
      said.push(`open ${id}`);
      let running = true;
      const exit = (code: number | null) => {
        running = false;
        onExit(code);
      };
      const stop = vi.fn(async () => {
        said.push(`stop ${id}`);
        if (running) exit(null);
      });
      const close = vi.fn(async () => {
        await stop();
        said.push(`release ${id}`);
      });
      spawned.push({ opts, exit, stop, close });
      return { id, stop, close };
    },
  );
  return { said, spawned, spawnTerminal };
})();

const ports = { allocate: vi.fn<(key: string) => Promise<number>>() };
const log: PluginLogger = { info: vi.fn(), warn: vi.fn(), error: vi.fn() };

const services: RunManagerServices = {
  spawnTerminal: host.spawnTerminal,
  ports,
};

let manager: RunManager;

beforeEach(() => {
  vi.clearAllMocks();
  host.spawned.length = 0;
  host.said.length = 0;
  ports.allocate.mockResolvedValue(17_040);
  manager = createRunManager(services, log);
});

/** A spawn the test answers itself: the handle it lands with, when it does. */
function heldSpawn() {
  let land: () => void = () => {};
  let fail: (error: Error) => void = () => {};
  const close = vi.fn(async () => {});
  const stop = vi.fn(async () => {});
  host.spawnTerminal.mockImplementationOnce(
    () =>
      new Promise((resolve, reject) => {
        land = () => resolve({ id: "held", stop, close });
        fail = reject;
      }),
  );
  return { land: () => land(), fail: (error: Error) => fail(error), stop, close };
}

const DEV = { presetId: "run-1", command: "pnpm dev", name: "Dev" };
const TARGET = { worktree: "/wt/1", place: "first", branch: "kd/1" };
const PROJECT1: ProjectRef = { id: "ws-1", instance: "instance-1" };
const PROJECT2: ProjectRef = { id: "ws-2", instance: "instance-2" };

/** Launch DEV and wait for its terminal. */
async function launched(): Promise<string> {
  const id = await manager.launchRun(PROJECT1, TARGET, DEV);
  await vi.waitFor(() => expect(manager.getSessions().find((s) => s.id === id)?.terminal).not.toBeNull());
  return id;
}

describe("launchRun", () => {
  it("cancels launches waiting for a port on project replacement or close", async () => {
    for (const cancel of [
      () => manager.cancelPendingOutside({ ...PROJECT1, instance: "replacement" }),
      () => manager.stopProjectRuns(PROJECT1),
    ]) {
      let grant = () => {};
      ports.allocate.mockImplementationOnce(() => new Promise<number>((resolve) => {
        grant = () => resolve(17040);
      }));
      const pending = manager.launchRun(PROJECT1, TARGET, DEV);
      cancel();
      grant();
      await pending;
      expect(host.spawnTerminal).not.toHaveBeenCalled();
      expect(manager.getSessions()).toEqual([]);
    }
  });

  it("leaves a live process alone on a switch but cancels a restart waiting for a port", async () => {
    const id = await launched();
    manager.cancelPendingOutside(PROJECT2);
    expect(host.said).toEqual(["open t1"]);
    let grant = () => {};
    ports.allocate.mockImplementationOnce(() => new Promise<number>((resolve) => {
      grant = () => resolve(17041);
    }));
    const restarting = manager.restartRun(id);
    await vi.waitFor(() => expect(ports.allocate).toHaveBeenCalledTimes(2));
    manager.cancelPendingOutside(PROJECT2);
    grant();
    await restarting;
    expect(host.said).toEqual(["open t1", "stop t1", "release t1"]);
    expect(manager.getSessions()).toEqual([]);
  });

  it("keeps a restarted process across a switch while the host is returning its handle", async () => {
    const id = await launched();
    const pending = heldSpawn();
    await manager.restartRun(id);
    manager.cancelPendingOutside(PROJECT2);
    pending.land();
    await vi.waitFor(() => expect(manager.getSessions()[0]?.terminal).toBe("held"));
    expect(pending.close).not.toHaveBeenCalled();
  });

  it("allocates the port, spawns shell -c with the env contract in a terminal, snapshots running", async () => {
    const id = await manager.launchRun(PROJECT1, TARGET, DEV);

    expect(ports.allocate).toHaveBeenCalledWith("/wt/1");
    expect(host.spawned[0].opts).toMatchObject({
      expectedProject: PROJECT1,
      command: null,
      args: ["-c", "pnpm dev"],
      cwd: "/wt/1",
      env: [
        ["KEEPDECK_WORKTREE", "/wt/1"],
        ["KEEPDECK_BRANCH", "kd/1"],
        ["KEEPDECK_PORT", "17040"],
      ],
    });
    expect(manager.getSessions()[0]).toMatchObject({
      id,
      project: PROJECT1,
      name: "Dev",
      presetId: "run-1",
      port: 17_040,
      status: { kind: "running" },
    });
    // The log is the terminal, once its spawn answers.
    await vi.waitFor(() => expect(manager.getSessions()[0].terminal).toBe("t1"));
  });

  /** The preset dedup scan is synchronous, so it only sees what is already in
   * the map. Port allocation sits between the scan and the registration, and
   * two clicks on one preset used to race straight through that gap and spawn
   * the command twice. */
  it("launching one preset twice while the port is still pending spawns once", async () => {
    let releasePort: (port: number) => void = () => {};
    ports.allocate.mockReturnValueOnce(
      new Promise<number>((resolve) => (releasePort = resolve)),
    );

    const first = manager.launchRun(PROJECT1, TARGET, DEV);
    const second = manager.launchRun(PROJECT1, TARGET, DEV);
    releasePort(17_040);
    const [firstId, secondId] = await Promise.all([first, second]);

    expect(secondId).toBe(firstId);
    expect(host.spawned).toHaveLength(1);
    expect(manager.getSessions()).toHaveLength(1);
    // The winner still gets its port — registering early must not lose it.
    expect(manager.getSessions()[0]).toMatchObject({ port: 17_040 });
  });

  it("does not start a command after the project closed during port allocation", async () => {
    const launch = manager.launchRun(PROJECT1, TARGET, DEV);
    manager.stopProjectRuns(PROJECT1);
    await launch;
    expect(host.spawnTerminal).not.toHaveBeenCalled();
    expect(manager.getSessions()).toEqual([]);
  });

  it("a failed port probe launches anyway, without KEEPDECK_PORT", async () => {
    ports.allocate.mockRejectedValue(new Error("exhausted"));
    await manager.launchRun(PROJECT1, TARGET, DEV);

    const env = (host.spawned[0].opts.env ?? []).map(([k]) => k);
    expect(env).not.toContain("KEEPDECK_PORT");
    expect(manager.getSessions()[0].port).toBeUndefined();
  });

  it("an exit lands in the status and keeps the terminal: the log is still there to read", async () => {
    await launched();
    host.spawned[0].exit(1);
    expect(manager.getSessions()[0]).toMatchObject({ status: { kind: "exited", code: 1 }, terminal: "t1" });
    expect(host.said).toEqual(["open t1"]);
  });

  it("a spawn that fails lands in the status, with no terminal and the reason kept", async () => {
    host.spawnTerminal.mockRejectedValueOnce(new Error("No such file or directory (os error 2)"));
    await manager.launchRun(PROJECT1, { worktree: "/gone", place: "/gone" }, DEV);
    await vi.waitFor(() =>
      expect(manager.getSessions()[0]).toMatchObject({
        status: { kind: "failed", message: expect.stringContaining("No such file or directory") },
        terminal: null,
      }),
    );
  });

  it("snapshots are stable between changes", async () => {
    await launched();
    const first = manager.getSessions();
    expect(manager.getSessions()).toBe(first);
  });
});

describe("stop / restart / remove", () => {
  it("stopRun stops the program (group kill behind it) and keeps its log: stopping → exited", async () => {
    const id = await launched();

    manager.stopRun(id);
    expect(host.spawned[0].stop).toHaveBeenCalledTimes(1);
    expect(host.spawned[0].close).not.toHaveBeenCalled();
    // The fake stop told the exit, as the real backend does.
    expect(manager.getSessions()[0]).toMatchObject({ status: { kind: "exited", code: null }, terminal: "t1" });
  });

  it("honors a Stop clicked before the handle arrives (launch→spawn window)", async () => {
    const spawn = heldSpawn();
    const id = await manager.launchRun(PROJECT1, TARGET, DEV);
    // The handle hasn't resolved yet, but the row already shows running.
    expect(manager.getSessions()[0].status.kind).toBe("running");

    manager.stopRun(id);
    expect(manager.getSessions()[0].status.kind).toBe("stopping");
    expect(spawn.stop).not.toHaveBeenCalled(); // no handle to stop yet

    spawn.land(); // the process finally exists
    await vi.waitFor(() => expect(spawn.stop).toHaveBeenCalled());
    expect(spawn.close).not.toHaveBeenCalled();
    expect(manager.getSessions()[0].terminal).toBe("held");
  });

  it("restarts the edited command in the original worktree and keeps that snapshot after deletion", async () => {
    const id = await launched();
    await manager.restartRun(id, { id: DEV.presetId, command: "pnpm serve", name: "Serve" });
    expect(host.said).toEqual(["open t1", "stop t1", "release t1", "open t2"]);
    expect(host.spawned[1].opts).toMatchObject({ args: ["-c", "pnpm serve"], cwd: TARGET.worktree });
    expect(manager.getSessions()[0].name).toBe("Serve");
    await manager.restartRun(id);
    expect(host.spawned[2].opts.args).toEqual(["-c", "pnpm serve"]);
  });

  it("a Stop while Restart is releasing the old terminal cancels the next launch", async () => {
    const id = await launched();
    const restarting = manager.restartRun(id);
    manager.stopRun(id);
    await restarting;
    manager.cancelPendingOutside(PROJECT2);
    expect(host.said).toEqual(["open t1", "stop t1", "release t1"]);
    expect(manager.getSessions()[0].status.kind).toBe("exited");
  });

  it("waits for a pending live handle to close before restarting the command", async () => {
    const pending = heldSpawn();
    const id = await manager.launchRun(PROJECT1, TARGET, DEV);
    let finish!: () => void;
    pending.close.mockReturnValueOnce(new Promise<void>((resolve) => { finish = resolve; }));
    const restart = manager.restartRun(id);
    pending.land();
    await vi.waitFor(() => expect(pending.close).toHaveBeenCalledOnce());
    expect(host.spawnTerminal).toHaveBeenCalledTimes(1);
    finish();
    await restart;
    expect(host.spawnTerminal).toHaveBeenCalledTimes(2);
  });

  it("restartRun releases the old terminal before it opens the next: restarts never pile terminals up", async () => {
    ports.allocate.mockResolvedValueOnce(17_040).mockResolvedValueOnce(17_050);
    const id = await launched();
    host.spawned[0].exit(1);

    await manager.restartRun(id);
    await vi.waitFor(() => expect(manager.getSessions()[0].terminal).toBe("t2"));
    expect(host.said).toEqual(["open t1", "stop t1", "release t1", "open t2"]);
    expect(manager.getSessions()[0]).toMatchObject({ port: 17_050, status: { kind: "running" } });
  });

  it("two restarts on top of each other leave one terminal, opened after the old one's release", async () => {
    // "Run again" twice while the first restart still waits: the old
    // terminal's release and both ports are held until the test lets them go.
    const id = await launched();
    host.spawned[0].exit(1);
    let release: () => void = () => {};
    host.spawned[0].close.mockImplementationOnce(
      () =>
        new Promise<void>((resolve) => {
          release = () => {
            host.said.push("release t1");
            resolve();
          };
        }),
    );
    const portsAsked: Array<() => void> = [];
    ports.allocate.mockImplementation(() => new Promise<number>((resolve) => portsAsked.push(() => resolve(17_050))));
    /** Everything already answered moves on. */
    const settled = () => new Promise((resolve) => setTimeout(resolve, 0));
    const givePorts = () => {
      for (const give of portsAsked.splice(0)) give();
    };

    const first = manager.restartRun(id);
    const second = manager.restartRun(id);
    await settled();
    givePorts();
    await settled();
    release();
    await settled();
    givePorts();
    await Promise.all([first, second]);
    await vi.waitFor(() => expect(manager.getSessions()[0].terminal).not.toBeNull());

    expect(host.said).toEqual(["open t1", "release t1", "open t2"]);
    expect(manager.getSessions()[0]).toMatchObject({ terminal: "t2", status: { kind: "running" } });
  });

  it("a restart overtaken while it waits for its port opens nothing", async () => {
    const id = await launched();
    host.spawned[0].exit(1);
    const portsAsked: Array<() => void> = [];
    ports.allocate.mockImplementation(() => new Promise<number>((resolve) => portsAsked.push(() => resolve(17_050))));

    const first = manager.restartRun(id);
    await vi.waitFor(() => expect(portsAsked).toHaveLength(1));
    const second = manager.restartRun(id);
    await vi.waitFor(() => expect(portsAsked).toHaveLength(2));
    for (const give of portsAsked.splice(0)) give();
    await Promise.all([first, second]);
    await vi.waitFor(() => expect(manager.getSessions()[0].terminal).not.toBeNull());

    expect(host.said).toEqual(["open t1", "stop t1", "release t1", "open t2"]);
    expect(manager.getSessions()[0].terminal).toBe("t2");
  });

  it("restartRun lets the old log go from view before its terminal is released", async () => {
    const id = await launched();
    const shown: (string | null)[] = [];
    manager.subscribe(() => shown.push(manager.getSessions()[0].terminal));
    host.spawned[0].close.mockImplementationOnce(async () => {
      shown.push(`releasing while showing ${String(manager.getSessions()[0].terminal)}`);
    });
    await manager.restartRun(id);
    expect(shown[0]).toBeNull();
    expect(shown[1]).toBe("releasing while showing null");
  });

  it("an exit or a handle of an earlier attempt is stale: the handle is let go, the exit ignored", async () => {
    // The first spawn is slow to answer; its program already ended, and the
    // person ran it again.
    const slow = heldSpawn();
    const id = await manager.launchRun(PROJECT1, TARGET, DEV);
    const firstExit = vi.mocked(host.spawnTerminal).mock.calls[0][1];
    firstExit(1);
    await manager.restartRun(id);
    await vi.waitFor(() => expect(manager.getSessions()[0].terminal).toBe("t1"));
    // The first spawn lands now: nobody shows it, so it is closed.
    slow.land();
    await vi.waitFor(() => expect(slow.close).toHaveBeenCalledTimes(1));
    firstExit(9);
    expect(manager.getSessions()[0]).toMatchObject({ status: { kind: "running" }, terminal: "t1" });
  });

  it("a handle of the attempt a restart replaces is stale from the restart's start, while it lets the old go", async () => {
    const slow = heldSpawn();
    const id = await manager.launchRun(PROJECT1, TARGET, DEV);
    let portIn: (port: number) => void = () => {};
    ports.allocate.mockReturnValueOnce(new Promise<number>((resolve) => (portIn = resolve)));
    const restarting = manager.restartRun(id);
    // The first spawn lands while the restart waits for its port.
    slow.land();
    await vi.waitFor(() => expect(slow.close).toHaveBeenCalledTimes(1));
    expect(manager.getSessions()[0].terminal).toBeNull();
    portIn(17_050);
    await restarting;
    await vi.waitFor(() => expect(manager.getSessions()[0].terminal).toBe("t1"));
  });

  it("a spawn landing after its run was removed is closed, and changes nothing", async () => {
    const spawn = heldSpawn();
    const id = await manager.launchRun(PROJECT1, TARGET, DEV);
    manager.removeRun(id);
    spawn.land();
    await vi.waitFor(() => expect(spawn.close).toHaveBeenCalledTimes(1));
    expect(manager.getSessions()).toEqual([]);
  });

  it("removeRun closes the run's terminal — running or exited — and drops it from the snapshot", async () => {
    const id = await launched();
    host.spawned[0].exit(0);

    manager.removeRun(id);
    expect(host.spawned[0].close).toHaveBeenCalledTimes(1);
    await vi.waitFor(() => expect(host.said).toContain("release t1"));
    expect(manager.getSessions()).toHaveLength(0);
  });

  it("stopProjectRuns takes down exactly that project's runs", async () => {
    await manager.launchRun(PROJECT1, TARGET, DEV);
    await manager.launchRun(PROJECT2, { worktree: "/wt/2", place: "/wt/2" }, { command: "go run .", name: "srv" });
    await vi.waitFor(() => expect(manager.getSessions().every((s) => s.terminal !== null)).toBe(true));

    manager.stopProjectRuns(PROJECT1);
    const left = manager.getSessions();
    expect(left).toHaveLength(1);
    expect(left[0].project.id).toBe("ws-2");
    expect(host.spawned[0].close).toHaveBeenCalled();
    expect(host.spawned[1].close).not.toHaveBeenCalled();
  });

  it("does not stop a replacement that reused the same project id", async () => {
    const replacement: ProjectRef = {
      id: PROJECT1.id,
      instance: "replacement-instance",
    };
    await manager.launchRun(PROJECT1, TARGET, DEV);
    await manager.launchRun(
      replacement,
      { worktree: "/wt/replacement", place: "/wt/replacement" },
      { command: "pnpm preview", name: "Preview" },
    );
    await vi.waitFor(() => expect(manager.getSessions().every((s) => s.terminal !== null)).toBe(true));

    manager.stopProjectRuns(PROJECT1);

    expect(manager.getSessions()).toHaveLength(1);
    expect(manager.getSessions()[0].project).toEqual(replacement);
    expect(host.spawned[0].close).toHaveBeenCalled();
    expect(host.spawned[1].close).not.toHaveBeenCalled();
  });

  it("stopAll closes every run's terminal — the deactivation reap", async () => {
    await manager.launchRun(PROJECT1, TARGET, DEV);
    await manager.launchRun(PROJECT2, { worktree: "/wt/2", place: "/wt/2" }, { command: "go run .", name: "srv" });
    await vi.waitFor(() => expect(manager.getSessions().every((s) => s.terminal !== null)).toBe(true));

    manager.stopAll();
    expect(host.spawned[0].close).toHaveBeenCalled();
    expect(host.spawned[1].close).toHaveBeenCalled();
    expect(manager.getSessions()).toHaveLength(0);
  });
});

describe("relaunch replaces, never piles", () => {
  it("launching a preset with a DEAD session in the same target reuses it, in a fresh terminal", async () => {
    const id = await launched();
    host.spawned[0].exit(1);

    // The preset was edited meanwhile — the relaunch carries the new command.
    const again = await manager.launchRun(PROJECT1, TARGET, {
      ...DEV,
      command: "pnpm dev --host",
    });
    expect(again).toBe(id);
    expect(manager.getSessions()).toHaveLength(1);
    expect(manager.getSessions()[0]).toMatchObject({
      id,
      command: "pnpm dev --host",
      status: { kind: "running" },
    });
    expect(host.spawned).toHaveLength(2);
    expect(host.spawned[1].opts.args).toEqual(["-c", "pnpm dev --host"]);
    // Nor does its attachment: a folder attached again is another place.
    host.spawned[1].exit(0);
    await manager.launchRun(PROJECT1, { ...TARGET, place: "attached again" }, DEV);
    expect(host.spawnTerminal.mock.calls.map(([opts]) => opts)).toMatchObject([
      { cwd: "/wt/1", place: "first" }, { cwd: "/wt/1", place: "first" }, { cwd: "/wt/1", place: "attached again" },
    ]);
    // The dead run's log does not haunt the fresh one: its terminal is gone.
    await vi.waitFor(() => expect(manager.getSessions()[0].terminal).toBe("t3"));
    expect(host.said).toContain("release t1");
  });

  it("launching a preset already RUNNING in the target is a no-op", async () => {
    const id = await launched();

    const again = await manager.launchRun(PROJECT1, TARGET, DEV);
    expect(again).toBe(id);
    expect(host.spawned).toHaveLength(1);
    expect(manager.getSessions()).toHaveLength(1);
  });

  it("the same preset in ANOTHER target is a separate instance", async () => {
    await manager.launchRun(PROJECT1, TARGET, DEV);
    await manager.launchRun(PROJECT1, { worktree: "/wt/2", place: "/wt/2" }, DEV);
    expect(manager.getSessions()).toHaveLength(2);
  });
});

describe("removeDeadRunsFor", () => {
  it("sweeps the preset's dead sessions and leaves the running ones alone", async () => {
    await launched();
    host.spawned[0].exit(1);
    const live = await manager.launchRun(PROJECT1, { worktree: "/wt/2", place: "/wt/2" }, DEV);
    await vi.waitFor(() => expect(host.spawned).toHaveLength(2));

    manager.removeDeadRunsFor(PROJECT1, "run-1");
    const left = manager.getSessions();
    expect(left.map((s) => s.id)).toEqual([live]);
    expect(left[0].status.kind).toBe("running");
    expect(host.spawned[1].close).not.toHaveBeenCalled();
  });

  it("touches nothing of other presets or projects", async () => {
    await manager.launchRun(PROJECT1, TARGET, { presetId: "run-2", command: "x", name: "x" });
    await vi.waitFor(() => expect(host.spawned).toHaveLength(1));
    host.spawned[0].exit(1);

    manager.removeDeadRunsFor(PROJECT1, "run-1");
    expect(manager.getSessions()).toHaveLength(1);
  });
});

// @vitest-environment happy-dom
import { afterEach, describe, expect, it } from "vitest";
import type { PluginSessions } from "@keepdeck/plugin-api";
import { present } from "@keepdeck/plugin-api/testing";
import { createRunManager, type RunManager } from "../plugins/run/src/manager";
import { toProjectPlaces } from "../src/app/pluginSnapshots";
import type { SessionId } from "../src/ipc/generated/lifecycle/SessionId";
import { startDeck, type Deck } from "../src/testing/host/deck";
import { answersTo, callsOf, useHost, type Host } from "../src/testing/host/host";

/**
 * The Run plugin's log on the app itself: its real run manager, on the
 * terminal door a built-in plugin is handed (the stub plugin's, under the
 * same gate), each run's program in a terminal the window's core keeps. A
 * restart releases the last run's terminal before it opens the next, so
 * however often a run is restarted it holds one terminal; removing it
 * stops its program if it still runs, and holds none.
 */
describe("the Run log's terminals, on the host", () => {
  const host = useHost();
  let deck: Deck | null = null;

  afterEach(() => {
    deck?.dispose();
    deck = null;
  });

  /** The page's opens and releases of sessions, in the order it asked them. */
  function doors(h: Host): string[] {
    return h.tape.flatMap(({ way, line }) => {
      if (way !== "page →") return [];
      if (line.includes('"cmd":"pty_open"')) return ["open"];
      if (line.includes('"cmd":"pty_release"')) return ["release"];
      return [];
    });
  }

  async function running() {
    const d = (deck = await startDeck(host()));
    const project = await d.projectUp();
    const sessions: PluginSessions | null = d.stub.sessions;
    const spawnTerminal = sessions?.spawnTerminal;
    if (!sessions || !spawnTerminal) throw new Error("the stub plugin was handed no terminal door");
    const freed: SessionId[] = [];
    d.runtime.terminals.subscribe((fact) => {
      if (fact.kind === "freed") freed.push(fact.session);
    });
    const log = { info: () => {}, warn: () => {}, error: () => {} };
    // The ports a run's env names are another door's: a stand-in here.
    const manager: RunManager = createRunManager({ spawnTerminal: spawnTerminal.bind(sessions), ports: { allocate: async () => 17_040 } }, log);
    const opened = () => callsOf(host(), "pty_open").length;
    const live = present(d.runtime.deckStore.getSnapshot().projects.find(({ id }) => id === project.id), "the project");
    const [folder] = toProjectPlaces(live, d.runtime.deckStore.projectRoots().get(project.id));
    const target = { worktree: folder.cwd, place: folder.id };
    return { d, target, project: { id: project.id, instance: String(project.instance) }, manager, freed, opened };
  }

  it("holds one terminal however often a run is restarted, and none once it is removed", async () => {
    const r = await running();
    const id = await r.manager.launchRun(r.project, r.target, { command: "echo ran", name: "Echo" });
    const run = () => r.manager.getSessions().find((session) => session.id === id);
    const ended = () => run()?.status.kind === "exited" && run()?.terminal !== null;
    await host().until("the run ended, its log kept", ended, 15_000);
    for (let restart = 1; restart <= 3; restart += 1) {
      await r.manager.restartRun(id);
      await host().until(`restart ${restart} ended, its log kept`, ended, 15_000);
      await host().until(`the terminal before restart ${restart} is freed`, () => r.freed.length === restart, 15_000);
      expect(r.opened() - r.freed.length).toBe(1);
    }
    // Each release went before the next open: never two terminals at once.
    expect(doors(host())).toEqual(["open", "release", "open", "release", "open", "release", "open"]);
    // The one it holds is the last run's; every earlier one is freed.
    expect(r.freed).not.toContain(Number(run()?.terminal));
    expect(new Set(r.freed).size).toBe(3);
    r.manager.removeRun(id);
    await host().until("the removed run's terminal is freed", () => r.freed.length === 4, 15_000);
    expect(r.opened() - r.freed.length).toBe(0);
    // The freed fact and the release's answer travel apart: wait for the
    // app's own answer before reading it.
    await host().until("every release is answered", () => answersTo(host(), "pty_release").length === 4, 15_000);
    expect(answersTo(host(), "pty_release")).toEqual(["freed", "freed", "freed", "freed"]);
  });

  it("stops a run's program that still runs when the run is removed, then frees its terminal", async () => {
    const r = await running();
    const id = await r.manager.launchRun(r.project, r.target, { command: "sleep 30", name: "Wait" });
    const run = () => r.manager.getSessions().find((session) => session.id === id);
    await host().until("the run's terminal is open", () => (run()?.terminal ?? null) !== null, 15_000);
    expect(run()?.status.kind).toBe("running");
    r.manager.removeRun(id);
    // The app's own word that the program ended under the stop.
    await host().until("its program is stopped", () => answersTo(host(), "pty_stop").length === 1, 15_000);
    expect(answersTo(host(), "pty_stop")).toEqual(["exited"]);
    await host().until("its terminal is freed", () => r.freed.length === 1, 15_000);
    expect(doors(host())).toEqual(["open", "release"]);
    // The freed fact and the release's answer travel apart (a CI run read
    // the tape between them): wait for the app's own answer.
    await host().until("its release is answered", () => answersTo(host(), "pty_release").length === 1, 15_000);
    expect(answersTo(host(), "pty_release")).toEqual(["freed"]);
  });
});

// @vitest-environment happy-dom
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { afterEach, describe, expect, it } from "vitest";
import type { PluginSessions } from "@keepdeck/plugin-api";
import type { ProjectRef } from "../../domain/projectInstance";
import type { SessionId } from "../../ipc/generated/lifecycle/SessionId";
import type { TerminalFact } from "../../ipc/generated/terminal/TerminalFact";
import { callsOf, commandId, useHost } from "../../testing/host/host";
import { startDeck, type Deck } from "../../testing/host/deck";

/**
 * A plugin's own processes, end to end on the app itself: started through
 * the door a plugin is handed — no pane's, leased by the machine in the
 * project on screen — in a folder of the plugin's choosing, as a fork's
 * export runs from the folder it forks into, or in none.
 */
describe("a plugin's own processes, on the host", () => {
  const host = useHost();
  let deck: Deck | null = null;

  afterEach(() => {
    deck?.dispose();
    deck = null;
  });

  async function opened() {
    const d = (deck = await startDeck(host()));
    const project = await d.projectUp();
    const sessions: PluginSessions | null = d.stub.sessions;
    if (!sessions) throw new Error("the stub plugin was handed no process door");
    return { d, project, sessions };
  }

  /** Start the stub program through the plugin's door, in `cwd`; what it
   * prints, as text, and whether it has ended. */
  async function run(d: Deck, sessions: PluginSessions, cwd: string | undefined) {
    const { command, args } = d.stubProcess(true);
    let said = "";
    let ended = false;
    const decoder = new TextDecoder();
    const handle = await sessions.spawn({ command: command ?? undefined, args, cwd, cols: 80, rows: 24 }, (event) => {
      if (event.type === "output") said += decoder.decode(event.bytes, { stream: true });
      else ended = true;
    });
    return { handle, said: () => said, ended: () => ended };
  }

  it("starts one in a folder of its choosing, leased in that folder", async () => {
    const { d, sessions } = await opened();
    const folder = join(host().work, "export");
    mkdirSync(folder);
    const { handle, said } = await run(d, sessions, folder);
    handle.write("say from its folder\r");
    await host().until("it answers", () => said().includes("\nfrom its folder\r"), 15_000);
    // The machine holds the folder it runs in, as it holds a pane's.
    expect(callsOf(host(), "lifecycle_lease")).toEqual([{ lease: expect.objectContaining({ owner: expect.objectContaining({ kind: "plugin" }), dir: folder }) }]);
    await handle.close();
  });

  it("starts one in no folder of ours when it names none", async () => {
    const { d, sessions } = await opened();
    const { handle, said } = await run(d, sessions, undefined);
    handle.write("say from nowhere\r");
    await host().until("it answers", () => said().includes("\nfrom nowhere\r"), 15_000);
    expect(callsOf(host(), "lifecycle_lease")).toEqual([{ lease: expect.objectContaining({ dir: null }) }]);
    await handle.close();
  });

  describe("a terminal the host keeps for it", () => {
    /** The stub program started through the terminal door a built-in is
     * handed: what the window's terminals tell from then on, and the exits
     * the plugin is told. */
    async function kept(d: Deck, sessions: PluginSessions) {
      const heard: TerminalFact[] = [];
      d.runtime.terminals.subscribe((fact) => heard.push(fact));
      const spawnTerminal = sessions.spawnTerminal;
      if (!spawnTerminal) throw new Error("the stub plugin was handed no terminal door");
      const { command, args } = d.stubProcess();
      const exits: (number | null)[] = [];
      const handle = await spawnTerminal({ command: command ?? undefined, args, cols: 80, rows: 24 }, (code) => exits.push(code));
      const session: SessionId = Number(handle.id);
      const freed = () => heard.some((fact) => fact.kind === "freed" && fact.session === session);
      return { handle, session, heard, exits, freed };
    }

    /** Close `project` as a person does who agreed to what the close stops. */
    async function closeProject(d: Deck, project: ProjectRef) {
      const consent = await d.consentFor({ kind: "closeProject", project: project.id, consent: { stops: [], folders: [], tickets: [] } });
      expect((await d.runtime.orchestrator.close({ kind: "project", project, consent })).kind).toBe("accepted");
    }

    it("runs its program for the window's terminals, telling the plugin its exit alone; the exit frees nothing, its close does", async () => {
      const { d, sessions } = await opened();
      const t = await kept(d, sessions);
      expect(callsOf(host(), "pty_open")).toEqual([expect.objectContaining({ spec: expect.objectContaining({ mode: "pane" }) })]);
      await host().until("its program spoke to its terminal", () => t.heard.some((fact) => fact.kind === "launched" && fact.session === t.session), 15_000);
      await t.handle.stop();
      await host().until("the plugin is told it exited", () => t.exits.length === 1, 15_000);
      // None of its output came to the page; its terminal and history stay.
      expect(host().tape.some(({ way, line }) => way === "← host" && line.includes('"type":"output"'))).toBe(false);
      expect(callsOf(host(), "pty_release")).toEqual([]);
      expect(t.freed()).toBe(false);
      await t.handle.close();
      expect(callsOf(host(), "pty_release")).toEqual([{ session: t.session }]);
      await host().until("its terminal is freed", t.freed, 15_000);
    });

    it("is freed with the project it was started in at the machine's word, though the plugin closes nothing, and the word is answered once it is", async () => {
      const { d, project, sessions } = await opened();
      const t = await kept(d, sessions);
      await host().until("its program spoke to its terminal", () => t.heard.some((fact) => fact.kind === "launched" && fact.session === t.session), 15_000);
      await closeProject(d, project);
      await host().until("its terminal is freed", t.freed, 15_000);
      await host().until("the close is settled", () => d.settled(), 15_000);
      expect(callsOf(host(), "pty_release")).toEqual([{ session: t.session }]);
      // The machine's command came first, the release next, and the
      // command's answer once the release was answered — sent again, while
      // a snapshot still shows it due, with the same outcome.
      const id = commandId(host(), "releasePlugins");
      const tape = host().tape;
      const heard = tape.findIndex(({ way, line }) => way === "← host" && line.includes('"kind":"releasePlugins"'));
      const releasing = tape.findIndex(({ way, line }) => way === "page →" && line.includes('"cmd":"pty_release"'));
      const answers = tape.flatMap(({ way, line }, at) => {
        if (way !== "page →" || !line.includes('"cmd":"lifecycle_applied"')) return [];
        const args: unknown = Reflect.get(JSON.parse(line), "args");
        return typeof args === "object" && args !== null && JSON.stringify(Reflect.get(args, "id")) === id ? [{ at, outcome: JSON.stringify(Reflect.get(args, "outcome")) }] : [];
      });
      const call = String(Reflect.get(JSON.parse(tape[releasing].line), "id"));
      const freedAt = tape.findIndex(({ way, line }) => way === "← host" && line.startsWith(`{"id":${call},`));
      expect(heard).toBeGreaterThanOrEqual(0);
      expect(heard).toBeLessThan(releasing);
      expect(answers.length).toBeGreaterThanOrEqual(1);
      expect(new Set(answers.map(({ outcome }) => outcome))).toEqual(new Set([JSON.stringify({ kind: "applied", revision: null })]));
      expect(freedAt).toBeGreaterThan(releasing);
      expect(answers[0].at).toBeGreaterThan(freedAt);
    });
  });
});

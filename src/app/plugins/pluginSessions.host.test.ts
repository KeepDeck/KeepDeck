// @vitest-environment happy-dom
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { afterEach, describe, expect, it } from "vitest";
import type { PluginSessions } from "@keepdeck/plugin-api";
import { callsOf, useHost } from "../../testing/host/host";
import { startDeck, type Deck } from "../../testing/host/deck";

/**
 * A plugin's own processes, end to end on the app itself: started through
 * the door a plugin is handed — no pane's, leased by the machine in the
 * workspace on screen — in a folder of the plugin's choosing, as a fork's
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
    await d.workspaceUp();
    const sessions: PluginSessions | null = d.stub.sessions;
    if (!sessions) throw new Error("the stub plugin was handed no process door");
    return { d, sessions };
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
});

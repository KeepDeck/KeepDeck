// @vitest-environment happy-dom
import { afterEach, describe, expect, it } from "vitest";
import { BANNER_OPENED_EVENT } from "../ipc/notify";
import { useHost } from "../testing/host/host";
import { startDeck, type Deck } from "../testing/host/deck";
import { STUB_AGENT } from "../testing/host/stubPlugin";

/**
 * The page's whole runtime on the app itself: its doors, its machine, its
 * plans and its sessions, with the stub agent for a CLI.
 */
describe("the page on the host", () => {
  const host = useHost();
  let deck: Deck | null = null;

  afterEach(() => {
    deck?.dispose();
    deck = null;
  });

  it("makes a project and an agent in it, and the agent starts and binds its conversation", async () => {
    deck = await startDeck(host());
    const { runtime } = deck;
    const made = await runtime.orchestrator.createProject({ name: "ws", folders: [host().work], worktreeBaseDir: null });
    expect(made.kind).toBe("accepted");
    const project = runtime.deckStore.getSnapshot().projects[0];
    if (!project) throw new Error("no project on the deck");
    const added = await runtime.orchestrator.createTeam({
      project: { id: project.id, instance: project.instance },
      name: "",
      site: { kind: "existing", cwd: host().work },
      member: { pane: { agentType: STUB_AGENT }, role: "lead", asker: "agent" },
    });
    expect(added.kind).toBe("accepted");
    await host().until("the agent bound its conversation", () => runtime.deckStore.getSnapshot().projects[0]?.panes[0]?.session !== undefined, 15_000);
  });

  it("hears of system banners opened while it lives, and no longer", async () => {
    const asked = (command: string) =>
      host().tape.some(({ way, line }) => way === "page →" && line.startsWith(`{"cmd":"plugin:event|${command}"`) && line.includes(`"event":"${BANNER_OPENED_EVENT}"`));
    deck = await startDeck(host());
    await host().until("the page listens to banners", () => asked("listen"));
    expect(asked("unlisten")).toBe(false);
    deck.dispose();
    deck = null;
    await host().until("the page stops listening", () => asked("unlisten"));
  });
});

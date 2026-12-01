// @vitest-environment happy-dom
import { afterEach, describe, expect, it } from "vitest";
import { toolNameOf } from "../../domain/mcp";
import { startDeck, type Deck } from "../../testing/host/deck";
import { useHost } from "../../testing/host/host";
import { STUB_COMMAND, STUB_PLUGIN_ID } from "../../testing/host/stubPlugin";

/**
 * A plugin's own command, end to end on the app itself: the plugin
 * registers it as plugins do, and an agent that calls it by name over the
 * deck's MCP socket is refused — a plugin's command acts for the person,
 * and no agent is lent the person's hand.
 */
describe("a plugin's command, on the host", () => {
  const host = useHost();
  let deck: Deck | null = null;

  afterEach(() => {
    deck?.dispose();
    deck = null;
  });

  it("is the person's: an agent calling it by name is refused, saying whose it is, and nothing runs", async () => {
    const d = (deck = await startDeck(host()));
    const id = `${STUB_PLUGIN_ID}.${STUB_COMMAND}`;
    const { paneId } = await d.agentUp();
    // Not offered: the deck's own tools are, and not the plugin's.
    const offered = await d.tools(paneId);
    expect(offered).toContain(toolNameOf("team.add"));
    expect(offered).not.toContain(toolNameOf(id));
    // Named as the plugin's: the registry holds it, registered through the
    // plugin's door — and the agent is not offered it.
    expect(await d.ask(paneId, id, {})).toEqual({
      ok: false,
      error: { message: `"${toolNameOf(id)}" is the ${STUB_PLUGIN_ID} plugin's command — a plugin's command acts for the person, and is not offered to agents` },
    });
    expect(d.journal().some((entry) => entry.commandId === id)).toBe(false);
  });
});

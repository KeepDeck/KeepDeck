// @vitest-environment happy-dom
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { afterEach, describe, expect, it } from "vitest";
import { DECK_STATE_VERSION } from "../domain/deck";
import { startDeck, type Deck } from "../testing/host/deck";
import { useHost } from "../testing/host/host";
import { STUB_AGENT } from "../testing/host/stubPlugin";

describe("closing a project's session journal", () => {
  const host = useHost();
  let deck: Deck | undefined;
  afterEach(() => deck?.dispose());

  it("cleans a short old journal and a newly closed project while its other histories survive relaunch", async () => {
    const h = host();
    const journal = join(h.home, "journal.jsonl");
    const file = join(h.home, "deck.json");
    const text = () => readFileSync(journal, "utf8");
    const at = "2026-07-18T10:00:00.000Z";
    const record = (wsId: string, sessionId: string) => JSON.stringify({
      e: "record", v: 1, wsId,
      record: { agent: STUB_AGENT, sessionId, state: "closed", cwd: h.work, boundAt: at, endedAt: at },
    }) + "\n";
    const active = record("ws-active", "active-session");
    const archived = record("ws-archived", "archived-session");
    const orphan = record("ws-unconfirmed", "unconfirmed-session");
    const closing = record("ws-closing", "closing-session");
    const old = JSON.stringify({
      e: "record", v: 1, wsId: "ws-old",
      record: {
        agent: STUB_AGENT, sessionId: "old-session", paneId: "p2", state: "live", cwd: h.work, boundAt: at,
        ran: { choice: { id: "original" }, at, before: true },
      },
    }) + "\n";
    const deleted = JSON.stringify({ e: "wsDeleted", v: 1, wsId: "ws-old", at }) + "\n";
    writeFileSync(journal, old + active + archived + closing + deleted + orphan);
    writeFileSync(file, JSON.stringify({
      version: DECK_STATE_VERSION, minVersion: 19, activeId: "ws-active",
      workspaces: [
        { id: "ws-active", name: "Active", worktreeBaseDir: null, folders: [{ id: "root", path: h.work }], panes: [] },
        { id: "ws-archived", name: "Archived", worktreeBaseDir: null, folders: [], panes: [], archived: { at, phase: "archived" } },
        { id: "ws-closing", name: "Closing", worktreeBaseDir: null, folders: [], panes: [] },
      ],
    }));

    const first = deck = await startDeck(h);
    await h.until("old closed project is removed from the file", () => text() === active + archived + closing + orphan);
    const workspace = first.runtime.deckStore.getSnapshot().workspaces.find(({ id }) => id === "ws-closing");
    if (!workspace) throw new Error("Missing project to close");
    const consent = await first.consentFor({
      kind: "closeWorkspace", workspace: workspace.id, consent: { stops: [], folders: [], tickets: [] },
    });
    const save = h.hold({ request: "deck_state_save" });
    const prune = h.hold({ request: "journal_prune" });
    expect(await first.runtime.orchestrator.close({ kind: "workspace", workspace, consent })).toMatchObject({ kind: "accepted" });
    await save.caught;
    expect(readFileSync(file, "utf8")).toContain('"id":"ws-closing"');
    expect(text()).toContain(closing + orphan);
    expect(text()).toContain('"wsClosing"');
    save.release();
    await prune.caught;
    expect(await first.runtime.folderUsage(first.workspace(), "root")).toMatchObject({ kind: "unknown" });
    prune.release();
    await h.until("only preserved rows remain", () => text() === active + archived + orphan);
    await h.until("folder usage can confirm the surviving journal", async () =>
      (await first.runtime.folderUsage(first.workspace(), "root")).kind === "inUse");
    await first.deckSaved();
    first.dispose();
    deck = undefined;

    await h.relaunch("quit");
    const second = deck = await startDeck(h);
    await h.until("both kept histories are restored", () => {
      const { records } = second.runtime.deckStore.getSnapshot().journal;
      return records["ws-active"]?.[0]?.sessionId === "active-session" &&
        records["ws-archived"]?.[0]?.sessionId === "archived-session";
    });
    expect(second.runtime.deckStore.getSnapshot().journal.records["ws-closing"]).toBeUndefined();
    expect(text()).toBe(active + archived + orphan);
  });
});

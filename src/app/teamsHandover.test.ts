import { describe, expect, it, vi } from "vitest";
import type { SessionRecord } from "../domain/journal";
import type { KnownTeams } from "../ipc/generated/usage/KnownTeams";
import type { StoredJournal } from "./journalPersistence";
import { handOverTeams, type TeamsHandoverPorts } from "./teamsHandover";

const T = "2026-07-18T10:00:00.000Z";
const record = (sessionId: string, over: Partial<SessionRecord> = {}): SessionRecord => ({
  agent: "claude", sessionId, cwd: "/repo", boundAt: T, ...over, state: "closed", endedAt: T,
});

function ports(over: Partial<Omit<TeamsHandoverPorts, "send" | "warn">> = {}) {
  const send = vi.fn<(known: KnownTeams) => Promise<void>>(() => Promise.resolve());
  const warn = vi.fn<(message: string) => void>();
  const read: StoredJournal = { records: {}, foreign: false };
  return {
    deckLoaded: Promise.resolve("loaded" as const),
    journalRead: Promise.resolve(read),
    workspaces: () => [{ id: "ws-1", name: "KeepDeck" }],
    send,
    warn,
    ...over,
  };
}

describe("what the ledger is told of teams", () => {
  it("is every record of the file, and each workspace's name", async () => {
    const records = {
      "ws-1": [record("a", { team: "statistics", branch: "kd/1" }), record("b", { boundAt: "some day" })],
      "ws-gone": [record("c", { team: "old" })],
    };
    const told = ports({ journalRead: Promise.resolve({ records, foreign: true }) });
    await handOverTeams(told);
    const at = Date.parse(T);
    expect(told.send.mock.calls).toEqual([[{
      deck: "loaded",
      workspaces: { "ws-1": "KeepDeck" },
      journal: {
        foreign: true,
        bindings: [
          { agent: "claude", session: "a", workspaceId: "ws-1", branch: "kd/1", at, team: "statistics" },
          { agent: "claude", session: "b", workspaceId: "ws-1", branch: null, at: null, team: null },
          { agent: "claude", session: "c", workspaceId: "ws-gone", branch: null, at, team: "old" },
        ],
      },
    }]]);
  });

  it("is that the journal could not be read, not an empty one", async () => {
    const told = ports({ journalRead: Promise.resolve(null) });
    await handOverTeams(told);
    expect(told.send.mock.calls[0]?.[0].journal).toBeNull();
  });

  it("is how the deck was read, with the names it has by then", async () => {
    let loaded: (load: "quarantined") => void = () => {};
    let names = [{ id: "ws-1", name: "before" }];
    const told = ports({ deckLoaded: new Promise((resolve) => (loaded = resolve)), workspaces: () => names });
    const handed = handOverTeams(told);
    await Promise.resolve();
    expect(told.send).not.toHaveBeenCalled();
    names = [];
    loaded("quarantined");
    await handed;
    expect(told.send.mock.calls[0]?.[0]).toMatchObject({ deck: "quarantined", workspaces: {} });
  });

  it("only warns when the ledger cannot be told", async () => {
    const told = ports();
    told.send.mockRejectedValue(new Error("no door"));
    await handOverTeams(told);
    expect(told.warn).toHaveBeenCalledOnce();
  });
});

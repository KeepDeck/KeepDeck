import type { DeckLoad } from "../domain/lifecycle";
import type { KnownTeams } from "../ipc/generated/usage/KnownTeams";
import type { SessionBinding } from "../ipc/generated/usage/SessionBinding";
import type { StoredJournal } from "./journalPersistence";
import { errorMessage } from "@keepdeck/plugin-api";

export interface TeamsHandoverPorts {
  /** How the stored deck was read, once it was. */
  deckLoaded: Promise<DeckLoad>;
  /** The session journal's file, once it was read; null when it could not
   * be. */
  journalRead: Promise<StoredJournal | null>;
  /** The deck's workspaces as they are now. */
  workspaces(): readonly { id: string; name: string }[];
  send(known: KnownTeams): Promise<void>;
  warn(message: string): void;
}

/**
 * Hand the ledger what this start knows of teams, once: how the deck was
 * read, its workspaces' names, and the session journal as its FILE has it —
 * a live journal that began empty looks as good as one that was read. What
 * old usage gets from that, and whether it may, the ledger decides.
 */
export async function handOverTeams(ports: TeamsHandoverPorts): Promise<void> {
  const [deck, journal] = await Promise.all([ports.deckLoaded, ports.journalRead]);
  try {
    await ports.send({
      deck,
      workspaces: Object.fromEntries(ports.workspaces().map(({ id, name }) => [id, name])),
      journal: journal && { bindings: bindingsOf(journal), foreign: journal.foreign },
    });
  } catch (error) {
    // The next start hands it over again.
    ports.warn(`the ledger was not told of teams: ${errorMessage(error)}`);
  }
}

function bindingsOf({ records }: StoredJournal): SessionBinding[] {
  return Object.entries(records).flatMap(([workspaceId, list]) =>
    list.map((record) => {
      const at = Date.parse(record.boundAt);
      return {
        agent: record.agent,
        session: record.sessionId,
        workspaceId,
        branch: record.branch ?? null,
        at: Number.isFinite(at) ? at : null,
        team: record.team ?? null,
      };
    }),
  );
}

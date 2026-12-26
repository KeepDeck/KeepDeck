import { roleOfSeat, type TeamSeat } from "../domain/mail";
import { rolesSession } from "../ipc/roleSession";
import { roleFormsOf } from "../presentation/roleInstructions";
import { getRoleCatalog } from "./roleCatalogManager";
import { peekPaneSpawnSpec } from "./spawnSpecs";
import type { AcceptedBinding } from "./sessionBinding";
import type { RoleSessionEvent } from "../ipc/generated/roles/RoleSessionEvent";

export interface RoleOffer {
  text: string;
  replied(delivered: boolean): Promise<void>;
}

/** Serialize short IPC transitions for one terminal. Never hold a slot
 * while rendering a response or waiting for the hook to receive it. */
export function createRoleDelivery(
  seat: (pane: string) => TeamSeat | null,
  enabled: (pane: string) => boolean,
) {
  const running = new Map<number, Promise<unknown>>();

  function send(pane: string, terminal: number, event: RoleSessionEvent) {
    const coverage = peekPaneSpawnSpec(pane)?.roleCoverage ?? "history";
    const run = () => rolesSession(pane, terminal, coverage, event);
    // A numbered acknowledgement is idempotent. Retry a lost IPC once,
    // before another observation can race it. Never replay a claim.
    const sent = (running.get(terminal) ?? Promise.resolve()).then(run)
      .catch(() => event.kind === "replied" ? run() : null)
      .catch(() => null);
    running.set(terminal, sent);
    void sent.then(() => {
      if (running.get(terminal) === sent) running.delete(terminal);
    });
    return sent;
  }

  return {
    enabled,
    bound({ paneId, terminalId, sessionId }: AcceptedBinding) {
      if (terminalId !== undefined && enabled(paneId)) void send(paneId, terminalId, { kind: "bound", conversation: sessionId });
    },

    measured(pane: string, terminal: number, conversation: string, tokens: number) {
      if (enabled(pane)) void send(pane, terminal, { kind: "observe", conversation, compacted: false, tokens, canDeliver: false });
    },

    /** The conversation's store recorded a compaction. It asks for nothing:
     * the full role, or its core, waits for the next hook that can carry it. */
    compacted(pane: string, terminal: number, conversation: string) {
      if (enabled(pane)) void send(pane, terminal, { kind: "observe", conversation, compacted: true, tokens: null, canDeliver: false });
    },

    async offer(pane: string, terminal: number, observation: { conversation: string; compacted: boolean; installed?: false }): Promise<RoleOffer | null> {
      if (!enabled(pane)) return null;
      const { conversation, compacted, installed } = observation;
      const delivery = await send(pane, terminal, {
        kind: "observe", conversation, compacted, tokens: null, canDeliver: true,
        ...(installed === false && { installed }),
      });
      if (!delivery) return null;
      const replied = async (delivered: boolean) => {
        await send(pane, terminal, { kind: "replied", number: delivery.number, delivered });
      };
      // Only now read the current charter and grants. A launch plan can
      // still contain an older system prompt from the same assignment.
      const current = seat(pane);
      const catalog = getRoleCatalog();
      if (current && catalog) {
        const forms = roleFormsOf(catalog, roleOfSeat(current)?.role.id ?? null);
        const text = delivery.form === "full" ? forms.full : forms.reminder;
        if (text) return { text, replied };
      }
      await replied(false);
      return null;
    },
  };
}

export type RoleDelivery = ReturnType<typeof createRoleDelivery>;

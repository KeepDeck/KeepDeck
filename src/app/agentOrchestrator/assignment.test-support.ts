import { maybeRecord, present } from "@keepdeck/plugin-api/testing";
import { expect } from "vitest";
import type { Deck } from "../../testing/host/deck";

// A snapshot can still carry a refused move of this pane under an earlier role.
export function assignmentCommand(commands: readonly unknown[], pane: string, requestedRole?: string | null): unknown {
  const matching = commands.filter(command => {
    const row = maybeRecord(command);
    return row?.pane === pane && (requestedRole === undefined || row.role === requestedRole);
  });
  expect(matching).toHaveLength(1);
  return matching[0];
}

export function assignmentOf(deck: Deck, pane: string): string {
  const uuid = present(deck.pane(pane).team.assignmentUuid, "assignment UUID for " + pane);
  expect(uuid).toMatch(/^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/);
  return uuid;
}

export function expectAssignment(deck: Deck, pane: string, teamId: string, role: string): string {
  const assignmentUuid = assignmentOf(deck, pane);
  expect(deck.pane(pane).team).toEqual({ teamId, role, roleId: null, assignmentUuid });
  return assignmentUuid;
}

import { vi } from "vitest";
import type { Admission } from "../../ipc/generated/roles/Admission";
import type { Judged } from "../../ipc/generated/roles/Judged";
import type { Reassignment } from "../../ipc/generated/roles/Reassignment";
import type { Seat } from "../../ipc/generated/roles/Seat";
import type { Seating } from "../../ipc/generated/roles/Seating";
import type { RosterDoors } from "../../ipc/roles";

/** The role catalog's verdict, as its doors answer it. */
export const judged = <T,>(verdict: T): Judged<T> => ({ catalog: "c-1", verdict });

/** The seat at `address`, naming no role beside it. */
export const at = (address: string): Seat => ({ address, roleId: null });

/**
 * The role catalog's doors, as the deck's owner asks them: by default each
 * member seated under the address asked, a moved member keeping its own
 * seat, and a role change taking the role asked as its address. Who may
 * stand on a team is the catalog's, tested in `keepdeck-roles`; a test of
 * the owner holds what it does with an answer — what it asks, what it
 * writes, and when.
 */
export function rosterDoors() {
  return {
    admit: vi.fn(async (_held: readonly Seat[], asks: readonly (string | null)[]) => judged<Seating>({ kind: "seated", seats: asks.map((asked) => at(asked ?? "")) })),
    carry: vi.fn(async (_held: readonly Seat[], seat: Seat) => judged<Admission>({ kind: "admitted", seat })),
    open: vi.fn(async () => judged([])),
    boardRunners: vi.fn(async () => judged([])),
    reassign: vi.fn(async (_caller: Seat, _others: readonly Seat[], _current: Seat, asked: string) => judged<Reassignment>({ kind: "admitted", seat: at(asked.trim().toLowerCase()) })),
  } satisfies RosterDoors;
}

import { roleById, roleOfSeat, type TeamSeat } from "../../domain/mail";
import { roleFormsOf } from "../../presentation/roleInstructions";
import { getRoleCatalog } from "../roleCatalogManager";
import type { PaneSpawnFacts } from "./plan";

/** Existing panes have a seat. A continuation is prepared before admission
 * and carries the requested role id or address. Its actual seat is checked
 * against the plan when admission completes. */
export function launchRole(member: TeamSeat | string): Pick<PaneSpawnFacts, "role" | "roleId"> {
  const catalog = getRoleCatalog();
  if (!catalog) return {};
  const role = typeof member === "string"
    ? roleById(member) ?? roleOfSeat({ address: member, roleId: null })?.role
    : roleOfSeat(member)?.role;
  if (!role && typeof member === "string") return {};
  const roleId = role?.id ?? null;
  return { roleId, role: roleFormsOf(catalog, roleId).full };
}

/** Plans from an older host have no assignment. A recorded null is an
 * existing seat with no known role and only the common instructions. */
export function matchesPlannedRole(planned: string | null | undefined, seat: TeamSeat): boolean {
  return planned === undefined || planned === (roleOfSeat(seat)?.role.id ?? null);
}

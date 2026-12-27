import { invoke } from "@tauri-apps/api/core";
import type { RoleCoverage } from "./generated/roles/RoleCoverage";
import type { RoleDelivery } from "./generated/roles/RoleDelivery";
import type { RoleSessionEvent } from "./generated/roles/RoleSessionEvent";

/** The terminal is the one the bridge admitted. A subsequent launch on
 * the same pane cannot consume this launch's acknowledgement. */
export function rolesSession(
  pane: string,
  terminal: number,
  coverage: RoleCoverage,
  event: RoleSessionEvent,
): Promise<RoleDelivery | null> {
  return invoke("roles_session", { pane, terminal, coverage, event });
}

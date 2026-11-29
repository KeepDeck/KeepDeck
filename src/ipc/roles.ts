import { Channel, invoke } from "@tauri-apps/api/core";
import type { Admission } from "./generated/roles/Admission";
import type { Asked } from "./generated/roles/Asked";
import type { ChangeForm } from "./generated/roles/ChangeForm";
import type { Judged } from "./generated/roles/Judged";
import type { OpenRole } from "./generated/roles/OpenRole";
import type { RoleCatalog } from "./generated/roles/RoleCatalog";
import type { Roster } from "./generated/roles/Roster";
import type { Seating } from "./generated/roles/Seating";

/** The role catalog, on one channel from now: as it stands once the folder
 * was read, and every change of it, in the order it was told. Once per page
 * life. */
export async function rolesSubscribe(onCatalog: (catalog: RoleCatalog) => void): Promise<void> {
  const channel = new Channel<RoleCatalog>();
  channel.onmessage = onCatalog;
  await invoke("roles_subscribe", { onCatalog: channel });
}

/** Ask a change of the role files, as the person typed it: answered once it
 * is written and read back, or refused with its code. */
export async function rolesChange(change: ChangeForm): Promise<Asked> {
  return await invoke<Asked>("roles_change", { change });
}

/** A brief with the catalog of `fingerprint` reached someone. */
export async function rolesRebriefed(fingerprint: string): Promise<void> {
  await invoke("roles_rebriefed", { fingerprint });
}

/** The doors that judge a team, each given the team's addresses as they
 * stand and answered against the catalog it names. */
export interface RosterDoors {
  /** Members asked onto a team holding `held`, together and in order —
   * each a role or an address, or none. */
  admit(held: readonly string[], asks: readonly (string | null)[]): Promise<Judged<Seating>>;
  /** The address a member moved onto a team holding `held` keeps. */
  carry(held: readonly string[], address: string): Promise<Judged<Admission>>;
  /** The roles a team holding `held` takes its next member under. */
  open(held: readonly string[]): Promise<Judged<OpenRole[]>>;
  /** What a team's `addresses` come to. */
  shape(addresses: readonly string[]): Promise<Judged<Roster>>;
}

export const rosterDoors: RosterDoors = {
  admit: async (held, asks) => await invoke<Judged<Seating>>("roles_admit", { held, asks }),
  carry: async (held, address) => await invoke<Judged<Admission>>("roles_carry", { held, address }),
  open: async (held) => await invoke<Judged<OpenRole[]>>("roles_open", { held }),
  shape: async (addresses) => await invoke<Judged<Roster>>("roles_shape", { addresses }),
};

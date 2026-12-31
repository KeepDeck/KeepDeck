import { Channel, invoke } from "@tauri-apps/api/core";
import type { AddressBook } from "./generated/roles/AddressBook";
import type { Admission } from "./generated/roles/Admission";
import type { Asked } from "./generated/roles/Asked";
import type { Capability } from "./generated/roles/Capability";
import type { ChangeForm } from "./generated/roles/ChangeForm";
import type { CommandAsked } from "./generated/roles/CommandAsked";
import type { CommandForm } from "./generated/roles/CommandForm";
import type { ControlRefusal } from "./generated/roles/ControlRefusal";
import type { DraftInstructions } from "./generated/roles/DraftInstructions";
import type { Judged } from "./generated/roles/Judged";
import type { OpenRole } from "./generated/roles/OpenRole";
import type { Place } from "./generated/roles/Place";
import type { Preview } from "./generated/roles/Preview";
import type { Reach } from "./generated/roles/Reach";
import type { Reassignment } from "./generated/roles/Reassignment";
import type { Resolved } from "./generated/roles/Resolved";
import type { RoleCatalog } from "./generated/roles/RoleCatalog";
import type { Seat } from "./generated/roles/Seat";
import type { Seating } from "./generated/roles/Seating";
import type { Sender } from "./generated/roles/Sender";
import type { SpawnRefusal } from "./generated/roles/SpawnRefusal";
import type { Asker } from "./generated/shell/Asker";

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

/** Make a role as a command's arguments say it, asked by `asker` — an agent
 * beside `held`, the seats every pane on the deck holds: answered once it is
 * written and read back, or refused with its code; a fault of the arguments
 * before anything is asked. */
export async function rolesCreate(asker: Asker, held: readonly Seat[], form: CommandForm): Promise<CommandAsked> {
  return await invoke<CommandAsked>("roles_create", { asker, held, form });
}

/** Who `to` names for `sender`, as far as `reach` goes, on the deck as
 * `book` says it: a pane, or the code why none. */
export async function rolesResolve(book: AddressBook, sender: Sender, to: string, reach: Reach): Promise<Resolved> {
  return await invoke<Resolved>("roles_resolve", { book, sender, to, reach });
}

/** What a role made under `label` at `place` would come to, as the folder
 * stands: the id and pseudonym it would take, or the create's refusal. */
export async function rolesPreview(label: string, place: Place): Promise<Judged<Preview>> {
  return await invoke<Judged<Preview>>("roles_preview", { label, place });
}

/** What the holder of a role typed so would be told, were it saved: its
 * sections, and its charter as a save would split it. */
export async function rolesInstructions(core: string, details: string, grants: readonly Capability[]): Promise<DraftInstructions> {
  return await invoke<DraftInstructions>("roles_instructions", { core, details, grants });
}

/** Whether `asker` may start an agent under `role` onto team `onto`, which
 * holds `held` — as the first of a new team, for null: the catalog's
 * refusal, or null when it may. */
export async function rolesSpawn(asker: Asker, onto: string | null, held: readonly Seat[], role: string): Promise<SpawnRefusal | null> {
  return (await invoke<Judged<SpawnRefusal | null>>("roles_spawn", { asker, onto, held, role })).verdict;
}

/** Whether `asker` may control `team` and the agents on it: the catalog's
 * refusal, or null when it may. */
export async function rolesControl(asker: Asker, team: string): Promise<ControlRefusal | null> {
  return (await invoke<Judged<ControlRefusal | null>>("roles_control", { asker, team })).verdict;
}

/** The doors that judge a team, each given the team's seats as they stand
 * and answered against the catalog it names. */
export interface RosterDoors {
  /** Members asked onto a team holding `held`, together and in order —
   * each a role or an address, or none. */
  admit(held: readonly Seat[], asks: readonly (string | null)[]): Promise<Judged<Seating>>;
  /** The seat a member moved onto a team holding `held` keeps. */
  carry(held: readonly Seat[], seat: Seat): Promise<Judged<Admission>>;
  /** The roles a team holding `held` takes its next member under. */
  open(held: readonly Seat[]): Promise<Judged<OpenRole[]>>;
  /** Who runs the board of a team holding `held`: the head's place first,
   * then in the team's order. */
  boardRunners(held: readonly Seat[]): Promise<Judged<Seat[]>>;
  /** The seat a member at `current` takes when `caller`, a member of its
   * team, changes its role to `asked` — the rest of its team holding
   * `others` — or why not, the caller's powers among it. */
  reassign(caller: Seat, others: readonly Seat[], current: Seat, asked: string): Promise<Judged<Reassignment>>;
}

export const rosterDoors: RosterDoors = {
  admit: async (held, asks) => await invoke<Judged<Seating>>("roles_admit", { held, asks }),
  carry: async (held, seat) => await invoke<Judged<Admission>>("roles_carry", { held, seat }),
  open: async (held) => await invoke<Judged<OpenRole[]>>("roles_open", { held }),
  boardRunners: async (held) => await invoke<Judged<Seat[]>>("roles_board_runners", { held }),
  reassign: async (caller, others, current, asked) => await invoke<Judged<Reassignment>>("roles_reassign", { caller, others, current, asked }),
};

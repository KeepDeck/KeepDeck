import { Channel, invoke } from "@tauri-apps/api/core";
import type { Asked } from "./generated/roles/Asked";
import type { CatalogTold } from "./generated/roles/CatalogTold";
import type { ChangeForm } from "./generated/roles/ChangeForm";

/** The role catalog, on one channel from now: as it stands once the folder
 * was read, and every change of it, each numbered above the one before.
 * Once per page life. */
export async function rolesSubscribe(onCatalog: (told: CatalogTold) => void): Promise<void> {
  const channel = new Channel<CatalogTold>();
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

import type { Settings } from "../domain/settings";
import type { Permission } from "../ipc/generated/banners/Permission";

/** What the settings page says of banners it cannot show. */
export interface BannerPermissionView {
  hint: string;
  /** macOS would ask the person: "Allow notifications" is offered. */
  canAsk: boolean;
}

const WORDS: Record<Exclude<Permission, "allowed">, string> = {
  notAsked: "KeepDeck doesn't have the OS's permission to show banners yet",
  denied: "The OS is blocking KeepDeck's notifications — allow them in System Settings → Notifications",
  unavailable: "The OS shows no banners for this copy of KeepDeck",
};

type Prefs = Pick<Settings["notifications"], "enabled" | "mode">;

/** Whether `prefs` want banners at all: only then is the OS asked anything. */
export function wantsBanners(prefs: Prefs): boolean {
  return prefs.enabled && prefs.mode !== "app";
}

/** What is said of the `permission` to show banners; null while they are
 * allowed, not wanted, or it is not known yet. */
export function bannerPermissionView(permission: Permission | null, prefs: Prefs): BannerPermissionView | null {
  if (permission === null || permission === "allowed" || !wantsBanners(prefs)) return null;
  const lost = prefs.mode === "system" ? "nothing will be shown" : "only the bell shows them";
  // Nothing the person does changes what is not there: no "until then".
  const tail = permission === "unavailable" ? `; ${lost}.` : `; until then ${lost}.`;
  return { hint: `${WORDS[permission]}${tail}`, canAsk: permission === "notAsked" };
}

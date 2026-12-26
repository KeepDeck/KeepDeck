import type { Settings } from "../domain/settings";
import type { Permission } from "../ipc/generated/banners/Permission";

/** What the settings page says of banners it cannot show. */
export interface BannerPermissionView {
  hint: string;
  /** macOS may yet ask the person: "Allow notifications" is offered. */
  canAsk: boolean;
}

const WORDS: Record<Exclude<Permission, "allowed">, string> = {
  notAsked: "KeepDeck doesn't have the OS's permission to show banners yet",
  denied: "The OS is blocking KeepDeck's notifications — allow them in System Settings → Notifications",
  unavailable: "The OS shows no banners for this copy of KeepDeck",
  noAnswer: "The OS hasn't said whether KeepDeck may show banners",
};

type Prefs = Pick<Settings["notifications"], "enabled" | "mode">;

/** Whether `prefs` want banners at all: only then is the OS asked anything. */
export function wantsBanners(prefs: Prefs): boolean {
  return prefs.enabled && prefs.mode !== "app";
}

/** What comes before what is lost: for how long, or whether it is. */
const TAILS: typeof WORDS = {
  notAsked: "until then ",
  denied: "until then ",
  // Nothing the person does changes what is not there.
  unavailable: "",
  noAnswer: "if it may not, ",
};

/** What is said of the `permission` to show banners; null while they are
 * allowed, not wanted, or it is not known yet. */
export function bannerPermissionView(permission: Permission | null, prefs: Prefs): BannerPermissionView | null {
  if (permission === null || permission === "allowed" || !wantsBanners(prefs)) return null;
  const lost = prefs.mode === "system" ? "nothing will be shown" : "only the bell shows them";
  return { hint: `${WORDS[permission]}; ${TAILS[permission]}${lost}.`, canAsk: permission === "notAsked" || permission === "noAnswer" };
}

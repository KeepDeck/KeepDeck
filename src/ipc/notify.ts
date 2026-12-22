import { isPermissionGranted, requestPermission } from "@tauri-apps/plugin-notification";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { log } from "./log";
import { errorMessage } from "@keepdeck/plugin-api";

/**
 * System (OS) notifications. The app sends each banner itself (`banners.rs`),
 * asks for the permission as it does, and says when one is opened. There is
 * no other way to send one: a person who denied the permission is shown none.
 *
 * The settings page still reads and asks the grant through
 * `tauri-plugin-notification`, which knows nothing of a denial. The grant is
 * re-read on every use (it is the OS's fact, not ours — the user can flip it
 * in System Settings mid-run). What IS cached is the one-time PROMPT: macOS
 * asks once per install, a denial is final until System Settings, so
 * repeating `requestPermission` is pure noise.
 */

let prompted: Promise<void> | null = null;

/** Whether the OS currently lets this app post notifications — a fresh,
 * pure read, NEVER prompts. The honest-status probe for settings UI. */
export function notificationPermissionGranted(): Promise<boolean> {
  return isPermissionGranted().catch((e) => {
    log.warn("web:notify", `permission probe failed: ${errorMessage(e)}`);
    return false;
  });
}

/** Whether the OS lets this app post notifications, asking (at most once per
 * run) if it currently doesn't. Re-reads the grant after the ask, so a
 * System-Settings flip is honored on the next call. */
export async function ensureNotificationPermission(): Promise<boolean> {
  if (await notificationPermissionGranted()) return true;
  prompted ??= requestPermission()
    .then(() => undefined)
    .catch((e) => {
      log.warn("web:notify", `permission request failed: ${errorMessage(e)}`);
    });
  await prompted;
  return notificationPermissionGranted();
}

/** The event a banner opened is told by, its id the payload — the IPC
 * contract with `src-tauri/src/banners.rs` (OPENED_EVENT). */
export const BANNER_OPENED_EVENT = "deck://banner-opened";

/** Hear each banner the person opens, by the id it was sent under; resolves
 * to an unlisten fn. */
export function onBannerOpened(handler: (id: string) => void): Promise<() => void> {
  return listen<string>(BANNER_OPENED_EVENT, ({ payload }) => handler(payload));
}

/** A system banner. */
export interface SystemBanner {
  /** What it is told by when opened. */
  id: string;
  title: string;
  body?: string;
  /** What it is about. While the person has not answered whether KeepDeck may
   * show banners, the same words on the same matter wait only once. */
  tag?: string;
}

/** Show a banner, and whether the person was told by it: false where macOS
 * shows none — a denied permission, a dev build. Answers once macOS has, and
 * the first time once the person has. */
export function showBanner({ id, title, body, tag }: SystemBanner): Promise<boolean> {
  return invoke<boolean>("banner_show", { id, title, body: body ?? null, tag: tag ?? null });
}

/** [`showBanner`] that never throws: one that failed told nobody, and is
 * logged; a refusal is logged by the app. */
export function sendSystemNotification(banner: SystemBanner): Promise<boolean> {
  return showBanner(banner).catch((e) => {
    log.warn("web:notify", `banner failed: ${errorMessage(e)}`);
    return false;
  });
}

/** Test hook: forget that the run already prompted. */
export function resetNotifyIpc(): void {
  prompted = null;
}

import {
  isPermissionGranted,
  requestPermission,
  sendNotification,
} from "@tauri-apps/plugin-notification";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { log } from "./log";
import { errorMessage } from "@keepdeck/plugin-api";

/**
 * System (OS) notifications — the app's own sender (`banners.rs`), whose
 * banner says when it is opened, over `tauri-plugin-notification`, which
 * holds the permission and sends what the app cannot. The OS's grant state is re-read on every use
 * (it is the OS's fact, not ours — the user can flip it in System Settings
 * mid-run, and a cached boolean would keep banners dead after a grant while
 * the settings page truthfully shows "allowed"). What IS cached is the
 * one-time PROMPT: macOS asks once per install, a denial is final until
 * System Settings, so repeating `requestPermission` is pure noise.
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
 * to an unlisten fn. A banner the plugin sent is never told of. */
export function onBannerOpened(handler: (id: string) => void): Promise<() => void> {
  return listen<string>(BANNER_OPENED_EVENT, ({ payload }) => handler(payload));
}

/** Whether the app sent the banner itself; false leaves it to the plugin. */
export function showBanner(id: string, title: string, body?: string): Promise<boolean> {
  return invoke<boolean>("banner_show", { id, title, body: body ?? null });
}

/** Post a system banner under `id`, which it is told by when opened.
 * Fire-and-forget: a failure (or denied permission) is logged, never thrown
 * — the in-app center is the fallback record. */
export function sendSystemNotification(id: string, title: string, body?: string): void {
  void ensureNotificationPermission().then(async (granted) => {
    if (!granted) return;
    const shown = await showBanner(id, title, body).catch((e) => {
      log.warn("web:notify", `own banner failed, the plugin sends it: ${errorMessage(e)}`);
      return false;
    });
    if (shown) return;
    try {
      sendNotification(body === undefined ? { title } : { title, body });
    } catch (e) {
      log.warn("web:notify", `send failed: ${errorMessage(e)}`);
    }
  });
}

/** Test hook: forget that the run already prompted. */
export function resetNotifyIpc(): void {
  prompted = null;
}

import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { log } from "./log";
import type { Permission } from "./generated/banners/Permission";
import { errorMessage } from "@keepdeck/plugin-api";

/**
 * System (OS) notifications. The app sends each banner itself (`banners.rs`),
 * asks for the permission as it does, and says when one is opened. There is
 * no other way to send one: a person who denied the permission is shown none.
 *
 * What the OS allows is its fact, not ours — the person can change it in
 * System Settings mid-run — so it is read anew each time and kept nowhere.
 */

/** What the OS allows now — a pure read, NEVER prompts. */
export function bannerPermission(): Promise<Permission> {
  return permissionBy("banner_permission");
}

/** Have the OS ask the person, and what it allows then: it asks once, and a
 * denial is final until System Settings. Answers once the person has, or has
 * left the question alone. */
export function askBannerPermission(): Promise<Permission> {
  return permissionBy("banner_permission_ask");
}

function permissionBy(command: "banner_permission" | "banner_permission_ask"): Promise<Permission> {
  return invoke<Permission>(command).catch((e) => {
    log.warn("web:notify", `${command} failed: ${errorMessage(e)}`);
    return "unavailable";
  });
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

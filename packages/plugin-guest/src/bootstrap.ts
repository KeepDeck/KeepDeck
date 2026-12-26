import type { KeepDeckPlugin } from "@keepdeck/plugin-api";
import { connectPluginGuest } from "./connect";

/**
 * The one line a plugin's `main` bundle calls at module scope:
 *
 *   bootstrapPluginRealm(plugin);
 *
 * The host boots the logic realm by loading the synthesized
 * `__main__.html` (which loads the `main` bundle) and then posting a single
 * message whose transferables carry the realm's end of the RPC
 * `MessagePort`. This helper owns that handshake so plugin authors never
 * touch `window.onmessage`. Only the parent can deliver the RPC port.
 */
export function bootstrapPluginRealm(plugin: KeepDeckPlugin): void {
  const once = (event: MessageEvent) => {
    const port = event.ports[0];
    if (event.source !== window.parent || event.data !== "kd-connect" || !port) return;
    window.removeEventListener("message", once);
    connectPluginGuest(port, plugin);
  };
  window.addEventListener("message", once);
}

import { errorMessage } from "@keepdeck/plugin-api";
import { log } from "../ipc/log";
import { onBannerOpened } from "../ipc/notify";
import type { ApplicationController } from "./applicationController";
import type { NotificationCenter } from "./notificationCenter";

/**
 * A system banner the person opened, carried to what it told of, and its
 * line in the bell read. One it cannot be carried to now — a dialog is open —
 * leaves the line unread. A banner this run does not know, of an earlier one,
 * does no more than bring the app forward, which macOS and the app did.
 */
export function listenBannerClicks(
  center: Pick<NotificationCenter, "takeBanner" | "markNotificationRead">,
  application: Pick<ApplicationController, "openNotification">,
  subscribe: typeof onBannerOpened = onBannerOpened,
): { dispose(): void } {
  let disposed = false;
  let stop: (() => void) | null = null;
  subscribe((id) => {
    if (disposed) return;
    const told = center.takeBanner(id);
    if (told !== null && application.openNotification(told)) center.markNotificationRead(told.id);
  }).then(
    (unlisten) => {
      if (disposed) unlisten();
      else stop = unlisten;
    },
    (e) => log.warn("web:notify", `banner clicks are not heard: ${errorMessage(e)}`),
  );
  return {
    dispose() {
      disposed = true;
      stop?.();
      stop = null;
    },
  };
}

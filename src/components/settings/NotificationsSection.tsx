import { useEffect, useState } from "react";
import { useSettings, useSettingsWrite } from "../../app/useSettings";
import {
  DEFAULT_SETTINGS,
  NOTIFICATION_MODES,
  type NotificationsMode,
} from "../../domain/settings";
import { useRuntimePart } from "../../app/runtimeContext";
import { Segmented } from "@keepdeck/ui-kit/Segmented";
import { bannerPermissionView, wantsBanners } from "../../presentation/bannerPermissionView";
import { ON_OFF } from "../../presentation/choices";
import type { Permission } from "../../ipc/generated/banners/Permission";

/** Label + one-line explanation for each delivery mode, in picker order. */
const MODE_OPTIONS: Record<NotificationsMode, { label: string; hint: string }> = {
  "system-and-app": {
    label: "System + in-app",
    hint: "OS banners, plus the bell with history and navigation.",
  },
  system: {
    label: "System only",
    hint: "OS banners only; the bell disappears from the top bar.",
  },
  app: {
    label: "In-app only",
    hint: "Everything stays in the bell; the OS is never touched.",
  },
};

/**
 * Notification preferences: the master switch and the delivery mode. The OS
 * permission state renders as an honest status line — in the system-only mode
 * a denied permission means no notifications at all, and flipping it back on
 * lives in System Settings, not here.
 */
export function NotificationsSection() {
  const { askBannerPermission, bannerPermission } = useRuntimePart("notificationPermission");
  const settings = useSettings();
  const updateSettings = useSettingsWrite();
  const prefs = settings?.notifications ?? DEFAULT_SETTINGS.notifications;
  // Null until the OS has answered. The mount probe is a pure READ — every
  // settings section stays mounted whenever the dialog opens, so prompting
  // here would ambush a user who came for another page (and would touch the
  // OS even in the app-only mode). The actual prompt fires only from the
  // explicit Allow button below, or lazily on the first real banner.
  const [permission, setPermission] = useState<Permission | null>(null);
  // The OS's question is on screen: a second one is not asked over it.
  const [asking, setAsking] = useState(false);
  const usesSystem = wantsBanners(prefs);
  const lacking = bannerPermissionView(permission, prefs);
  useEffect(() => {
    // Only the system-facing modes probe: app-only's contract is that the OS
    // is never touched — not even this read — and the status line it would
    // feed is hidden anyway. Re-probes when the mode turns system-facing.
    if (!usesSystem) return;
    let alive = true;
    void bannerPermission().then((now) => {
      if (alive) setPermission(now);
    });
    return () => {
      alive = false;
    };
  }, [usesSystem, bannerPermission]);

  return (
    <>
      <span className="form__label">Notifications</span>
      <Segmented
        ariaLabel="Notifications"
        options={ON_OFF}
        value={prefs.enabled}
        onChange={(on) => updateSettings({ notifications: { ...prefs, enabled: on } })}
      />
      <span className="settings__hint">
        Agent crashes, failed starts and available updates
      </span>

      <span className="form__label">Delivery</span>
      <Segmented
        ariaLabel="Delivery"
        options={NOTIFICATION_MODES.map((mode) => ({ value: mode, label: MODE_OPTIONS[mode].label }))}
        value={prefs.mode}
        disabled={!prefs.enabled}
        onChange={(mode) => updateSettings({ notifications: { ...prefs, mode } })}
      />
      <span className="settings__hint">
        {prefs.enabled ? MODE_OPTIONS[prefs.mode].hint : "Notifications are off."}
      </span>

      {lacking !== null && (
        <>
          <span className="settings__hint settings__hint--warn">{lacking.hint}</span>
          {lacking.canAsk && (
            <button
              type="button"
              className="form__cancel"
              disabled={asking}
              onClick={() => {
                setAsking(true);
                void askBannerPermission().then((now) => {
                  setPermission(now);
                  setAsking(false);
                });
              }}
            >
              Allow notifications
            </button>
          )}
        </>
      )}
    </>
  );
}

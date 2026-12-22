import { useEffect, useRef, useState } from "react";
import { BellIcon } from "@keepdeck/ui-kit/icons";
import { StatusRing } from "@keepdeck/ui-kit/StatusRing";
import { Button } from "../../ui/Button";
import type { NotificationCenter } from "../../app/notificationCenter";
import { useNotifications } from "../../app/useNotifications";
import { unreadCount, type Notification } from "../../domain/notifications";
import { bellRow, type BellPlaces, type BellSign } from "../../presentation/bellView";
import {
  bellTrigger,
  ATTENTION_WORDS,
  needsYouAge,
  type NeedsYouRow,
} from "../../presentation/needsYouView";
import { isBehindModalLayer } from "../../ui/inertBackground";
import { BAR_TIP_DELAY_MS } from "../../ui/TipButton";
import { TipLines } from "../../ui/TipLines";
import { Tooltip } from "../../ui/Tooltip";

interface NotificationBellProps {
  /** The agents blocked on the person, across every workspace — listed at
   * the top of the panel. `onOpen` brings the agent forward. */
  needsYou: {
    rows: readonly NeedsYouRow[];
    onOpen(row: NeedsYouRow): void;
  };
  /** The in-app notification list, or null when notifications are off or
   * delegated to the system. */
  notifications: {
    center: NotificationCenter;
    /** Navigate to the notification's source — the composition root
     * resolves each origin (pane / plugin / app). Whether it could: the
     * entry is read only then. */
    onOpen(notification: Notification): boolean;
    /** What a line reads to say where its event was. */
    places: BellPlaces;
  } | null;
}

/**
 * The notification bell — the in-app list's, so with that list off there is
 * no bell. Its badge counts unread notifications. Its anchored panel lists
 * the agents that need the person first, then the notification history
 * (newest first).
 * Clicking an agent brings it forward; clicking an entry navigates to its
 * source and marks it read.
 */
export function NotificationBell({
  needsYou,
  notifications: feed,
}: NotificationBellProps) {
  // Read before the early return below (a hook), so it takes the null a
  // list that is off hands it.
  const center = feed?.center ?? null;
  const notifications = useNotifications(center);
  const [open, setOpen] = useState(false);
  // The instant the panel opened: every age in it is worded against this
  // one reading, taken by the click that opened it — so the render stays
  // pure and a re-render while open (a new entry) does not re-age the rows.
  const [openedAt, setOpenedAt] = useState(0);
  const rootRef = useRef<HTMLSpanElement>(null);
  const bellButtonRef = useRef<HTMLButtonElement>(null);
  const unread = unreadCount(notifications);
  const trigger = bellTrigger(unread);
  const rows = needsYou.rows;

  // Turning the in-app list off takes the bell and its panel away — and
  // turning it back on must not bring the panel back already open.
  const shown = feed !== null;
  useEffect(() => {
    if (!shown) setOpen(false);
  }, [shown]);

  // Light-dismiss: any pointer press outside the bell (or Escape) closes the
  // panel — the same manners as a native menu. But a dialog can open over an
  // already-open panel without any pointer press (a menu accelerator, an MCP
  // command), and then the panel is background: these listeners are
  // capture-phase, so without the check one Escape would dismiss the panel
  // AND the dialog above it, and a click on the backdrop would close a panel
  // the user never touched. The panel is still here when the dialog goes.
  useEffect(() => {
    if (!open) return;
    const onPress = (e: PointerEvent) => {
      if (isBehindModalLayer(rootRef.current)) return;
      if (!rootRef.current?.contains(e.target instanceof Node ? e.target : null)) setOpen(false);
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || isBehindModalLayer(rootRef.current)) return;
      setOpen(false);
    };
    document.addEventListener("pointerdown", onPress, true);
    document.addEventListener("keydown", onKey, true);
    return () => {
      document.removeEventListener("pointerdown", onPress, true);
      document.removeEventListener("keydown", onKey, true);
    };
  }, [open]);

  const now = openedAt;

  if (!feed) return null;

  return (
    <span className="bell" ref={rootRef}>
      <Button
        ref={bellButtonRef}
        variant="ghost"
        size="sm"
        className="bell__button"
        onClick={() => {
          if (!open) setOpenedAt(Date.now());
          setOpen(!open);
        }}
        label={trigger.label}
        expanded={open}
      >
        <BellIcon />
        {trigger.badge !== null && (
          <span className="kd-count-badge kd-count-badge--alert bell__badge" aria-hidden>
            {trigger.badge}
          </span>
        )}
      </Button>
      {open && (
        // Not role="menu": these are plain buttons in a disclosure, with no
        // menuitem semantics or roving focus — a "menu" announcement would
        // promise interactions that aren't there.
        <div className="bell__panel" role="group" aria-label={trigger.label}>
          {rows.length > 0 && (
            <section
              className="bell__section bell__section--needs"
              aria-label={ATTENTION_WORDS.needsYou}
            >
              <div className="bell__head">
                <span className="bell__title">{ATTENTION_WORDS.needsYou}</span>
              </div>
              <ul className="bell__list bell__list--needs">
                {rows.map((row) => (
                  <li key={row.paneId}>
                    <Tooltip className="bell__row" tip={row.tip && <TipLines lines={row.tip} />} delayMs={BAR_TIP_DELAY_MS}>
                      <button
                        type="button"
                        className="bell__item bell__item--unread"
                        onClick={() => {
                          setOpen(false);
                          needsYou.onOpen(row);
                        }}
                      >
                        <span className="bell__leading" aria-hidden>
                          <span className={`bell__dot bell__dot--${row.tone}`} />
                        </span>
                        <span className="bell__text">
                          <span className="bell__item-title kd-two-lines">{row.title}</span>
                          <span className="bell__body">
                            <span
                              className={`bell__reason bell__reason--${row.tone}`}
                            >
                              {row.label}
                            </span>
                            {" · "}
                            {row.about}
                          </span>
                        </span>
                        <span className="bell__age">{needsYouAge(row, now)}</span>
                      </button>
                    </Tooltip>
                  </li>
                ))}
              </ul>
            </section>
          )}
          <section
            className="bell__section bell__section--feed"
            aria-label={ATTENTION_WORDS.notifications}
          >
            <div className="bell__head">
              <span className="bell__title">{ATTENTION_WORDS.notifications}</span>
              {notifications.length > 0 && (
                <span className="bell__actions">
                  {unread > 0 && (
                    <button
                      type="button"
                      className="bell__action bell__mark-read"
                      onClick={() => feed.center.markAllNotificationsRead()}
                    >
                      {ATTENTION_WORDS.markAllRead}
                    </button>
                  )}
                  <button
                    type="button"
                    className="bell__action bell__clear-all"
                    onClick={() => {
                      bellButtonRef.current?.focus();
                      feed.center.clearAllNotifications();
                    }}
                  >
                    {ATTENTION_WORDS.clearAll}
                  </button>
                </span>
              )}
            </div>
            {notifications.length === 0 ? (
              <div className="bell__empty" role="status" aria-live="polite">
                {ATTENTION_WORDS.feedEmpty}
              </div>
            ) : (
              <ul className="bell__list">
                {notifications.map((n) => bellRow(n, feed.places, now)).map(({ notification, unread, sign, first, second, age, tip }) => (
                  <li key={notification.id}>
                    <Tooltip className="bell__row" tip={<TipLines lines={tip} />} delayMs={BAR_TIP_DELAY_MS}>
                      <button
                        type="button"
                        className={`bell__item${unread ? " bell__item--unread" : ""}`}
                        onClick={() => {
                          setOpen(false);
                          if (feed.onOpen(notification)) feed.center.markNotificationRead(notification.id);
                        }}
                      >
                        <span className="bell__leading" aria-hidden>
                          {sign && <Sign sign={sign} />}
                        </span>
                        <span className="bell__text">
                          <span className="bell__first">
                            {first.text !== "" && <span className="bell__item-title kd-two-lines">{first.text}</span>}
                            {first.who !== null && <span className="bell__who">{first.who}</span>}
                          </span>
                          {second && (
                            <span className="bell__body">
                              {second.what !== null && <span className="bell__what">{second.what}</span>}
                              {second.text}
                            </span>
                          )}
                        </span>
                        <span className="bell__age">{age}</span>
                      </button>
                    </Tooltip>
                  </li>
                ))}
              </ul>
            )}
          </section>
        </div>
      )}
    </span>
  );
}

function Sign({ sign }: { sign: BellSign }) {
  switch (sign.kind) {
    case "ring":
      return <StatusRing {...sign.ring} />;
    case "icon":
      return <span className="bell__icon">{sign.icon}</span>;
    case "dot":
      return <span className={`bell__dot bell__dot--${sign.tone}`} />;
  }
}

// @ts-check
/**
 * The deck's doorbell (bridge/nudge.rs): `mail.wake` in the pane's own inbox
 * directory, rung when mail waits for an idle pane and nothing else was going
 * to happen. Shared by both opencode generations' couriers.
 *
 * The file carries nothing — everything about the mail is in the answer to
 * the courier's ask — so taking it down IS reading it.
 */
import { existsSync, rmSync, watch } from "node:fs";
import { HEARTBEAT_MS } from "./foreground.js";
import { reporterFiles } from "./keepdeck-wire.js";

/** Call `onRing` once per ring, taking each down. Returns the stop.
 *
 * The watcher brings a ring at once, but it can drop the event, and the deck
 * rings again only after a long pause: an idle pane would sit on its mail
 * till then. So the file is looked for once a heartbeat regardless, as the
 * TUI's screen is.
 * @param {string} dir
 * @param {() => void} onRing
 * @returns {() => void}
 */
export function watchDoorbell(dir, onRing) {
  const { cwd, wake } = reporterFiles(dir);
  const take = () => {
    try {
      if (!existsSync(wake)) return;
      rmSync(wake, { force: true });
    } catch {
      return;
    }
    onRing();
  };
  // A ring that landed before this process was watching — a pane still
  // booting when the deck rang — is still on disk.
  take();
  // Unref'd, both: background work has no business being the last thing
  // keeping an exiting process alive.
  const timer = setInterval(take, HEARTBEAT_MS);
  timer.unref?.();
  /** @type {import("node:fs").FSWatcher | undefined} */
  let watcher;
  try {
    watcher = watch(cwd, () => take());
    watcher.unref?.();
  } catch {
    // No watcher: a ring is still found, a heartbeat later.
  }
  return () => {
    clearInterval(timer);
    watcher?.close();
  };
}

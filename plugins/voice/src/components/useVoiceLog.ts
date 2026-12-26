import { useLayoutEffect, useRef } from "react";
import type { HistoryEntry } from "../controller";

/** A reading position contains no transcript text. New entries arrive at
 * the top, including while another workspace is visible. */
interface VoiceLogPlace {
  top: number;
  anchor?: { entry: WeakSet<HistoryEntry>; offset: number };
}

export function createLogBookmark() {
  let place: VoiceLogPlace = { top: 0 };
  return {
    read: () => place,
    save: (next: VoiceLogPlace) => { place = next; },
  };
}

export type LogBookmark = ReturnType<typeof createLogBookmark>;

export function useVoiceLog(bookmark: LogBookmark, history: readonly HistoryEntry[], setup: boolean) {
  const ref = useRef<HTMLDivElement>(null);
  const newest = history[0];
  const previous = useRef(newest);

  useLayoutEffect(() => {
    const log = ref.current;
    if (!log) return;
    if (!newest || previous.current !== newest) {
      // Keep following new entries during a visible visit.
      bookmark.save({ top: 0 });
    }
    previous.current = newest;
    const place = bookmark.read();
    const anchor = place.anchor;
    const index = anchor ? history.findIndex((entry) => anchor.entry.has(entry)) : -1;
    const row = index < 0 ? null : log.children.item(index);
    log.scrollTop = row && anchor
      ? log.scrollTop + row.getBoundingClientRect().top - log.getBoundingClientRect().top - anchor.offset
      : place.top;
  }, [bookmark, history, newest, setup]);

  function onScroll() {
    const log = ref.current;
    if (!log) return;
    const place: VoiceLogPlace = { top: log.scrollTop };
    if (place.top <= 0) return bookmark.save(place);
    const top = log.getBoundingClientRect().top;
    for (let i = 0; i < history.length; i++) {
      const row = log.children.item(i)?.getBoundingClientRect();
      if (row && row.bottom > top) {
        // The controller prepends entries without replacing earlier ones.
        // Entries can share a timestamp and tone. Keep only a weak identity.
        place.anchor = { entry: new WeakSet([history[i]]), offset: row.top - top };
        break;
      }
    }
    bookmark.save(place);
  }

  return { ref, onScroll };
}

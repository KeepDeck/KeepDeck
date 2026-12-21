import { useEffect, useRef, useState, useSyncExternalStore } from "react";
import { terminalHistoryUsage } from "../ipc/terminal";
import type { HistoryStorage } from "../ipc/generated/terminal/HistoryStorage";
import type { StorageRead } from "../presentation/historyStorageView";

/** How long after an answer the next ask goes. */
const EVERY_MS = 2000;

function subscribeVisibility(listener: () => void): () => void {
  document.addEventListener("visibilitychange", listener);
  return () => document.removeEventListener("visibilitychange", listener);
}

const documentVisible = () => document.visibilityState === "visible";

/**
 * What the history on the disk takes, asked of the core while `active` and
 * the document is visible: at once, then 2 s after each answer — one ask out
 * at a time. Hidden or inactive, the timer stops and a late answer is
 * dropped; on return it asks again at once, after any ask still out.
 */
export function useHistoryStorage(
  active: boolean,
  read: () => Promise<HistoryStorage> = terminalHistoryUsage,
): StorageRead {
  const visible = useSyncExternalStore(subscribeVisibility, documentVisible);
  const [state, setState] = useState<StorageRead>({ kind: "loading" });
  /** The ask still out, whichever turn sent it. */
  const out = useRef<Promise<unknown> | null>(null);

  useEffect(() => {
    if (!active || !visible) return;
    let live = true;
    let timer: ReturnType<typeof setTimeout> | null = null;
    const ask = () => {
      const asked = read().then(
        (storage) => {
          if (live) setState({ kind: "answered", storage });
        },
        () => {
          if (live) setState({ kind: "failed" });
        },
      );
      out.current = asked;
      void asked.then(() => {
        if (out.current === asked) out.current = null;
        if (live) timer = setTimeout(ask, EVERY_MS);
      });
    };
    void (out.current ?? Promise.resolve()).then(() => {
      if (live) ask();
    });
    return () => {
      live = false;
      if (timer !== null) clearTimeout(timer);
    };
  }, [active, visible, read]);

  return state;
}

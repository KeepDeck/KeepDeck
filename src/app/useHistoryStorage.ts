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

/** The latest answer, and whether it was asked at the generation given. */
export interface StorageAnswer {
  read: StorageRead;
  /** Asked after the last move of `generation`: no cleanup since. */
  fresh: boolean;
}

/**
 * What the history on the disk takes, asked of the core while `active` and
 * the document is visible: at once, then 2 s after each answer — one ask out
 * at a time. Hidden or inactive, the timer stops and a late answer is
 * dropped; on return it asks again at once, after any ask still out. A move
 * of `generation` — a cleanup started or ended — drops the answers asked
 * before it and asks again at once, the same way.
 */
export function useHistoryStorage(
  active: boolean,
  generation: number,
  read: () => Promise<HistoryStorage> = terminalHistoryUsage,
): StorageAnswer {
  const visible = useSyncExternalStore(subscribeVisibility, documentVisible);
  const [state, setState] = useState<{ read: StorageRead; generation: number | null }>({
    read: { kind: "loading" },
    generation: null,
  });
  /** The ask still out, whichever turn sent it. */
  const out = useRef<Promise<unknown> | null>(null);

  useEffect(() => {
    if (!active || !visible) return;
    let live = true;
    let timer: ReturnType<typeof setTimeout> | null = null;
    const ask = () => {
      const asked = read().then(
        (storage) => {
          if (live) setState({ read: { kind: "answered", storage }, generation });
        },
        () => {
          if (live) setState({ read: { kind: "failed" }, generation });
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
  }, [active, visible, generation, read]);

  return { read: state.read, fresh: state.generation === generation };
}

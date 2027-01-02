import { useEffect, useState, useSyncExternalStore } from "react";
import { useRuntimePart } from "./runtimeContext";
import type { RecentFolders } from "../domain/recentFolder";
import { recentFolders } from "../ipc/history";
import { log } from "../ipc/log";
import { errorMessage } from "@keepdeck/plugin-api";

/**
 * The folders agents have worked in, as fresh as the session index: the
 * screen declares its need through the index's one owner (a full sweep,
 * as the sessions browser does) and asks again on each revision it
 * publishes — a first-ever scan fills the list batch by batch.
 */
const NONE: RecentFolders = { home: null, folders: [] };

export function useRecentFolders(): RecentFolders {
  const sessionIndex = useRuntimePart("sessionIndex");
  useEffect(() => sessionIndex.ensureFresh(), [sessionIndex]);
  const { revision } = useSyncExternalStore(sessionIndex.subscribe, sessionIndex.snapshot);
  const [folders, setFolders] = useState<RecentFolders>(NONE);
  useEffect(() => {
    let live = true;
    recentFolders().then(
      (next) => {
        if (live) setFolders(next);
      },
      (e) => log.warn("web:welcome", `recent_folders failed: ${errorMessage(e)}`),
    );
    return () => {
      live = false;
    };
  }, [revision]);
  return folders;
}

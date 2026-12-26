import { useEffect, useState } from "react";
import { openAppsFrom } from "../domain";
import { useRunRuntime } from "../runtime";

/**
 * The user-managed "Open in" application list, live out of the plugin's
 * settings (Settings → Run) — read once on mount, re-derived on every
 * values change so an edit in the settings dialog lands in the open tab
 * immediately.
 */
export function useOpenApps(): string[] {
  const { ctx } = useRunRuntime();
  const [apps, setApps] = useState<string[]>([]);

  useEffect(() => {
    let awaitingInitial = true;
    void ctx.settings.read().then((values) => {
      if (awaitingInitial) setApps(openAppsFrom(values));
    });
    const sub = ctx.settings.onChange((values) => {
      awaitingInitial = false;
      setApps(openAppsFrom(values));
    });
    return () => {
      awaitingInitial = false;
      sub.dispose();
    };
  }, [ctx]);

  return apps;
}

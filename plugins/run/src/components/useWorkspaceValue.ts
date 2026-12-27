import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { WorkspaceRef } from "@keepdeck/plugin-api";
import { useRunRuntime } from "../runtime";

/** Deck changes include the first hydration. Only the latest read since
 * the last local edit can supply a value, and only for its own workspace. */
export function useWorkspaceValue<T>(
  { id, instance }: WorkspaceRef,
  key: string,
  accepts: (value: unknown) => value is T,
): [T | undefined, (next: T) => void, boolean] {
  const { ctx } = useRunRuntime();
  const source = useMemo(
    () => ({ slot: ctx.storage.workspace({ id, instance }), key }),
    [ctx, id, instance, key],
  );
  const [stored, setStored] = useState<{ source: typeof source; value: T | undefined }>();
  const revision = useRef(0);

  useEffect(() => {
    let active = true;
    const load = () => {
      const read = ++revision.current;
      void source.slot.get(source.key, accepts).then((value) => {
        if (active && read === revision.current) setStored({ source, value });
      });
    };
    load();
    const sub = ctx.events.onDeckChanged(load);
    return () => {
      active = false;
      sub.dispose();
    };
  }, [ctx, source, accepts]);

  const save = useCallback((value: T) => {
    revision.current++;
    void source.slot.set(source.key, value);
    setStored({ source, value });
  }, [source]);

  return [stored?.source === source ? stored.value : undefined, save, stored?.source === source];
}

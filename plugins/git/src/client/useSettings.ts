import { useLayoutEffect, useState } from "react";
import type { GitResult } from "@keepdeck/plugin-api";

interface Source<T> {
  read(scope: string, wanted: () => boolean): Promise<GitResult<T[]>>;
  scope: string;
  revision: number;
}

export function useSettings<T>(source?: Source<T>) {
  const [list, setList] = useState<Source<T> & { result: GitResult<T[]> }>();
  const read = source?.read;
  const scope = source?.scope;
  const revision = source?.revision;
  useLayoutEffect(() => {
    setList(undefined);
    if (!read || !scope || revision === undefined) return;
    let active = true;
    void read(scope, () => active).then(result => {
      if (active) setList({ read, scope, revision, result });
    });
    return () => { active = false; };
  }, [read, scope, revision]);
  // Forms must never see the previous settings, even on the first render after a change.
  return list && list.read === read && list.scope === scope && list.revision === revision ? list.result : undefined;
}

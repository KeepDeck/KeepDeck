import { useLayoutEffect, useState } from "react";
import type { GitResult } from "@keepdeck/plugin-api";

export interface Source<T> {
  read(scope: string, wanted: () => boolean): Promise<GitResult<T[]>>;
  scope: string;
  revision: number;
}

export function useSettings<T>(source?: Source<T>) {
  const [list, setList] = useState<GitResult<T[]>>();
  const read = source?.read;
  const scope = source?.scope;
  const revision = source?.revision;
  useLayoutEffect(() => {
    setList(undefined);
    if (!read || !scope) return;
    let active = true;
    void read(scope, () => active).then(result => { if (active) setList(result); });
    return () => { active = false; };
  }, [read, scope, revision]);
  return list;
}

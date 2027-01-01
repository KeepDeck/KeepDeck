import { useLayoutEffect, useState } from "react";
import type { GitResult } from "@keepdeck/plugin-api";

interface Source<T> {
  read(scope: string, wanted: () => boolean): Promise<GitResult<T>>;
  scope: string;
  revision: number;
  /** Display-only lists can retain a successful read while this binding stays valid. */
  binding?: object;
}

export function useSettings<T>(source?: Source<T>) {
  const [list, setList] = useState<Source<T> & { result: GitResult<T> }>();
  const read = source?.read;
  const scope = source?.scope;
  const revision = source?.revision;
  const binding = source?.binding;
  useLayoutEffect(() => {
    setList(previous => binding && previous?.binding === binding ? previous : undefined);
    if (!read || !scope || revision === undefined) return;
    let active = true;
    void read(scope, () => active).then(result => {
      if (active) setList({ read, scope, revision, binding, result });
    });
    return () => { active = false; };
  }, [read, scope, revision, binding]);
  // Forms must see current settings. A display can keep rows only within the same binding.
  return list && list.read === read && list.scope === scope && list.binding === binding &&
    (list.revision === revision || (binding !== undefined && list.result.ok)) ? list.result : undefined;
}

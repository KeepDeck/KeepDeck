import type { GitFetchPlan, GitOperations, GitRemote, GitResult, GitSnapshot } from "@keepdeck/plugin-api";
import { Button, Dropdown, Segmented } from "@keepdeck/ui-kit";
import { useLayoutEffect, useState } from "react";
import { ContactForm } from "./ContactForm";
import { reasons } from "./GitActivity";
import { gitName } from "./names";
import type { Session } from "./session";

interface Batch {
  queue: GitRemote[];
  prune: boolean;
  results: string[];
}

// Freeze the list for the batch, but require a new, visible destination
// and an independent approval for every remote, including after refresh.
export function FetchForm({ session, git, snapshot, busy, leaving, close, initialRemote }: {
  initialRemote?: string;
  session: Session;
  git: GitOperations;
  snapshot: GitSnapshot;
  busy: boolean;
  leaving: boolean;
  close(): void;
}) {
  const [list, setList] = useState<GitResult<GitRemote[]>>();
  const [selected, select] = useState(initialRemote);
  const [prune, setPrune] = useState(false);
  const [batch, setBatch] = useState<Batch>();
  const [writing, setWriting] = useState(false);
  const { scope } = snapshot;
  useLayoutEffect(() => {
    if (leaving) return;
    let active = true;
    void session.remotes(scope, () => active).then(result => { if (active) setList(result); });
    return () => { active = false; };
  }, [scope, session, leaving]);

  function finish(reason: string) {
    setWriting(false);
    setBatch(previous => previous && ({ ...previous, results: [...previous.results, reason] }));
  }
  async function apply(plan: GitFetchPlan, click: MouseEvent) {
    if (busy || writing || leaving) return;
    setWriting(true);
    const result = await session.startPlan(snapshot, { ...plan, kind: "fetch" }, click);
    finish(!result ? reasons.stale : !result.ok ? reasons[result.error] :
      result.value === "completed" ? "Updated" : "Update not confirmed. Check tracking refs before retrying.");
  }

  const choices = list?.ok ? list.value : [];
  const name = selected ?? choices.find(r => r.name === "origin")?.name ?? choices[0]?.name;
  const missing = !!name && !choices.some(remote => remote.name === name);
  const remote = batch?.queue[batch.results.length];
  const disabled = busy || leaving || writing;
  return <>
    <section className="kdg-plan-form" aria-label="Fetch remotes">
      {!remote && <header><strong>{batch ? "Fetch results" : "Fetch"}</strong>
        <Button size="sm" onClick={close}>Close</Button></header>}
      {!list ? <p role="status">Reading remotes…</p> : !list.ok ? <p role="alert">{reasons[list.error]}</p> :
        !choices.length ? <p>Add a remote in the navigation panel first.</p> :
        !batch && <>
          <Dropdown ariaLabel="Fetch from" size="sm" value={name} onChange={select} disabled={disabled}
            options={[...choices.map(r => ({ value: r.name, label: gitName(r.name) })),
              ...choices.length > 1 ? [{ value: "", label: "All remotes" }] : []]} />
          <Segmented size="sm" ariaLabel="Stale tracking refs" value={prune ? "prune" : "keep"}
            options={[{ value: "keep", label: "Keep stale refs" }, { value: "prune", label: "Review prune" }]}
            disabled={disabled} onChange={choice => setPrune(choice === "prune")} />
          {name === "" && <p>Review and approve each server separately. Earlier updates stay applied if you cancel.</p>}
          {missing && <p role="alert">The selected remote is unavailable. Choose a new source.</p>}
          <Button size="sm" disabled={disabled || missing}
            onClick={() => setBatch({ queue: choices.filter(r => !name || r.name === name), prune, results: [] })}>
            Review destination
          </Button>
        </>}
      {batch && <div role="status">
        {batch.results.map((status, i) => <p key={batch.queue[i].name}><bdi>{gitName(batch.queue[i].name)}</bdi> · {status}</p>)}
        {remote && <p>Remote {batch.results.length + 1} of {batch.queue.length}</p>}
      </div>}
    </section>
    {batch && remote && !writing && <ContactForm key={JSON.stringify([remote.name, snapshot.version])}
      git={git} snapshot={snapshot} remote={remote} busy={busy} leaving={leaving} close={close}
      fetch={{ prune: batch.prune, start: apply, skip: finish }} />}
  </>;
}

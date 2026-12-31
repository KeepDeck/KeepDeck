import type { GitFetchPlan, GitOperations, GitPushPlan, GitSnapshot } from "@keepdeck/plugin-api";
import { Button, Dropdown, noAutoCorrect } from "@keepdeck/ui-kit";
import { useLayoutEffect, useMemo, useState } from "react";
import { ContactForm } from "./ContactForm";
import { pushJournalFailure, reasons } from "./GitActivity";
import { gitName } from "./names";
import { prefix, resolveTracking } from "./tracking";
import type { Session } from "./session";
import { useSettings } from "./useSettings";

export function BranchPushForm({ git, snapshot, session, branch, oid, busy, leaving, revision, close, track, initialRemote }: {
  initialRemote?: string;
  git: GitOperations;
  snapshot: GitSnapshot;
  session: Session;
  branch: string;
  oid: string;
  busy: boolean;
  leaving: boolean;
  revision: number;
  close(): void;
  track(reference: string, upstream: string | null): void;
}) {
  const { scope } = snapshot;
  const list = useSettings(leaving ? undefined : { read: session.remotes, scope, revision });
  const [selected, select] = useState<{ remote: string; name?: string } | undefined>(
    initialRemote ? { remote: initialRemote } : undefined);
  const [published, setPublished] = useState<GitPushPlan>();
  const [refresh, setRefresh] = useState(false);
  const [writing, setWriting] = useState(false);
  const [failure, setFailure] = useState<string>();

  const choices = list?.ok ? list.value : [];
  const refs = snapshot.repository?.refs ?? [];
  const current = refs.find(r => r.name === "refs/heads/" + branch)?.upstream ?? null;
  const upstream = typeof current === "string" ? resolveTracking(current, choices) : undefined;
  const remote = choices.find(r => r.name === (published?.name ?? selected?.remote ?? upstream?.remote ?? "origin"))
    ?? (published || (initialRemote && selected?.remote === initialRemote) ? undefined : choices[0]);
  // Never send the old draft to a fallback remote, even for the first
  // preview after refresh. A pending settings read is not a removal.
  const name = selected && selected.remote === remote?.name ? selected.name : undefined;
  useLayoutEffect(() => {
    if (list?.ok && !published && selected && remote && selected.remote !== remote.name) {
      select({ remote: remote.name });
    }
  }, [list, published, selected, remote]);
  const destination = name ?? (upstream && remote?.name === upstream.remote
    ? upstream.merge.slice("refs/heads/".length) : branch);
  const reference = "refs/heads/" + destination;
  const purpose = useMemo(() => ({ publishBranch: { branch, oid, reference } }), [branch, oid, reference]);
  const disabled = busy || leaving || writing;
  async function push(plan: GitPushPlan, click: MouseEvent) {
    if (disabled || plan.history?.mode === "diverged") return;
    setWriting(true);
    const result = await session.startPlan(snapshot, { ...plan, kind: "push" }, click);
    setWriting(false);
    if (result?.ok && result.value === "completed") setPublished(plan);
    else setFailure(!result ? reasons.stale : !result.ok ? result.error === "indexJournal" ? pushJournalFailure : reasons[result.error]
      : "Push not confirmed. Check the destination before trying again.");
  }

  async function update(plan: GitFetchPlan, click: MouseEvent) {
    if (disabled) return;
    setWriting(true);
    const result = await session.startPlan(snapshot, { ...plan, kind: "fetch" }, click);
    setWriting(false);
    setRefresh(false);
    if (!result?.ok || result.value !== "completed") {
      setFailure(!result ? reasons.stale : !result.ok ? reasons[result.error] : "Check the tracking references.");
    }
  }

  if (writing || failure || !remote) return <section className="kdg-plan-form" aria-label="Push branch">
    <header><strong>Push branch</strong><Button size="sm" onClick={close}>Close</Button></header>
    {published && <p>Server accepted the push to <bdi>{gitName(published.reference)}</bdi>.</p>}
    {failure ? <p role="alert">{failure}</p> : writing ? <p role="status">{published ? "Updating tracking references…" : "Pushing…"}</p> :
      !list ? <p role="status">Reading remotes…</p> : !list.ok ? <p role="alert">{reasons[list.error]}</p> :
        <p>{published || initialRemote ? "The original push destination is unavailable." : "Add a remote in the navigation panel first."}</p>}
  </section>;

  if (published) {
    // The push destination need not be the fetch URL. Only an observed local
    // tracking ref may be offered as upstream, after its own explicit fetch.
    const short = published.reference.slice("refs/heads/".length);
    const tracking = prefix + published.name + "/" + short;
    const seen = refs.some(r => r.name === tracking && !r.symbolic && r.oid === published.after)
      && resolveTracking(tracking, choices)?.remote === published.name;
    return <>
      <section className="kdg-plan-form" aria-label="Server accepted the push">
        <header><strong>Server accepted the push</strong><Button size="sm" onClick={close}>Close</Button></header>
        <bdi>{gitName(published.name)}</bdi> · <bdi>{gitName(published.reference)}</bdi>
        {!seen && !refresh && <>
          <p>Fetch from the read address to update the graph and check tracking.</p>
          <Button size="sm" disabled={disabled} onClick={() => setRefresh(true)}>Review fetch</Button>
        </>}
        {seen && current === tracking && <p>This branch already tracks the destination.</p>}
        {seen && current !== tracking && (current === null || typeof current === "string") &&
          <Button size="sm" disabled={disabled} onClick={() => track(tracking, current)}>Set upstream</Button>}
      </section>
      {refresh && !seen && <ContactForm git={git} snapshot={snapshot} remote={remote} busy={busy} leaving={leaving}
        close={() => setRefresh(false)} fetch={{ prune: false, start: update, skip: () => setRefresh(false) }} />}
    </>;
  }

  const fields = <>
    <div className="kdg-plan-source kd-selectable"><span>Local branch</span><bdi>{gitName(branch)}</bdi><code>{oid}</code></div>
    <Dropdown ariaLabel="Push destination" size="sm" value={remote.name} disabled={disabled}
      onChange={value => select({ remote: value })}
      options={choices.map(r => ({ value: r.name, label: gitName(r.name) }))} />
    <label>Remote branch<input {...noAutoCorrect} disabled={disabled} value={destination}
      onChange={event => select({ remote: remote.name, name: event.currentTarget.value })} /></label>
  </>;
  // Authentication consent and a consumed force comparison belong to
  // one visit to this destination, even when switching back to it.
  return <ContactForm key={JSON.stringify([snapshot.version, remote.name, remote.push ?? remote.url])}
    git={git} snapshot={snapshot} remote={remote} busy={busy || !destination}
    leaving={leaving} close={close} upload={{ label: "Push branch", purpose, start: push }}>
    {fields}
  </ContactForm>;
}

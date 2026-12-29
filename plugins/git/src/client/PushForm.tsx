import type { GitContactPurpose, GitOperations, GitPushPlan, GitRemote, GitResult, GitSnapshot } from "@keepdeck/plugin-api";
import { Button, Dropdown } from "@keepdeck/ui-kit";
import { useLayoutEffect, useMemo, useState } from "react";
import { ContactForm } from "./ContactForm";
import { reasons } from "./GitActivity";
import { gitName } from "./names";
import type { PushTarget } from "./objectMenu";
import { resolveTracking } from "./tracking";
import type { Session } from "./session";

export type PushPurpose = Exclude<GitContactPurpose, string | { reconcilePush: unknown } | { pull: unknown }>;

export function PushForm({ session, git, snapshot, target, busy, leaving, close }: {
  session: Session;
  git: GitOperations;
  snapshot: GitSnapshot;
  target: PushTarget;
  busy: boolean;
  leaving: boolean;
  close(): void;
}) {
  const { scope } = snapshot;
  const [list, setList] = useState<GitResult<GitRemote[]>>();
  const [selected, select] = useState<string>();
  useLayoutEffect(() => {
    if (leaving) return;
    let active = true;
    void session.remotes(scope, () => active).then(result => { if (active) setList(result); });
    return () => { active = false; };
  }, [scope, session, leaving]);
  const tracking = target.kind === "deleteBranch" && list?.ok ? resolveTracking(target.tracking, list.value) : undefined;
  const merge = tracking?.merge;
  const purpose = useMemo<PushPurpose | undefined>(() => {
    if (target.kind === "deleteBranch") return merge ? { deleteBranch: { reference: merge, oid: target.oid } } : undefined;
    const tag = { name: target.name, oid: target.oid };
    return target.kind === "publishTag" ? { publishTag: tag } : { deleteTag: tag };
  }, [target, merge]);
  const choices = list?.ok ? list.value : [];
  const remote = target.kind === "deleteBranch" ? choices.find(r => r.name === tracking?.remote)
    : choices.find(r => r.name === (selected ?? "origin")) ?? choices[0];
  const label = target.kind === "deleteBranch" ? "Delete remote branch" : target.kind === "publishTag" ? "Publish tag" : "Delete remote tag";
  function start(plan: GitPushPlan, click: MouseEvent) {
    if (leaving || busy) return;
    void session.startPlan(snapshot, { ...plan, kind: "push" }, click);
    close();
  }
  if (!remote || !purpose) return <section className="kdg-plan-form" aria-label={label}>
    <header><strong>{label}</strong><Button size="sm" onClick={close}>Close</Button></header>
    {!list ? <p role="status">Reading remotes…</p> : !list.ok ? <p role="alert">{reasons[list.error]}</p> :
      choices.length ? <p role="alert">{reasons.remoteUnsupported}</p> : <p>Add a remote in the navigation panel first.</p>}
  </section>;
  return <ContactForm key={remote.name} git={git} snapshot={snapshot} remote={remote}
    busy={busy} leaving={leaving} close={close} upload={{ label, purpose, start }}>
    {target.kind !== "deleteBranch" && choices.length > 1 && <Dropdown ariaLabel="Push destination" size="sm" value={remote.name}
      disabled={busy || leaving} onChange={select}
      options={choices.map(r => ({ value: r.name, label: gitName(r.name) }))} />}
    <div className="kdg-plan-source kd-selectable">
      <span>{target.kind === "deleteBranch" ? "Tracking reference" : "Tag object"}</span>
      <bdi>{gitName(target.kind === "deleteBranch" ? target.tracking : target.name)}</bdi><code>{target.oid}</code>
    </div>
  </ContactForm>;
}

import type { GitOperations, GitPendingPush, GitRemote, GitResult, GitSnapshot } from "@keepdeck/plugin-api";
import { Button, Dropdown } from "@keepdeck/ui-kit";
import { useLayoutEffect, useMemo, useState } from "react";
import { ContactForm } from "./ContactForm";
import { reasons } from "./GitActivity";
import { gitName } from "./names";
import type { Session } from "./session";

export function PushRecovery({ git, snapshot, session, reminders, busy, leaving, close }: {
  git: GitOperations;
  snapshot: GitSnapshot;
  session: Session;
  reminders: GitPendingPush[];
  busy: boolean;
  leaving: boolean;
  close(): void;
}) {
  const { scope } = snapshot;
  const [selected, select] = useState(reminders[0].id);
  const reminder = reminders.find(row => row.id === selected) ?? reminders[0];
  const { id, reference, before, after, at } = reminder;
  const purpose = useMemo(() => ({ reconcilePush: { id } }), [id]);
  const [saving, setSaving] = useState(false);
  const [failed, setFailed] = useState(false);
  const [settings, setSettings] = useState<GitResult<GitRemote[]>>();
  useLayoutEffect(() => {
    if (leaving) return;
    let active = true;
    void session.remotes(scope, () => active).then(result => { if (active) setSettings(result); });
    return () => { active = false; };
  }, [scope, session, leaving]);
  const remote = settings?.ok && settings.value.find(item => item.name === reminder.remote);
  const disabled = busy || leaving || saving;
  const details = <>
    {reminders.length > 1 && <Dropdown size="sm" ariaLabel="Unconfirmed push" value={id}
      disabled={disabled} onChange={next => { select(next); setFailed(false); }}
      options={reminders.map((item, index) => ({ value: item.id,
        label: (index + 1) + " · " + gitName(item.reference) + " · " + new Date(item.at).toLocaleString() }))} />}
    <div className="kdg-plan-source kd-selectable">
      <span>{new Date(at).toLocaleString()}</span>
      <bdi>{gitName(reference)}</bdi>
      <span>Previous</span><code>{before ?? "Not advertised"}</code>
      <span>Requested</span><code>{after ?? "Delete"}</code>
    </div>
    <p>Dismiss only removes this local reminder. The outcome will stay unknown.</p>
    <button className="kd-btn kd-btn--sm" type="button" disabled={disabled} data-git-reminder={id}
      onClick={event => {
        setSaving(true);
        void session.dismissPush(snapshot, id, event.nativeEvent).then(ok => {
          if (!ok) { setFailed(true); setSaving(false); }
        });
      }}>Dismiss reminder</button>
    {failed && <p role="alert">Couldn’t confirm dismissal. Refresh to check the journal.</p>}
  </>;
  if (!remote) return <section className="kdg-plan-form" aria-label="Check previous push">
    <header><strong>Check previous push</strong><Button size="sm" onClick={close}>Close</Button></header>
    {details}
    {!settings ? <p role="status">Reading local settings…</p> :
      <p role="alert">{settings.ok ? "The original remote is unavailable." : reasons[settings.error]}</p>}
  </section>;
  return <ContactForm key={id} git={git} snapshot={snapshot} remote={remote} reconcile={purpose}
    busy={busy || saving} leaving={leaving} close={close}>{details}</ContactForm>;
}

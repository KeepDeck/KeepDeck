import { useEffect, useRef, useState } from "react";
import { discussionStorage } from "../ipc/discussionStorage";
import type { DiscussionStorage, StorageLimits } from "../domain/settings/discussionStorage";

type Fields = Record<keyof StorageLimits, string>;
type Status = "loading" | "ready" | "saving" | "saved" | "failed" | "conflict" | "unavailable";

function fields(report: DiscussionStorage): Fields {
  return { workspaceMib: String(report.limits.workspaceMib), profileMib: String(report.limits.profileMib) };
}

export function useDiscussionStorage(active: boolean) {
  const [report, setReport] = useState<DiscussionStorage | null>(null);
  const [draft, setDraft] = useState<Fields | null>(null);
  const [status, setStatus] = useState<Status>("loading");
  const [generation, reload] = useState(0);
  const saving = useRef(false);

  // Keep the version the person actually edited across tab switches.
  // Only an explicit reload may discard the draft after a conflict.
  const editing = draft !== null;
  useEffect(() => {
    if (!active || editing || saving.current) return;
    let live = true;
    void discussionStorage.read().then(next => {
      if (!live || saving.current) return;
      setReport(next);
      setStatus(previous => previous === "saved" ? previous : "ready");
    }, () => {
      if (live && !saving.current) setStatus("unavailable");
    });
    return () => { live = false; };
  }, [active, generation, editing]);

  const values = draft ?? (report && fields(report));
  const workspaceMib = Number(values?.workspaceMib);
  const profileMib = Number(values?.profileMib);
  const valid = [workspaceMib, profileMib].every(n => Number.isInteger(n) && n > 0 && n <= 0xffffffff);
  const changed = report && (workspaceMib !== report.limits.workspaceMib || profileMib !== report.limits.profileMib);
  const busy = status === "loading" || status === "saving";
  const canSave = !!changed && valid && status === "ready";
  return {
    report, status, values, busy, canSave,
    invalid: !!values && !valid,
    editing,
    change(key: keyof Fields, value: string) {
      if (values && !busy) {
        setDraft({ ...values, [key]: value });
        if (status === "saved") setStatus("ready");
      }
    },
    reload() {
      if (saving.current) return;
      setDraft(null);
      setStatus("loading");
      reload(value => value + 1);
    },
    async save() {
      if (!canSave || !report || saving.current) return;
      saving.current = true;
      setStatus("saving");
      try {
        const next = await discussionStorage.set(report.version, { workspaceMib, profileMib });
        setReport(next);
        setDraft(null);
        setStatus("saved");
      } catch (error) {
        setStatus(error === "conflict" ? "conflict" : "failed");
      } finally {
        saving.current = false;
      }
    },
  };
}

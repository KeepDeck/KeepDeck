import { useLayoutEffect, useRef, useState } from "react";
import { discussionStorage } from "../ipc/discussionStorage";
import type { DiscussionStorage, StorageLimits } from "../domain/settings/discussionStorage";

type Fields = Record<keyof StorageLimits, string>;
type Draft = {
  version: number;
  limits: StorageLimits;
  values: Fields;
  failure?: "failed" | "conflict";
};
type Phase = "loading" | "ready" | "saving" | "saved" | "unavailable";

function fields(report: DiscussionStorage): Fields {
  return { workspaceMib: String(report.limits.workspaceMib), profileMib: String(report.limits.profileMib) };
}

export function useDiscussionStorage(active: boolean) {
  const [report, setReport] = useState<DiscussionStorage | null>(null);
  const [draft, setDraft] = useState<Draft | null>(null);
  const [phase, setPhase] = useState<Phase>("loading");
  const [generation, reload] = useState(0);
  const view = useRef(0);
  const saving = useRef(false);

  // A new visit owns a fresh report. A draft keeps its original version
  // until Save or an explicit discard, even if the limits changed elsewhere.
  useLayoutEffect(() => {
    if (!active) return;
    const current = view.current;
    setReport(null);
    setPhase("loading");
    if (!saving.current) {
      void discussionStorage.read().then(next => {
        if (view.current !== current) return;
        setReport(next);
        setPhase("ready");
      }, () => {
        if (view.current === current) setPhase("unavailable");
      });
    }
    return () => { view.current++; };
  }, [active, generation]);

  const status = phase === "ready" ? draft?.failure ?? phase : phase;
  const values = draft?.values ?? (report && fields(report));
  const workspaceMib = Number(values?.workspaceMib);
  const profileMib = Number(values?.profileMib);
  const valid = [workspaceMib, profileMib].every(n => Number.isInteger(n) && n > 0 && n <= 0xffffffff);
  const changed = draft && (workspaceMib !== draft.limits.workspaceMib || profileMib !== draft.limits.profileMib);
  const busy = status === "loading" || status === "saving";
  const editable = status === "ready" || status === "saved";
  const canSave = !!changed && valid && status === "ready";
  return {
    report, status, values, busy, editable, canSave,
    invalid: editable && !!values && !valid,
    editing: draft !== null,
    change(key: keyof Fields, value: string) {
      if (!values || !report || !editable || saving.current) return;
      const { version, limits } = draft ?? report;
      setDraft({ version, limits, values: { ...values, [key]: value } });
      setPhase("ready");
    },
    reload() {
      if (saving.current) return;
      setDraft(null);
      reload(value => value + 1);
    },
    async save() {
      if (!canSave || !draft || saving.current) return;
      const current = view.current;
      saving.current = true;
      setPhase("saving");
      try {
        const next = await discussionStorage.set(draft.version, { workspaceMib, profileMib });
        setDraft(null);
        if (view.current === current) {
          setReport(next);
          setPhase("saved");
        }
      } catch (error) {
        setDraft({ ...draft, failure: error === "conflict" ? "conflict" : "failed" });
        setPhase("ready");
      } finally {
        saving.current = false;
        // A visit that began during Save deferred its read until the write settled.
        if (view.current !== current) reload(value => value + 1);
      }
    },
  };
}

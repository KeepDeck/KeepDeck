import { useCallback, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore } from "react";
import { useRuntimePart } from "./runtimeContext";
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
  return { projectMib: String(report.limits.projectMib), profileMib: String(report.limits.profileMib) };
}

// Only the visible section follows the deck. A rename changes labels alone.
export function useDiscussionProjectNames(refresh: () => void) {
  const store = useRuntimePart("deckStore");
  const projects = useSyncExternalStore(store.subscribe, () => store.getSnapshot().projects);
  const ids = useMemo(() => JSON.stringify(projects.map(project => project.id).sort()), [projects]);
  const previous = useRef(ids);
  useLayoutEffect(() => {
    if (previous.current === ids) return;
    previous.current = ids;
    refresh();
  }, [ids, refresh]);
  return useMemo(() => new Map(projects.map(project => [project.id, project.name])), [projects]);
}

export function useDiscussionStorage(active: boolean) {
  const [report, setReport] = useState<DiscussionStorage | null>(null);
  const [draft, setDraft] = useState<Draft | null>(null);
  const [phase, setPhase] = useState<Phase>("loading");
  const [generation, reload] = useState(0);
  const view = useRef(0);
  const saving = useRef(false);

  const refresh = useCallback(() => reload(value => value + 1), []);
  const listening = useRef<Promise<void> | null>(null);

  // Subscribe before reading so a cleanup during the first read is visible.
  useLayoutEffect(() => {
    if (!active) return;
    let live = true;
    const subscription = discussionStorage.cleaned(() => {
      if (live) refresh();
    });
    // If notifications are unavailable, manual reload and tab visits still work.
    listening.current = subscription.then(() => {}, () => {});
    return () => {
      live = false;
      void subscription.then(off => off(), () => {});
    };
  }, [active, refresh]);

  // A new visit owns a fresh report. A draft keeps its original version
  // until Save or an explicit discard, even if the limits changed elsewhere.
  useLayoutEffect(() => {
    if (!active) return;
    const current = view.current;
    setReport(null);
    setPhase("loading");
    async function read() {
      await listening.current;
      if (view.current !== current) return;
      try {
        const next = await discussionStorage.read();
        if (view.current !== current) return;
        setReport(next);
        setPhase("ready");
      } catch {
        if (view.current === current) setPhase("unavailable");
      }
    }
    if (!saving.current) void read();
    return () => { view.current = current + 1; };
  }, [active, generation]);

  const status = phase === "ready" ? draft?.failure ?? phase : phase;
  const values = draft?.values ?? (report && fields(report));
  const projectMib = Number(values?.projectMib);
  const profileMib = Number(values?.profileMib);
  const valid = [projectMib, profileMib].every(n => Number.isInteger(n) && n > 0 && n <= 0xffffffff);
  const changed = draft && (projectMib !== draft.limits.projectMib || profileMib !== draft.limits.profileMib);
  const busy = status === "loading" || status === "saving";
  const editable = status === "ready" || status === "saved";
  const canSave = !!changed && valid && status === "ready";
  return {
    report, status, values, busy, editable, canSave, refresh,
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
      refresh();
    },
    async save() {
      if (!canSave || !draft || saving.current) return;
      const current = view.current;
      saving.current = true;
      setPhase("saving");
      try {
        const next = await discussionStorage.set(draft.version, { projectMib, profileMib });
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
        if (view.current !== current) refresh();
      }
    },
  };
}

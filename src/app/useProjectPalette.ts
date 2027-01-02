import { useEffect, useMemo, useRef, useState, useSyncExternalStore } from "react";
import { teamsOf, visibleProjects } from "../domain/deck";
import type { Asked } from "../ipc/generated/tasks/Asked";
import { afterWrite, enter, modes, previousFrame, rootFrame, stalePage, scopeOf, start, switchMode, typed, type Choice, type Session } from "../presentation/palette/session";
import { teamVisible } from "../presentation/goTo/goToView";
import type { Row } from "../presentation/palette/rows";
import { paletteView, sections, words } from "../presentation/palette/view";
import { heldBoard } from "../presentation/tasks/boardView";
import { changeRequest, pickedChange } from "../presentation/tasks/changes";
import { emptyDraft, newTaskOf } from "../presentation/tasks/formDraft";
import { teamNameIn } from "../presentation/tasks/words";
import { assignmentOf } from "../presentation/tasks/teamOnScreen";
import { NO_LABEL_TYPED } from "../presentation/tasks/picks";
import type { BoardAccess, BoardDialog } from "./tasks/useBoardDialog";
import { personIntent } from "./tasks/personIntent";
import { useGlances } from "./tasks/useGlance";
import { useMeasure } from "./tasks/useMeasure";
import { useTaskSearch } from "./tasks/useTaskSearch";
import type { PaletteNavigation } from "./useGoTo";
import { mintTaskUid } from "./ids";

export interface PaletteProps {
  navigation: PaletteNavigation;
  tasks: BoardAccess;
  recent: readonly string[];
  tracker?: NonNullable<BoardDialog["spotlight"]> & {
    pick: BoardDialog["pickInSpotlight"];
    back: BoardDialog["back"];
    pickFound?: NonNullable<BoardDialog["found"]>["pick"];
    leave(): void;
  };
  onClose(): void;
}

export function useProjectPalette({ navigation, tasks, recent, tracker, onClose }: PaletteProps, now: number) {
  const { facts } = navigation;
  const [session, set] = useState(() => {
    if (!tracker) return start("Go to");
    const initial = start("Tasks", tracker.opensOn, tracker.startsOn);
    initial.current.pages = tracker.pages;
    if (!tracker.managed) return initial;
    const { uid, life, row } = tracker.managed;
    const selected = enter(initial, uid, { kind: "task", uid, life, assignmentV: tracker.managed.card.assignmentV });
    return { ...selected, current: { ...selected.current, row } };
  });
  const [notice, say] = useState<string | null>(null);
  const [sending, wait] = useState(false);
  const mounted = useRef(true);
  useEffect(() => {
    mounted.current = true;
    return () => { mounted.current = false; };
  }, []);
  const frame = session.current;
  const { mode, text, page, back } = frame;
  const scope = scopeOf(frame);
  const projectId = scope?.projectId ?? (mode === "Tasks" && tracker ? tracker.projectId : facts.activeId);
  const project = visibleProjects(facts.projects).find((project) => project.id === projectId);
  const visibleId = project?.id;
  const { feed } = tasks;
  const snapshot = useSyncExternalStore(feed.subscribe, () => visibleId ? feed.view(visibleId) : null);
  const [unavailable, setUnavailable] = useState<string>();
  const failed = useSyncExternalStore(feed.subscribe, () => visibleId ? feed.refused(visibleId) : null);
  const board = heldBoard(snapshot);
  const life = snapshot?.life ?? -1;
  useEffect(() => {
    if (!visibleId) return;
    let watching = true;
    if (!feed.on()) void tasks.open().then(() => {
      if (watching && !feed.on() && !feed.view(visibleId)) setUnavailable(visibleId);
    });
    const release = feed.watch(visibleId);
    return () => { watching = false; release(); };
  }, [tasks, feed, visibleId]);
  const roster = project?.teams;
  const teams = useMemo(() => Object.fromEntries(teamsOf({ teams: roster }).map((team) => [team.id, team.name])), [roster]);
  const starts = frame.pages?.starts ?? [];
  const startAt = starts[starts.length - 1] ?? 0;
  const filter = page.kind === "tasks" ? page.scope : undefined;
  const search = useMemo(() => ({
    life, teams, range: startAt || filter ? { start: startAt, teamId: filter?.teamId, role: filter?.role } : undefined,
  }), [life, teams, startAt, filter]);
  const query = page.kind === "root" || page.kind === "tasks" ? text : "";
  const answer = useTaskSearch(tasks, board && visibleId ? visibleId : null, query, board, search, snapshot?.version);
  if (page.kind === "members" && back && !teamVisible(facts, page.scope.teamId)) {
    set({ ...session, current: { ...rootFrame(back), rests: true } });
    say(words.noRunningMembers);
  } else if (stalePage(frame, visibleId, life, snapshot?.version, teams, answer?.version)) {
    // A background reset must never turn Enter on a hit into a write on the open card.
    set({ ...session, current: { ...frame, pages: undefined, row: null, rests: true } });
  }
  const listQuery = !startAt && tracker && mode === "Tasks" && page.kind === "root" ? query : "";
  const listAnswer = useTaskSearch(tasks, visibleId ?? null, listQuery, board);
  const label = page.kind === "field" && page.field === "label" ? text : "";
  const measured = useMeasure(label, async (of) => ({ ...await tasks.doors.measureLabel(of), of }), !!label);
  const ctx = {
    frame, facts, project, board, life, startAt, answer, recent, managed: tracker?.managed,
    tracker: tracker && {
      choice: tracker.choice, stageTeam: tracker.stageTeam,
      viewOf: (text: string, hits: typeof answer) => tracker.viewOf(text, hits, listAnswer),
    },
  };
  const view = paletteView(ctx, measured?.of === label ? measured : NO_LABEL_TYPED, now);
  const glances = useGlances(tasks, visibleId ?? null, board, null, teamsOf({ teams: roster }), now);
  const transition = (next: Session) => { set(next); say(null); };
  const previous = () => {
    const parent = previousFrame(frame);
    if (!parent || sending) return;
    if (page.kind === "task" && page.uid === tracker?.managed?.uid && parent.page.kind === "root") tracker.back?.();
    transition({ current: parent, saved: session.saved });
  };
  const switchTo = (to: string | number, row: Row | null) => {
    if (!sending) transition(switchMode(session, to, row?.value ?? null));
  };
  const toggle = () => {
    navigation.toggle();
    say(null);
  };

  const result = (answer: Asked) => {
    const message = words.result(answer);
    if (!mounted.current) {
      if (message) navigation.alert(words.alert, message);
      return;
    }
    if (answer.kind === "applied") {
      if (page.kind === "field" && page.field !== "label" && !message && tracker?.managed &&
        back?.page.kind === "task" && back.page.uid === tracker.managed.uid) onClose();
      else set(afterWrite(session, answer.tasks));
    }
    say(message);
  };

  const choose = (pick: Choice, row: Row) => {
    if (!project || !visibleId || sending) return;
    const fresh = feed.view(visibleId);
    const live = heldBoard(fresh);
    if (row.key && board?.tasks[row.value] && (life !== fresh?.life || live?.tasks[row.value]?.head.id !== row.key)) {
      say(words.missing);
      return;
    }
    switch (pick.kind) {
      case "controlTeam":
        tracker?.leave();
        navigation.controlTeam(pick.scope.projectId, pick.scope.teamId, pick.action);
        return;
      case "navigate":
        tracker?.leave();
        navigation.onGo(pick.place);
        return;
      case "found":
        onClose();
        void tracker?.pickFound?.(pick.value);
        return;
      case "tracker":
        if (pick.pick.kind === "step" && pick.pick.open.layer.kind === "found") {
          const task = board?.tasks[row.value];
          if (!task) return say(words.missing);
          transition(enter(session, row.value, { kind: "task", uid: row.value, life, assignmentV: task.head.assignmentV }));
        } else onClose();
        if (pick.pick.kind === "step" && pick.pick.open.back && frame.pages) {
          const { open } = pick.pick;
          tracker?.pick({ kind: "step", open: { ...open, back: { ...pick.pick.open.back, pages: frame.pages } } });
        } else tracker?.pick(pick.pick);
        return;
      case "open": {
        const task = live?.tasks[pick.uid];
        if (!task || life !== fresh?.life) return say(words.missing);
        if (tracker && tracker.projectId === visibleId) {
          onClose();
          tracker.pick({ kind: "open", id: task.head.id });
        } else {
          if (tracker) onClose();
          navigation.onTask(visibleId, task.head.id);
        }
        return;
      }
      case "turn": {
        if (!snapshot || snapshot.life !== fresh?.life || snapshot.version !== fresh.version) return say(words.missing);
        const positions = pick.next === undefined ? starts.slice(0, -1) : [...starts, pick.next];
        const pages = positions.length ? { starts: positions, project: visibleId, life, version: snapshot.version, readVersion: answer?.version ?? frame.pages?.readVersion, teams } : undefined;
        return transition({ ...session, current: { ...frame, pages, row: null, rests: false } });
      }
      case "toggle": return toggle();
      case "step": return transition(enter(session, row.value, pick.page, pick.text));
      case "rename":
        navigation.rename(visibleId, pick.scope.teamId, text.trim());
        return previous();
      case "create": {
        if (!board || !text.trim()) return;
        if (page.kind !== "create" || page.life !== fresh?.life || !live) return say(words.missing);
        const draft = tasks.memory.newTask(visibleId);
        if (draft.sending()) return say(words.busy);
        const task = newTaskOf({ ...emptyDraft(board.facts.defaultPriority), title: text.trim(), assignee: pick.scope.role ?? "" }, assignmentOf(pick.scope.teamId));
        wait(true);
        void draft.send(async () => {
          result(await personIntent(tasks, project, { kind: "create", task, uid: mintTaskUid() }, { life, uid: null }));
        }).finally(() => wait(false));
        return;
      }
      case "write": {
        const task = board?.tasks[pick.uid];
        const change = task && pickedChange(task.head.id, pick.field, pick.value, pick.chosen);
        const request = board && change && changeRequest(board, change.taskId, change.change);
        if (!request || !task) return say(words.missing);
        wait(true);
        void personIntent(tasks, project, request, { life, uid: pick.uid, teamId: task.head.teamId ?? undefined })
          .then(result).finally(() => wait(false));
        return;
      }
    }
  };

  const missing = !board && (mode === "Tasks" || !!query.trim());
  const loading = missing && unavailable !== visibleId && !failed && (!snapshot || snapshot.stage.kind === "loading");
  return {
    frame, view, glances, choose, startAt,
    scope: [project?.name, scope?.teamId && teamNameIn(teamsOf({ teams: roster }), assignmentOf(scope.teamId)), scope?.role].filter(Boolean).join(" · "),
    pending: loading || !!view.pending,
    waiting: sending ? "all" as const : mode === "Tasks" && (loading || view.pending) ? "first" as const : null,
    note: sending ? words.busy : notice ?? view.note ?? (missing ? (loading ? words.loading : words.unavailable) : null),
    onText: (value: string) => { if (!sending) transition(typed(session, value)); },
    onBack: back ? previous : null,
    modes: {
      current: mode, labels: modes, select: switchTo, cycle: switchTo,
      local: page.kind === "root" ? sections[mode].actions(facts.teamFilter !== null, toggle) : [],
    },
  };
}

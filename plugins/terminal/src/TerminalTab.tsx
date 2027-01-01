import { useId, useLayoutEffect, useRef, useState, useSyncExternalStore, type ComponentType } from "react";
import type { TerminalViewProps, ViewInstance, VisibleView } from "@keepdeck/plugin-api";
import { Button } from "@keepdeck/ui-kit/Button";
import { Dropdown } from "@keepdeck/ui-kit/Dropdown";
import { CloseIcon, PlusIcon } from "@keepdeck/ui-kit/icons";
import { TerminalAction, TerminalCaption } from "@keepdeck/ui-kit/TerminalCaption";
import { followRootSelection, initialRootSelection, pickRoot, projectRoots } from "@keepdeck/ui-kit/rootSelection";
import type { Shell, ShellManager } from "./manager";

interface Panel {
  facts: VisibleView;
  visit: number;
  interaction: number;
  expanded: boolean;
  targets: ReturnType<typeof projectRoots>["targets"];
  target: string | undefined;
}

/** Keep folder and layout choices with the workspace. A new visit gets
 * fresh focus and confirmation state, even for a batched hide and show. */
export function createTerminalView(
  initial: VisibleView,
  manager: ShellManager,
  TerminalView: ComponentType<TerminalViewProps>,
): ViewInstance {
  const listeners = new Set<() => void>();
  let roots = projectRoots(initial);
  let selection = initialRootSelection(roots.input);
  let expanded = false;
  let visit = 0;
  let interaction = 0;
  let disposed = false;
  function panel(facts: VisibleView): Panel {
    return { facts, visit, interaction, expanded, targets: roots.targets, target: selection.target };
  }
  let current: Panel | null = panel(initial);
  const read = () => current;
  function subscribe(listener: () => void) {
    listeners.add(listener);
    return () => { listeners.delete(listener); };
  }
  function publish(next: Panel | null) {
    current = next;
    for (const listener of listeners) listener();
  }
  function setTarget(target: string) {
    if (!current?.facts.interactive || !roots.input.roots.includes(target)) return;
    selection = pickRoot(selection, target);
    publish(panel(current.facts));
  }
  function setExpanded(value: boolean) {
    if (!current?.facts.interactive) return;
    expanded = value;
    publish(panel(current.facts));
  }
  return {
    Component: function ShellView() {
      const state = useSyncExternalStore(subscribe, read, read);
      return state && <TerminalTab key={state.visit} {...state} manager={manager}
        TerminalView={TerminalView} setTarget={setTarget} setExpanded={setExpanded} />;
    },
    update(facts) {
      if (disposed) return;
      if (facts.place === "hidden") {
        visit++;
        publish(null);
        return;
      }
      if (current?.facts.interactive && !facts.interactive) interaction++;
      roots = projectRoots(facts);
      selection = followRootSelection(selection, roots.input);
      publish(panel(facts));
    },
    dispose() {
      disposed = true;
      publish(null);
      listeners.clear();
    },
  };
}

interface Props extends Panel {
  manager: ShellManager;
  TerminalView: ComponentType<TerminalViewProps>;
  setTarget(target: string): void;
  setExpanded(value: boolean): void;
}

function outcome({ status }: Shell) {
  switch (status.kind) {
    case "starting": return "starting…";
    case "running": return "";
    case "exited": return status.code === null ? "terminated" : `exit ${status.code}`;
    case "failed": return "failed";
  }
}

function TerminalTab({ manager, facts, interaction, TerminalView, targets, target, setTarget, expanded, setExpanded }: Props) {
  const { workspace, interactive } = facts;
  const { shells, selected } = useSyncExternalStore(manager.subscribe, () => manager.read(workspace));
  const shown = shells.find((shell) => shell.id === selected);
  const [confirm, setConfirm] = useState(false);
  const [focus, setFocus] = useState<number>();
  // Blocking input cancels a pending action, but leaves the terminal and
  // its find field mounted even if React batches the two modal updates.
  const [previous, setPrevious] = useState(interaction);
  if (previous !== interaction) {
    setPrevious(interaction);
    setFocus(undefined);
    setConfirm(false);
  }
  const restoreFocus = useRef(false);
  const closeAction = useRef<HTMLButtonElement>(null);
  const row = useRef<HTMLButtonElement>(null);
  const create = useRef<HTMLButtonElement>(null);
  const live = shown?.status.kind === "running" || shown?.status.kind === "starting";

  useLayoutEffect(() => {
    if (restoreFocus.current) {
      restoreFocus.current = false;
      const control = expanded ? closeAction.current : row.current ?? create.current;
      control?.focus({ preventScroll: true });
    }
    row.current?.scrollIntoView?.({ block: "nearest", inline: "nearest" });
  }, [selected, expanded, confirm]);

  function pick(id: number) {
    setConfirm(false);
    setFocus(id);
    manager.select(workspace, id);
  }

  function start() {
    const place = targets.find((option) => option.value === target);
    if (!place) return;
    // WebKit does not focus a clicked button. Give pending focus an owner
    // so leaving the dock can cancel it before a slow shell opens.
    create.current?.focus({ preventScroll: true });
    setConfirm(false);
    setFocus(manager.open(workspace, { cwd: place.cwd, place: place.value }, place.label));
  }

  function close() {
    if (!shown) return;
    setConfirm(false);
    setExpanded(false);
    manager.close(workspace, shown.id);
    const next = manager.read(workspace).selected;
    const running = shells.find((shell) => shell.id === next)?.status.kind === "running";
    setFocus(running ? next : undefined);
    restoreFocus.current = !running;
  }

  return (
    <div className="shells" inert={!interactive} onBlurCapture={() => setFocus(undefined)}>
      <div className="shells__controls" hidden={expanded && !!shown}>
        <span className="form__label">Start in</span>
        <div className="shells__start">
          <Dropdown className="shells__target" options={targets} value={target ?? ""} onChange={setTarget} ariaLabel="Start in" />
          <Button ref={create} size="sm" variant="primary" disabled={target === undefined} onClick={start}><PlusIcon /> New Terminal</Button>
        </div>
        {shown && (
          <div className="shells__list" role="group" aria-label="Sessions">
            {shells.map((shell) => (
              <button
                key={shell.id}
                type="button"
                ref={shown === shell ? row : undefined}
                title={`Shell ${shell.id} · ${shell.cwd} · ${outcome(shell) || "running"}`}
                aria-pressed={shown === shell}
                onClick={(event) => {
                  event.currentTarget.focus({ preventScroll: true });
                  pick(shell.id);
                }}
              >
                <span className={`shells__dot shells__dot--${shell.status.kind}`} />
                Shell {shell.id}
              </button>
            ))}
          </div>
        )}
      </div>
      {shown ? (
        <div className="shells__session">
          {confirm && live ? (
            <CloseInline id={shown.id} close={close} cancel={() => {
              restoreFocus.current = shown.status.kind === "starting";
              setConfirm(false);
              setFocus(shown.status.kind === "running" ? shown.id : undefined);
            }} />
          ) : (
            <TerminalCaption
              name={`Shell ${shown.id}`}
              detail={shown.label}
              status={outcome(shown)}
              title={`Started in ${shown.cwd}`}
              expanded={expanded}
              expandLabel="Expand session"
              toggle={() => setExpanded(!expanded)}
            >
              <TerminalAction ref={closeAction} title="Close terminal" onClick={live ? () => setConfirm(true) : close}>
                <CloseIcon />
              </TerminalAction>
            </TerminalCaption>
          )}
          {shown.terminal && (
            <TerminalView
              key={shown.terminal}
              terminal={shown.terminal}
              cwd={shown.cwd}
              input={interactive && shown.status.kind === "running"}
              autoFocus={interactive && focus === shown.id && !confirm}
            />
          )}
          {shown.status.kind === "failed" && (
            <div className="shells__error kd-selectable">Could not start shell. {shown.status.message}</div>
          )}
        </div>
      ) : (
        <div className="shells__empty">
          <b>No active terminals</b>
          Choose a folder and click New Terminal.
        </div>
      )}
    </div>
  );
}

function CloseInline({ id, close, cancel }: { id: number; close(): void; cancel(): void }) {
  const question = useId();
  const safe = useRef<HTMLButtonElement>(null);
  useLayoutEffect(() => safe.current?.focus({ preventScroll: true }), []);
  return (
    <div
      className="shells__confirm"
      role="group"
      aria-labelledby={question}
      onKeyDown={(event) => {
        if (event.key !== "Escape") return;
        event.stopPropagation();
        event.preventDefault();
        cancel();
      }}
    >
      <span id={question}>Close Shell {id} and stop its process?</span>
      <div className="shells__actions">
        <Button size="sm" ref={safe} onClick={cancel}>Cancel</Button>
        <button type="button" className="btn-destructive" onClick={close}>Close</button>
      </div>
    </div>
  );
}

import { useId, useLayoutEffect, useRef, useState, useSyncExternalStore, type ComponentType } from "react";
import type { DockTabProps, TerminalViewProps } from "@keepdeck/plugin-api";
import { Button } from "@keepdeck/ui-kit/Button";
import { Dropdown } from "@keepdeck/ui-kit/Dropdown";
import { CloseIcon, PlusIcon } from "@keepdeck/ui-kit/icons";
import { TerminalAction, TerminalCaption } from "@keepdeck/ui-kit/TerminalCaption";
import { useTerminalTarget } from "@keepdeck/ui-kit/useRootSelection";
import type { Shell, ShellManager } from "./manager";

interface Props extends DockTabProps {
  manager: ShellManager;
  TerminalView: ComponentType<TerminalViewProps>;
}

function outcome({ status }: Shell) {
  switch (status.kind) {
    case "starting": return "starting…";
    case "running": return "";
    case "exited": return status.code === null ? "terminated" : `exit ${status.code}`;
    case "failed": return "failed";
  }
}

export function TerminalTab({ manager, workspace, selectedPaneId, TerminalView }: Props) {
  const { targets, target, setTarget } = useTerminalTarget(workspace, selectedPaneId);
  const { shells, selected } = useSyncExternalStore(manager.subscribe, () => manager.read(workspace));
  const shown = shells.find((shell) => shell.id === selected);
  const [expanded, setExpanded] = useState(false);
  const [confirm, setConfirm] = useState(false);
  const [focus, setFocus] = useState<number>();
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
    // WebKit does not focus a clicked button. Give pending focus an owner
    // so leaving the dock can cancel it before a slow shell opens.
    create.current?.focus({ preventScroll: true });
    const label = targets.find((option) => option.value === target)?.label ?? target;
    setConfirm(false);
    setFocus(manager.open(workspace, target, label));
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
    <div className="shells" onBlurCapture={() => setFocus(undefined)}>
      <div className="shells__controls" hidden={expanded && !!shown}>
        <span className="form__label">Start in</span>
        <div className="shells__start">
          <Dropdown className="shells__target" options={targets} value={target} onChange={setTarget} ariaLabel="Start in" />
          <Button ref={create} size="sm" variant="primary" onClick={start}><PlusIcon /> New Terminal</Button>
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
              input={shown.status.kind === "running"}
              autoFocus={focus === shown.id && !confirm}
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

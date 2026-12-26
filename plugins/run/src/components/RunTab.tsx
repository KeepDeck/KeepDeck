import { useState, useSyncExternalStore } from "react";
import type { ViewInstance, VisibleView } from "@keepdeck/plugin-api";
import { createRunModel, type RunModel, type RunSnapshot } from "../runView";
import {
  addPreset,
  commandRows,
  openInTitle,
  removePreset,
  resolveOpenApp,
  sameWorkspace,
  takesInput,
  updatePreset,
  type RunSession,
} from "../domain";
import { getRuntime } from "../runtime";
import { useOpenApp } from "./useOpenApp";
import { useOpenApps } from "./useOpenApps";
import { usePresets } from "./usePresets";
import { useRunSessions } from "./useRunSessions";
import { Button } from "@keepdeck/ui-kit/Button";
import { Dropdown } from "@keepdeck/ui-kit/Dropdown";
import { noAutoCorrect } from "@keepdeck/ui-kit/inputProps";
import { shortPath } from "@keepdeck/ui-kit/paths";
import {
  CloseIcon,
  EditIcon,
  KeyboardIcon,
  PlayFillIcon,
  PlayIcon,
  StopFillIcon,
} from "@keepdeck/ui-kit/icons";
import { RunLog } from "./RunLog";

export function createRunView(initial: VisibleView): ViewInstance {
  const model = createRunModel(initial);
  return {
    Component() {
      const snapshot = useSyncExternalStore(model.subscribe, model.getSnapshot, model.getSnapshot);
      // A hide and return can be batched. The previous terminal attachment
      // was detached synchronously and needs a fresh DOM ref either way.
      return snapshot && <RunTab key={snapshot.visit} model={model} snapshot={snapshot} />;
    },
    update: model.update,
    dispose: model.dispose,
  };
}

/**
 * The Run tab: one command — one row. Each row fuses a saved command with its
 * live state for the CURRENT target: the state glyph on the left doubles as the
 * control — visible at rest while running (stop), on hover otherwise (run / run
 * again) — instances in other targets indent as child rows, and re-running
 * replaces a dead session instead of piling a new one. The command form
 * collapses behind the section header's "+" (the workspaces-rail idiom) and
 * opens above the list. Everything here drives the run manager; nothing touches
 * the agent grid. Presets live in the plugin's per-workspace storage slot
 * (`usePresets`), not in props.
 */
function RunTab({ model, snapshot }: { model: RunModel; snapshot: RunSnapshot }) {
  const { workspace, targets, target, draft, picked, logOpen, armed } = snapshot;
  const { pick, setTarget, setDraft } = model;
  const [focusDraft, setFocusDraft] = useState(false);
  const command = draft?.command ?? "";
  const name = draft?.name ?? "";
  const { manager } = getRuntime();
  const [presets, savePresets, ready] = usePresets(workspace);
  // The "Open in" applications from the plugin's settings; the workspace's
  // own pick out of that list rides its storage slot. An emptied list hides
  // the row (openApp = null).
  const apps = useOpenApps();
  const openIn = useOpenApp(workspace);
  const openApp = resolveOpenApp(openIn.pick, apps);

  const sessions = useRunSessions().filter((session) =>
    sameWorkspace(session.workspace, workspace),
  );
  const rows = commandRows(presets, sessions, target);
  // Ids still held by live (possibly orphaned) sessions — a new preset must not
  // reuse one, or the running command rebinds to the fresh, unrelated row.
  const liveSessionPresetIds = sessions
    .map((s) => s.presetId)
    .filter((id): id is string => id !== undefined);
  const shown = logOpen
    ? (sessions.find((s) => s.id === picked) ?? sessions[sessions.length - 1])
    : undefined;
  const interactive = takesInput(shown, armed);

  const targetLabel = (s: RunSession) =>
    s.worktree === workspace.cwd
      ? "workspace folder"
      : (s.branch ?? shortPath(s.worktree));

  /** Launch a preset — in the current target, or a specific one (a child row's
   * re-run). Always sends the preset's CURRENT command: the manager's
   * replace-on-relaunch picks it up, so an edited command applies on the next
   * run instead of resurrecting the old snapshot. */
  const launchPreset = (
    preset: { id: string; name: string; command: string },
    where?: { worktree: string; branch?: string },
  ) => {
    const branch = workspace.panes.find((p) => p.cwd === target)?.branch;
    void manager
      .launchRun(
        workspace,
        where ?? { worktree: target, ...(branch && { branch }) },
        { presetId: preset.id, command: preset.command, name: preset.name },
      )
      .then(model.afterLaunch());
  };

  const closeDraft = () => setDraft(null);
  const openAdd = () => {
    setFocusDraft(true);
    setDraft({ presetId: null, command: "", name: "" });
  };
  const startEditing = (presetId: string) => {
    const preset = presets.find((p) => p.id === presetId);
    if (!preset) return;
    setFocusDraft(true);
    setDraft({ presetId, command: preset.command, name: preset.name });
  };

  /** Add / Save — store the draft as a command (rewrite when it came from a
   * row's ✎), never launching. Running is the row's job. */
  const saveDraft = () => {
    const line = command.trim();
    if (!ready || !line || !draft) return;
    savePresets(
      draft.presetId
        ? updatePreset(presets, draft.presetId, name, line)
        : addPreset(presets, name, line, liveSessionPresetIds),
    );
    closeDraft();
  };

  /** The state glyph: rest face shows the state, hover face IS the control —
   * except RUNNING, whose stop sits beside the dot at rest: a live process must
   * always show its off switch, and the dot stays a status light. `rerun`
   * overrides the dead-session action (preset rows relaunch with the preset's
   * current command); without it, the snapshot restarts (orphans — their old
   * command is all that's left of them). */
  const glyph = (
    s: RunSession | undefined,
    name: string,
    onIdleRun?: () => void,
    rerun?: () => void,
  ) => {
    const act = (title: string, run: () => void, icon: React.ReactNode) => (
      <button
        type="button"
        className="run__g-act"
        title={title}
        aria-label={`${title}: ${name}`}
        onClick={(e) => {
          e.stopPropagation();
          run();
        }}
      >
        {icon}
      </button>
    );
    if (!s) {
      return (
        <span className={`run__g${onIdleRun ? " run__g--actable" : ""}`}>
          <span className="run__g-rest run__g-idle">
            <PlayIcon />
          </span>
          {onIdleRun && act("Run", onIdleRun, <PlayFillIcon />)}
        </span>
      );
    }
    switch (s.status.kind) {
      case "running":
        return (
          <span className="run__g run__g--live">
            <span className="run__dot run__dot--running" />
            {act("Stop", () => manager.stopRun(s.id), <StopFillIcon />)}
          </span>
        );
      case "stopping":
        return (
          <span className="run__g">
            <span className="run__g-rest run__dot run__dot--stopping" />
          </span>
        );
      case "exited":
        return (
          <span className="run__g run__g--actable">
            <span
              className={`run__g-rest run__dot ${s.status.code === 0 ? "run__dot--exited" : "run__dot--failed"}`}
            />
            {act(
              "Run again",
              rerun ?? (() => void manager.restartRun(s.id)),
              <PlayFillIcon />,
            )}
          </span>
        );
      case "failed":
        return (
          <span className="run__g run__g--actable">
            <span className="run__g-rest run__dot run__dot--failed" />
            {act(
              "Run again",
              rerun ?? (() => void manager.restartRun(s.id)),
              <PlayFillIcon />,
            )}
          </span>
        );
    }
  };

  return (
    <div className="run" inert={!snapshot.interactive}>
      <div className="run__config">
        <span className="form__label">Run in</span>
        <Dropdown
          className="run__target"
          options={targets}
          value={target}
          onChange={setTarget}
          ariaLabel="Run in"
        />

        {/* The same target, opened in an application from the plugin's
            settings — the pick is remembered per workspace (useOpenApp). */}
        {openApp && (
          <>
            <span className="form__label">Open in</span>
            <div className="run__open">
              <Dropdown
                className="run__open-app"
                options={apps.map((app) => ({ value: app, label: app }))}
                value={openApp}
                onChange={openIn.setPick}
                ariaLabel="Open in"
              />
              <Button
                size="sm"
                className="run__open-go"
                onClick={() => openIn.open(target, openApp)}
                title={openInTitle(target, openApp)}
              >
                Open
              </Button>
            </div>
          </>
        )}

        <div className="run__sect">
          <span className="form__label">Commands</span>
          <button
            type="button"
            className="run__sect-add"
            onClick={draft ? closeDraft : openAdd}
            title="Add command"
            aria-label="Add command"
            aria-expanded={draft !== null}
          >
            +
          </button>
        </div>

        {draft && (
          // The command form lives ABOVE the list and only while in use.
          <div className="run__form">
            <textarea
              {...noAutoCorrect}
              className="form__input run__command"
              value={command}
              rows={3}
              autoFocus={focusDraft}
              onChange={(e) => setDraft({ ...draft, command: e.target.value })}
              onKeyDown={(e) => {
                // Enter inserts a newline (multi-line commands are legitimate
                // shell); ⌘/Ctrl+Enter saves.
                if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) {
                  e.preventDefault();
                  saveDraft();
                }
              }}
              placeholder="e.g. pnpm dev — $KEEPDECK_PORT is yours to use"
              aria-label="Command to run"
            />
            <input
              {...noAutoCorrect}
              className="form__input run__save-name"
              value={name}
              onChange={(e) => setDraft({ ...draft, name: e.target.value })}
              placeholder="Name (optional)"
              aria-label="Preset name"
            />
            <div className="run__launch">
              <button
                type="button"
                className="form__cancel run__go"
                onClick={closeDraft}
              >
                Cancel
              </button>
              <button
                type="button"
                className="form__create run__go"
                disabled={!ready || !command.trim()}
                onClick={saveDraft}
                title={command.trim() ? "Save the command" : "Type a command first"}
              >
                {draft.presetId ? "Save" : "Add"}
              </button>
            </div>
          </div>
        )}

        {rows.length === 0 && !draft && (
          <div className="run__empty">
            <span className="run__empty-title">No run commands yet</span>
            <span className="run__empty-sub">
              Add one to launch the app you're building —{" "}
              <code>$KEEPDECK_PORT</code>, the worktree and its branch come
              preset.
            </span>
          </div>
        )}

        <ul className="run__cmds">
          {rows.map((row) => {
            const { preset, session } = row;
            const rowName = row.preset ? row.preset.name : row.session.name;
            // Namespaced: preset ids (`run-N`) and session ids must never
            // produce the same key even if their numbers coincide.
            const key = row.preset ? `p:${row.preset.id}` : `s:${row.session.id}`;
            return (
              <li key={key} className="run__item">
                <div
                  className={`run__cmd${session && shown?.id === session.id ? " run__cmd--active" : ""}`}
                  onClick={session ? () => pick(session.id) : undefined}
                >
                  {glyph(
                    session,
                    rowName,
                    preset ? () => launchPreset(preset) : undefined,
                    preset ? () => launchPreset(preset) : undefined,
                  )}
                  <span className="run__cmd-name" title={preset?.command ?? session?.command}>
                    {rowName}
                  </span>
                  <span className="run__cmd-acts">
                    {preset ? (
                      <>
                        <button
                          type="button"
                          className="run__act"
                          onClick={(e) => {
                            e.stopPropagation();
                            startEditing(preset.id);
                          }}
                          title={`Edit "${rowName}"`}
                          aria-label={`Edit preset ${rowName}`}
                        >
                          <EditIcon />
                        </button>
                        <button
                          type="button"
                          className="run__act"
                          onClick={(e) => {
                            e.stopPropagation();
                            savePresets(removePreset(presets, preset.id));
                            // Dead sessions of a deleted command are swept — a
                            // same-named orphan row reading as "the delete
                            // didn't work" was exactly the reported bug; a
                            // RUNNING one stays visible until it stops.
                            manager.removeDeadRunsFor(workspace, preset.id);
                          }}
                          title={`Delete "${rowName}"`}
                          aria-label={`Delete preset ${rowName}`}
                        >
                          <CloseIcon />
                        </button>
                      </>
                    ) : (
                      // An orphan: its preset is gone — only the session itself
                      // can be dismissed (killing it if alive).
                      <button
                        type="button"
                        className="run__act"
                        onClick={(e) => {
                          e.stopPropagation();
                          manager.removeRun(session.id);
                        }}
                        title="Remove (kills the process if it still runs)"
                        aria-label={`Remove run ${rowName}`}
                      >
                        <CloseIcon />
                      </button>
                    )}
                  </span>
                  <span
                    className={`run__cmd-meta${metaBad(row.session) ? " run__cmd-meta--bad" : ""}`}
                  >
                    {sessionNote(row.session)}
                  </span>
                </div>
                {row.elsewhere.map((s) => (
                  <div
                    key={s.id}
                    className={`run__cmd run__cmd--child${shown?.id === s.id ? " run__cmd--active" : ""}`}
                    onClick={() => pick(s.id)}
                  >
                    {glyph(
                      s,
                      `${rowName} (${targetLabel(s)})`,
                      undefined,
                      preset
                        ? () =>
                            launchPreset(preset, {
                              worktree: s.worktree,
                              ...(s.branch && { branch: s.branch }),
                            })
                        : undefined,
                    )}
                    <span className="run__cmd-name" title={s.worktree}>
                      {targetLabel(s)}
                    </span>
                    <span className="run__cmd-acts">
                      <button
                        type="button"
                        className="run__act"
                        onClick={(e) => {
                          e.stopPropagation();
                          manager.removeRun(s.id);
                        }}
                        title="Remove (kills the process if it still runs)"
                        aria-label={`Remove run ${rowName} in ${targetLabel(s)}`}
                      >
                        <CloseIcon />
                      </button>
                    </span>
                    <span
                      className={`run__cmd-meta${metaBad(s) ? " run__cmd-meta--bad" : ""}`}
                    >
                      {sessionNote(s)}
                    </span>
                  </div>
                ))}
              </li>
            );
          })}
        </ul>
      </div>

      {shown && (
        <div
          className={`run__logbox${interactive ? " run__logbox--interactive" : ""}`}
        >
          <div className="run__logcap" title={`${shown.command} · ${shown.worktree}`}>
            <span className="run__logcap-text">
              <b>{shown.name}</b> · {targetLabel(shown)}
              {sessionNote(shown) && <> · {sessionNote(shown)}</>}
            </span>
            {shown.status.kind === "running" && (
              <button
                type="button"
                className={`run__logcap-act${interactive ? " run__logcap-act--on" : ""}`}
                aria-pressed={interactive}
                disabled={shown.terminal === null}
                onClick={() => model.setInput(shown.id, interactive ? null : shown.terminal)}
                title={
                  interactive
                    ? `Read-only — stop sending input to "${shown.name}"`
                    : `Send input to "${shown.name}" (answer prompts)`
                }
                aria-label={
                  interactive
                    ? `Disable input for ${shown.name}`
                    : `Enable input for ${shown.name}`
                }
              >
                <KeyboardIcon />
              </button>
            )}
            {shown.status.kind === "running" && (
              <button
                type="button"
                className="run__logcap-act"
                onClick={() => manager.stopRun(shown.id)}
                title={`Stop "${shown.name}"`}
                aria-label={`Stop ${shown.name}`}
              >
                <StopFillIcon />
              </button>
            )}
            <button
              type="button"
              className="run__logcap-act"
              onClick={model.hideLog}
              title="Hide the log"
              aria-label="Hide the log"
            >
              <CloseIcon />
            </button>
          </div>
          <RunLog key={shown.id} session={shown} input={interactive} />
        </div>
      )}
    </div>
  );
}

/** The row's muted note: the port while alive, the outcome after. */
function sessionNote(s: RunSession | undefined): string {
  if (!s) return "";
  switch (s.status.kind) {
    case "running":
      return s.port !== undefined ? `:${s.port}` : "";
    case "stopping":
      return "stopping…";
    case "exited":
      return s.status.code === null ? "terminated" : `exit ${s.status.code}`;
    case "failed":
      return "spawn failed";
  }
}

/** Whether the note reads as a failure (colors the meta). */
function metaBad(s: RunSession | undefined): boolean {
  if (!s) return false;
  return (
    s.status.kind === "failed" ||
    (s.status.kind === "exited" && s.status.code !== 0 && s.status.code !== null)
  );
}

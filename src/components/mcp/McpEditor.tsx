import { AccountNotice, Permissions } from "./McpAccess";
import { useBrowserLogin, type LoginRequest } from "./useBrowserLogin";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { MCP_SERVER_NAME_RULE, type McpServerBodyProblem } from "../../domain/mcp";
import { EditorFrame } from "../library/EditorFrame";
import { suggestedName, type McpForm } from "./mcpForm";
import { Segmented } from "@keepdeck/ui-kit/Segmented";

/** What the dialog decided about the current form — the editor renders
 * verdicts, it never re-derives them. */
export interface McpValidation {
  nameProblem: "empty" | "invalid" | null;
  nameTaken: boolean;
  bodyProblem: McpServerBodyProblem;
  /** The first environment or header line that is not a pair. */
  badLine: string | null;
  vanished: boolean;
}

interface McpEditorProps {
  workspace: string | null;
  canSignIn: boolean;
  loginRequest: LoginRequest;
  creating: boolean;
  savedName: string | null;
  scopeLabel: string;
  /** The bundled tier uses this same panel without exposing any write control. */
  readOnly?: boolean;
  readOnlyNotice?: string;
  readOnlyHint?: string;
  /** The stored file could not be read: what is typed here replaces it. */
  repairing: string | null;
  form: McpForm;
  baseline: McpForm;
  dirty: boolean;
  validation: McpValidation;
  canSave: boolean;
  busy: boolean;
  error: string | null;
  onField(key: keyof McpForm, value: string): void;
  onSubmit(): void;
  onDelete(): void;
  /** What else a saved server can be told to do. */
  headingActions?: ReactNode;
  onDiscard(): void;
}

const TRANSPORTS: { value: McpForm["transport"]; label: string }[] = [
  { value: "stdio", label: "Local process" },
  { value: "http", label: "Remote endpoint" },
];

const AUTHENTICATION: { value: McpForm["authentication"]; label: string }[] = [
  { value: "none", label: "None" },
  { value: "browser", label: "Browser sign-in" },
  { value: "token", label: "Bearer token" },
  { value: "headers", label: "Custom headers" },
];

function HeaderField({ value, onChange }: { value: string; onChange(value: string): void }) {
  return (
    <>
      <label className="form__label" htmlFor="mcp-headers">
        Headers · Name: value per line
      </label>
      <textarea
        id="mcp-headers"
        className="form__input library__lines"
        value={value}
        onChange={(e) => onChange(e.target.value)}
        placeholder="X-Org: …"
        spellCheck={false}
      />
    </>
  );
}

/** The server editor's fields inside the shared frame — a CONTROLLED form:
 * the dialog's state machine owns every decision; this only renders it. */
export function McpEditor({
  creating,
  workspace,
  canSignIn,
  loginRequest,
  savedName,
  scopeLabel,
  readOnly = false,
  readOnlyNotice,
  readOnlyHint,
  repairing,
  form,
  baseline,
  dirty,
  validation,
  canSave,
  busy,
  error,
  onField,
  onSubmit,
  onDelete,
  headingActions,
  onDiscard,
}: McpEditorProps) {
  const [environment, showEnvironment] = useState(Boolean(form.env));
  const login = useBrowserLogin(form, workspace, savedName, onField, loginRequest);
  const [panel, setPanel] = useState<
    | { kind: "headers"; original: string; baseline: McpForm }
    | { kind: "permissions"; selected: string[] | null }
    | null
  >(null);
  const openPermissions = (limit = false) => {
    setPanel({ kind: "permissions", selected: limit ? login.catalog?.required ?? null : login.selection });
    login.inspect();
  };
  const firstField = useRef<HTMLInputElement>(null);
  // The keyboard starts at the first editable connection detail.
  useEffect(() => {
    if (creating) firstField.current?.focus();
  }, [creating, form.transport]);

  const field = (key: keyof McpForm) => (e: { target: { value: string } }) => {
    if (!readOnly) onField(key, e.target.value);
  };

  if (panel) {
    const grants = panel.kind === "permissions" && login.viewingGrants;
    const invalid = panel.kind === "headers" ? validation.badLine !== null : panel.selected?.length === 0;
    // A keyboard save can land while this panel stays open, even as the user types.
    const savedHeaders = panel.kind === "headers" && panel.baseline !== baseline;
    return (
      <>
        <div className="library__editor-head">
          <h3 className="library__editor-title">{panel.kind === "headers" ? "HTTP headers" : "Permissions"}</h3>
        </div>
        <div className="library__meta">
          {panel.kind === "permissions" ? (
            <Permissions login={login} selected={panel.selected}
              onSelect={(selected) => setPanel({ kind: "permissions", selected })} />
          ) : (
            <>
              <HeaderField value={form.headers} onChange={(value) => onField("headers", value)} />
              {invalid && <div className="form__error">Use one Name: value pair per line.</div>}
              {error && <div className="form__error kd-selectable" role="alert">{error}</div>}
              {savedHeaders && form.headers === baseline.headers && !busy && !error && (
                <div className="library__outcome" role="status">Headers saved</div>
              )}
            </>
          )}
        </div>
        <div className="library__actions">
          <span className="library__actions-gap" />
          <button type="button" className="form__cancel" disabled={busy} onClick={() => {
            if (panel.kind === "headers") {
              onField("headers", savedHeaders ? baseline.headers : panel.original);
              // Saving the first header can change None to Custom headers.
              if (savedHeaders) onField("authentication", baseline.authentication);
            } else if (login.pending) login.cancel();
            setPanel(null);
          }}>{grants ? "Back" : "Cancel"}</button>
          {!grants && (
            <button type="button" className="form__create" disabled={busy || login.pending || invalid}
              onClick={() => {
                if (panel.kind === "permissions") {
                  login.select(panel.selected);
                  if (!login.review?.additional) login.cancel();
                }
                setPanel(null);
              }}>Done</button>
          )}
        </div>
      </>
    );
  }
  return (
    <EditorFrame
      creating={creating}
      newTitle="New server"
      savedName={savedName}
      scopeLabel={scopeLabel}
      readOnly={readOnly}
      readOnlyNotice={readOnlyNotice}
      noun="server"
      dirty={dirty}
      vanished={validation.vanished}
      error={error}
      canSave={canSave}
      busy={busy || login.pending}
      onSubmit={onSubmit}
      onDelete={onDelete}
      onDiscard={onDiscard}
      headingActions={headingActions}
    >
      {repairing && (
        <div className="library__hint" role="status">
          This server's file could not be read — {repairing}. What you save here replaces it.
        </div>
      )}
      <div className="library__meta mcp-form">
        <div className="mcp-fields">
          <div className="library__meta">
            <label className="form__label" htmlFor="mcp-name">
              Name
            </label>
            <input
              id="mcp-name"
              className="form__input"
              value={form.name}
              onChange={field("name")}
              readOnly={readOnly}
              aria-readonly={readOnly}
              placeholder="server-name"
              spellCheck={false}
            />
            {validation.nameProblem === "empty" && (
              <div className="form__error">A server needs a name</div>
            )}
            {validation.nameProblem === "invalid" && (
              <div className="form__error">{`Use ${MCP_SERVER_NAME_RULE}`}</div>
            )}
            {validation.nameTaken && (
              <div className="form__error">A server with this name already exists in this scope</div>
            )}
          </div>
          <div className="library__meta">
            <span className="form__label">Transport</span>
            <Segmented
              ariaLabel="Transport"
              options={TRANSPORTS}
              value={form.transport}
              disabled={readOnly}
              onChange={(value) => onField("transport", value)}
            />
          </div>
        </div>
        {form.transport === "stdio" ? (
          <>
            <label className="form__label" htmlFor="mcp-command">
              Command
            </label>
            <input
              id="mcp-command"
              ref={firstField}
              className="form__input"
              value={form.command}
              onChange={field("command")}
              readOnly={readOnly}
              aria-readonly={readOnly}
              placeholder="npx"
              spellCheck={false}
            />
            {validation.bodyProblem === "empty-command" && (
              <div className="form__error">A local server needs a command to run</div>
            )}
            <label className="form__label" htmlFor="mcp-args">
              Arguments · one per line
            </label>
            <textarea
              id="mcp-args"
              className="form__input library__lines"
              value={form.args}
              onChange={field("args")}
              readOnly={readOnly}
              aria-readonly={readOnly}
              placeholder={"-y\n@scope/server"}
              spellCheck={false}
            />
            {readOnlyHint && <p className="library__readonly-hint">{readOnlyHint}</p>}
          </>
        ) : (
          <>
            <div className="mcp-url-label">
              <label className="form__label" htmlFor="mcp-url">URL</label>
              {!readOnly && form.authentication !== "headers" && (
                <button type="button" className="mcp-link" disabled={busy || login.pending}
                  onClick={() => setPanel({ kind: "headers", original: form.headers, baseline })}>
                  {form.headers.trim() ? "HTTP headers · Set" : "HTTP headers"}
                </button>
              )}
            </div>
            <input
              id="mcp-url"
              ref={firstField}
              className="form__input"
              value={form.url}
              onChange={field("url")}
              onBlur={() => {
                if (creating && !form.name) onField("name", suggestedName(form.url));
              }}
              readOnly={readOnly}
              aria-readonly={readOnly}
              placeholder="https://…/mcp/"
              spellCheck={false}
            />
            {validation.bodyProblem === "empty-url" && (
              <div className="form__error">A remote server needs a URL</div>
            )}
            {validation.bodyProblem === "two-credentials" && (
              <div className="form__error">
                {login.enabled ? "Remove Authorization, Proxy-Authorization and Host in HTTP headers." :
                  "Remove Authorization in HTTP headers or select Custom headers."}
              </div>
            )}
          </>
        )}
        {!readOnly && form.transport === "stdio" && (
          <>
            <button type="button" className="form__cancel" aria-expanded={environment}
              onClick={() => showEnvironment(!environment)}>
              {environment ? "Hide environment variables" : "Show environment variables"}
            </button>
            {environment && (
              <>
                <label className="form__label" htmlFor="mcp-env">
                  Environment · NAME=value per line
                </label>
                <textarea
                  id="mcp-env"
                  className="form__input library__lines"
                  value={form.env}
                  onChange={field("env")}
                  placeholder="API_TOKEN=…"
                  spellCheck={false}
                />
                <div className="library__hint">
                  Stored privately and handed to the server through its environment — never
                  written into an agent's config.
                </div>
              </>
            )}
          </>
        )}
        {!readOnly && form.transport === "http" && (
          <>
            <span className="form__label">Authentication</span>
            <Segmented
              className="mcp-authentication"
              ariaLabel="Authentication"
              options={AUTHENTICATION}
              value={form.authentication}
              disabled={busy}
              onChange={(value) => onField("authentication", value)}
            />
            {login.enabled && (
              <AccountNotice
                login={login}
                scope={scopeLabel}
                canSignIn={canSignIn}
                busy={busy}
                onPermissions={() => openPermissions()}
                onLimit={() => openPermissions(true)}
                onSignOut={login.signOut}
                onUndo={login.undoSignOut}
              />
            )}
            {!login.enabled && form.originalOauth && (
              <div className="library__hint">Save to sign out and remove access for existing panes.</div>
            )}
            {form.authentication === "token" ? (
              <>
                <label className="form__label" htmlFor="mcp-token">
                  Bearer token
                </label>
                <input
                  id="mcp-token"
                  className="form__input"
                  type="password"
                  value={form.bearerToken}
                  onChange={field("bearerToken")}
                  readOnly={readOnly}
                  aria-readonly={readOnly}
                  autoComplete="off"
                  spellCheck={false}
                />
                <div className="library__hint">
                  Sent as an Authorization header. Stored privately and referenced through the
                  agent's environment — never written into a config.
                </div>
              </>
            ) : form.bearerToken.trim() && (
              <div className="library__hint">Saving will remove the bearer token.</div>
            )}
            {form.authentication === "headers" && (
              <HeaderField value={form.headers} onChange={(value) => onField("headers", value)} />
            )}
          </>
        )}
        {validation.badLine !== null && (
          <div className="form__error">
            {`This line is not a pair: ${validation.badLine}`}
          </div>
        )}
        {login.enabled && login.signedIn && form.originalOauth !== form.oauth && (
          <div className="library__hint" role="status">Save this server, then relaunch existing agents to use this login.</div>
        )}
        {!readOnly && (
          <label className="settings__toggle mcp-share">
            <input
              id="mcp-share-connection"
              type="checkbox"
              checked={form.shareConnection === "on"}
              onChange={(e) => onField("shareConnection", e.target.checked ? "on" : "off")}
              aria-labelledby="mcp-share-label"
              aria-describedby="mcp-share-hint"
            />
            <span className="settings__toggle-text">
              <span id="mcp-share-label">Share connection</span>
              <span id="mcp-share-hint" className="settings__hint">
                Use one connection across panes.
                {login.enabled && " Separate connections still use the same account."}
              </span>
            </span>
          </label>
        )}
      </div>
    </EditorFrame>
  );
}

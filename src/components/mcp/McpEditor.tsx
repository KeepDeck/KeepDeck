import { AccountNotice, Permissions } from "./McpAccess";
import { useBrowserLogin } from "./useBrowserLogin";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { MCP_SERVER_NAME_RULE, type McpServerBodyProblem } from "../../domain/mcp";
import { EditorFrame } from "../library/EditorFrame";
import { keyValueLinesProblem, suggestedName, type McpForm } from "./mcpForm";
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
  dirty: boolean;
  validation: McpValidation;
  canSave: boolean;
  busy: boolean;
  error: string | null;
  onField(key: keyof McpForm, value: string): void;
  onSubmit(): void;
  onDelete(): void;
  /** What else a saved server can be told to do. */
  actions?: ReactNode;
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

export function HeaderField({ value, onChange }: { value: string; onChange(value: string): void }) {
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
  savedName,
  scopeLabel,
  readOnly = false,
  readOnlyNotice,
  readOnlyHint,
  repairing,
  form,
  dirty,
  validation,
  canSave,
  busy,
  error,
  onField,
  onSubmit,
  onDelete,
  actions,
}: McpEditorProps) {
  const [environment, showEnvironment] = useState(Boolean(form.env));
  const [advanced, setAdvanced] = useState<string | null>(null);
  const login = useBrowserLogin(form, workspace, savedName, onField);
  const [tab, setTab] = useState<"permissions" | "headers">("headers");
  const [selection, select] = useState<string[] | null>(null);
  const openAdvanced = (limit = false) => {
    setAdvanced(form.headers);
    setTab(login.enabled ? "permissions" : "headers");
    select(limit ? login.catalog?.required ?? null : login.selection);
    if (login.enabled) login.inspect();
  };
  const signIn = login.enabled && !login.signingOut && (!login.signedIn || !!login.review);
  const firstField = useRef<HTMLInputElement>(null);
  // The keyboard starts at the first editable connection detail.
  useEffect(() => {
    if (creating) firstField.current?.focus();
  }, [creating, form.transport]);

  const field = (key: keyof McpForm) => (e: { target: { value: string } }) => {
    if (!readOnly) onField(key, e.target.value);
  };

  if (advanced !== null) {
    return (
      <>
        <div className="library__editor-head">
          <h3 className="library__editor-title">Advanced</h3>
        </div>
        {login.enabled && (
          <Segmented<"permissions" | "headers"> ariaLabel="Advanced settings" options={[
            { value: "permissions", label: "Permissions" }, { value: "headers", label: "HTTP headers" },
          ]} value={tab} onChange={(value) => setTab(value)} />
        )}
        <div className="library__meta">
          {tab === "permissions" ? (
            <Permissions login={login} selected={selection} onSelect={select} />
          ) : (
            <HeaderField value={form.headers} onChange={(value) => onField("headers", value)} />
          )}
          {keyValueLinesProblem(form.headers, ":") !== null && (
            <div className="form__error">Use one Name: value pair per line.</div>
          )}
        </div>
        <div className="library__actions">
          <span className="library__actions-gap" />
          <button type="button" className="form__cancel" disabled={busy} onClick={() => {
            if (login.pending) login.cancel();
            onField("headers", advanced);
            setAdvanced(null);
          }}>Cancel</button>
          <button type="button" className="form__create"
            disabled={busy || login.pending || selection?.length === 0 || keyValueLinesProblem(form.headers, ":") !== null}
            onClick={() => {
              login.select(selection);
              if (!login.account?.extra.length) login.cancel();
              setAdvanced(null);
            }}>Done</button>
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
      submitLabel={signIn ? login.review ? "Continue in browser" : login.account?.expired ? "Sign in again…" : "Sign in…" : undefined}
      canSave={signIn ? canSignIn : canSave}
      busy={busy || login.pending}
      onSubmit={signIn ? () => void login.run(false) : onSubmit}
      onDelete={onDelete}
      actions={<>
        {actions}
        {form.transport === "http" && form.authentication !== "headers" && (
          <button type="button" className="form__cancel" disabled={busy || login.pending} onClick={() => openAdvanced()}>
            Advanced…
          </button>
        )}
      </>}
    >
      {repairing && (
        <div className="library__hint" role="status">
          This server's file could not be read — {repairing}. What you save here replaces it.
        </div>
      )}
      <div className="library__meta">
        <span className="form__label">Transport</span>
        <Segmented
          ariaLabel="Transport"
          options={TRANSPORTS}
          value={form.transport}
          disabled={readOnly}
          onChange={(value) => onField("transport", value)}
        />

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
            <label className="form__label" htmlFor="mcp-url">
              URL
            </label>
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
                {login.enabled ? "Remove Authorization, Proxy-Authorization and Host in Advanced." :
                  "Remove Authorization in Advanced or select Custom headers."}
              </div>
            )}
          </>
        )}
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
            {login.signingOut ? (
              <div className="library__hint">Save to sign out and disconnect existing panes.</div>
            ) : login.enabled && (
              <AccountNotice login={login} scope={scopeLabel} onLimit={() => openAdvanced(true)}
                onSignOut={login.signOut} />
            )}
            {login.enabled && !login.signedIn && login.selection && (
              <div className="library__hint">{login.selection.length} permissions requested</div>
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
            {form.authentication === "headers" ? (
              <HeaderField value={form.headers} onChange={(value) => onField("headers", value)} />
            ) : form.headers.trim() && (
              <div className="library__hint">Additional headers are set in Advanced and will be sent.</div>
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
          <label className="settings__toggle library__toggle">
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
                Allow multiple panes to use one connection to this server.
              </span>
            </span>
          </label>
        )}
      </div>
    </EditorFrame>
  );
}

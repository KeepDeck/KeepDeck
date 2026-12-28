import { useState } from "react";
import type { BrowserLogin } from "./useBrowserLogin";

function permissionCount(count: number) {
  return `${count} permission${count === 1 ? "" : "s"}`;
}

function permissionLabel({ viewingGrants, account, review, selection, catalog }: BrowserLogin) {
  if (viewingGrants) {
    if (!account) return "Permissions";
    return account.granted.length ? permissionCount(account.granted.length) : "Access managed by provider";
  }
  const requested = selection ?? review?.requested ?? catalog?.requested;
  return requested?.length ? `${permissionCount(requested.length)} requested` : "Permissions";
}

export function AccountNotice({
  login, scope, onLimit, onSignOut, onPermissions, onUndo, canSignIn, busy,
}: {
  login: BrowserLogin;
  scope: string;
  onLimit(): void;
  onSignOut(): void;
  onPermissions(): void;
  onUndo(): void;
  canSignIn: boolean;
  busy: boolean;
}) {
  const { pending, cancel, account, review, error, signingOut, signedIn } = login;
  const extra = account?.extra ?? [];
  if (pending) {
    return (
      <div className="mcp-account" role="status">
        <div className="mcp-account__status">
          <span className="mcp-account__dot mcp-account__dot--off" aria-hidden="true" />
          Waiting for the service or browser…
        </div>
        <button type="button" className="form__cancel" onClick={cancel}>Cancel</button>
      </div>
    );
  }
  const status = signingOut ? "Sign-out pending" : account?.expired ? "Sign-in expired"
    : signedIn ? "Signed in" : "Not signed in";
  const dot = signingOut || account?.expired ? " mcp-account__dot--warn" : signedIn ? "" : " mcp-account__dot--off";
  const signIn = () => void login.run("signIn");
  return (
    <>
      <div className="mcp-account">
        <div className="mcp-account__main">
          <div className="mcp-account__status">
            <span className={`mcp-account__dot${dot}`} aria-hidden="true" />
            <span>{status}</span>
            {!signingOut && (
              <>
                <span className="mcp-account__separator" aria-hidden="true">·</span>
                <button type="button" className="mcp-link" disabled={busy} onClick={onPermissions}>
                  {permissionLabel(login)}
                </button>
              </>
            )}
          </div>
          <div className="mcp-account__hint">
            {signingOut ? "Save to sign out and disconnect existing panes."
              : `Agents with access to this server in ${scope} use this account.`}
          </div>
        </div>
        <div className="mcp-account__actions">
          {signingOut ? (
            <button type="button" className="form__cancel" disabled={busy} onClick={onUndo}>Undo</button>
          ) : (
            <>
              {(signedIn || account?.expired) && (
                <button type="button" className="form__cancel" disabled={busy} onClick={onSignOut}>Sign out</button>
              )}
              {!login.viewingGrants && (
                <button type="button" className="form__create" disabled={busy || !canSignIn} onClick={signIn}>
                  {review ? "Continue in browser" : signedIn || account?.expired ? "Sign in again…" : "Sign in…"}
                </button>
              )}
            </>
          )}
        </div>
      </div>
      {!signingOut && extra.length > 0 && !review && !login.selection && (
        <div className="library__hint" role="status">
          The provider requested additional access · {extra.join(", ")}. The previous call will not be repeated.
          <button type="button" className="form__cancel" disabled={busy || !canSignIn} onClick={() => void login.run("extend")}>Review access</button>
        </div>
      )}
      {!signingOut && review && (
        <div className="library__hint" role="alert">
          {review.additional ? "Keep current permissions and request additional access?" :
            `Request all ${review.requested.length} permissions? The server lists no minimum.`}
          <div className="mcp-access">
            <button type="button" className="form__cancel" disabled={busy} onClick={onLimit}>{review.additional ? "Show permissions" : "Limit access"}</button>
            <button type="button" className="form__cancel" disabled={busy} onClick={cancel}>Cancel</button>
          </div>
        </div>
      )}
      {error && <div className="form__error" role="alert">{error}</div>}
    </>
  );
}

export function Permissions({ login, selected, onSelect }: {
  login: BrowserLogin;
  selected: string[] | null;
  onSelect(value: string[] | null): void;
}) {
  const [query, search] = useState("");
  const matches = (scope: string) => scope.toLowerCase().includes(query.trim().toLowerCase());
  const { catalog, account } = login;
  const searching = (
    <input type="search" className="form__input" value={query} aria-label="Find permission"
      onChange={(e) => search(e.target.value)} placeholder="Find permission" />
  );
  if (login.viewingGrants) {
    if (!account) return <p className="library__hint" role="status">{login.error ?? "Reading account permissions…"}</p>;
    const granted = account.granted;
    return (
      <>
        <p className="library__hint">{granted.length ? "Granted by the provider" : "The provider did not return a list of permissions."}</p>
        {granted.length > 0 && <>{searching}<div className="mcp-scopes__list">
          {granted.filter(matches).map((scope) => <code key={scope}>{scope}</code>)}
        </div></>}
      </>
    );
  }
  if (!catalog) return <p className="library__hint" role="status">{login.pending ? "Reading server permissions…" : login.error ?? "Enter a server URL first."}</p>;
  if (!catalog.available.length) {
    return <p className="library__hint">The server lists no permissions. The provider will determine access in your browser.</p>;
  }
  const requested = selected ?? catalog.requested;
  const available = catalog.available.filter((scope) => !requested.includes(scope));
  return (
    <>
      <p className="library__hint">
        {catalog.required.length ? "Required permissions stay in the request." : "The server lists no minimum. Choose the permissions you need."}
      </p>
      <div className="mcp-access">
        {searching}
        <button type="button" className="form__cancel" onClick={() => onSelect(null)}>Automatic</button>
        <button type="button" className="form__cancel" onClick={() => onSelect(catalog.required)}>Clear optional</button>
      </div>
      <div className="mcp-scopes">
        <section>
          <h4 className="form__label">Available · {available.length}</h4>
          <div className="mcp-scopes__list">
            {available.filter(matches).map((scope) => (
              <button type="button" key={scope} aria-label={`Add ${scope}`} onClick={() => onSelect([...requested, scope])}>
                <code>{scope}</code>+
              </button>
            ))}
          </div>
        </section>
        <section>
          <h4 className="form__label">Requested · {requested.length}</h4>
          <div className="mcp-scopes__list">
            {requested.filter(matches).map((scope) => catalog.required.includes(scope) ? (
              <div key={scope}><code>{scope}</code>Required</div>
            ) : (
              <button type="button" key={scope} aria-label={`Remove ${scope}`}
                onClick={() => onSelect(requested.filter((s) => s !== scope))}><code>{scope}</code>−</button>
            ))}
          </div>
        </section>
      </div>
    </>
  );
}

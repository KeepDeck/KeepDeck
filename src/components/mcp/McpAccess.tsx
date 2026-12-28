import { useState } from "react";
import type { BrowserLogin } from "./useBrowserLogin";

export function AccountNotice({ login, scope, onLimit, onSignOut }: {
  login: BrowserLogin;
  scope: string;
  onLimit(): void;
  onSignOut(): void;
}) {
  const { pending, cancel, account, review, error } = login;
  const extra = account?.extra ?? [];
  if (pending) {
    return (
      <div className="library__hint mcp-access" role="status">
        Waiting for the service or browser…
        <button type="button" className="form__cancel" onClick={cancel}>Cancel</button>
      </div>
    );
  }
  return (
    <div className="library__hint">
      {login.signedIn || account?.expired ? (
        <div className="mcp-access">
          <span>
            {account?.expired ? "Sign-in expired." : account?.granted.length
              ? `Signed in · ${account.granted.length} permissions granted`
              : "Signed in · Access managed by provider"}
          </span>
          <button type="button" className="form__cancel" onClick={onSignOut}>Sign out</button>
        </div>
      ) : "Your browser will open when you choose Sign in."}
      <p>Agents with access to this server in {scope} use this account, even with separate connections.</p>
      {extra.length > 0 && !review && (
        <div role="status">
          The provider requested additional access · {extra.join(", ")}. The previous call will not be repeated.
          <button type="button" className="form__cancel" onClick={() => void login.run(false)}>Review access</button>
        </div>
      )}
      {review && (
        <div role="alert">
          {extra.length ? "Keep current permissions and request additional access?" :
            `Request all ${review.requested.length} permissions? The server lists no minimum.`}
          <div className="mcp-access">
            <button type="button" className="form__cancel" onClick={onLimit}>{extra.length ? "Show permissions" : "Limit access"}</button>
            <button type="button" className="form__cancel" onClick={cancel}>Cancel</button>
          </div>
        </div>
      )}
      {error && <span role="alert">{error}</span>}
    </div>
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
  if (login.signedIn && !login.review) {
    const granted = account?.granted ?? [];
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

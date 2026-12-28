import { MCP_SIGNED_OUT } from "../../domain/mcp";
import { useEffect, useRef, useState } from "react";
import { useRuntimePart } from "../../app/runtimeContext";
import type { McpLoginResult } from "../../ipc/generated/mcp/McpLoginResult";
import type { McpForm } from "./mcpForm";

export type Review = Extract<McpLoginResult, { kind: "review" }>;
// A focus refresh can change the account, and a later review can ask for
// different permissions. Keep the original intent until the request ends.
type ActiveReview = Review & { startedAsExtension: boolean; additional: boolean };
type Account = Extract<McpLoginResult, { kind: "account" }>;
const problems = {
  expired: "Sign in again to restore access.",
  unavailable: "Could not reach an OAuth service at this URL. Check the endpoint and try again.",
  invalid: "Check the server URL and permissions. Browser sign-in requires HTTPS or localhost.",
  browser: "Could not open your browser.",
  timeout: "Sign-in timed out. Try again.",
  registration: "This provider needs a registered KeepDeck client.",
  cancelled: "Sign-in cancelled.",
};

/** The library must guard permission edits and suspend saves during consent. */
export function useLoginRequest() {
  const [review, setReview] = useState<ActiveReview | null>(null);
  const [selection, select] = useState<string[] | null>(null);
  const [pending, setPending] = useState(false);
  return { review, setReview, selection, select, pending, setPending };
}

export type LoginRequest = ReturnType<typeof useLoginRequest>;

export function useBrowserLogin(form: McpForm, workspace: string | null, savedName: string | null,
  onField: (key: keyof McpForm, value: string) => void, request: LoginRequest) {
  const { login } = useRuntimePart("mcp");
  const url = form.url.trim();
  const enabled = form.transport === "http" && form.authentication === "browser";
  const [account, setAccount] = useState<Account | null>(null);
  const [catalog, setCatalog] = useState<Review | null>(null);
  const { review, setReview, selection, select, pending, setPending } = request;
  const [error, setError] = useState<string | null>(null);
  const current = useRef<string | null>(null);
  const staged = useRef<string | null>(null);

  useEffect(() => {
    setCatalog(null);
    setError(null);
    return () => {
      setReview(null);
      setPending(false);
      select(null);
      if (current.current) void login.cancel(current.current).catch(() => undefined);
      current.current = null;
    };
  }, [login, workspace, url, enabled, form.oauth, setReview, setPending, select]);

  // Sign-out keeps a replacement available for Undo. Once the draft and
  // saved credential agree, the replacement was either committed or abandoned.
  useEffect(() => {
    if (!staged.current || form.oauth !== form.originalOauth) return;
    if (staged.current !== form.oauth) void login.discard(staged.current).catch(() => undefined);
    staged.current = null;
  }, [login, form.oauth, form.originalOauth]);

  useEffect(() => () => {
    if (staged.current) void login.discard(staged.current).catch(() => undefined);
    staged.current = null;
  }, [login]);

  const signedOut = form.oauth === MCP_SIGNED_OUT;
  const id = enabled && !signedOut && form.oauthUrl === url ? form.oauth : "";
  const signingOut = enabled && signedOut && form.originalOauth !== MCP_SIGNED_OUT && form.oauthUrl === url;
  const signOut = () => onField("oauth", form.originalOauth ? MCP_SIGNED_OUT : "");
  const undoSignOut = () => {
    if (signingOut) onField("oauth", staged.current ?? form.originalOauth);
  };
  // A new all-scopes prompt can reveal an account change before window focus.
  const broadened = review?.startedAsExtension === true && !review.additional;
  useEffect(() => {
    let live = true;
    if (!id) {
      setAccount(null);
      return;
    }
    const refresh = async () => {
      try {
        const result = await login.status(workspace, url, id);
        if (!live) return;
        setAccount(result.kind === "account" ? result : { kind: "account", expired: true, id, granted: [], extra: [] });
      } catch {
        if (live) setError(problems.unavailable);
      }
    };
    void refresh();
    window.addEventListener("focus", refresh);
    return () => { live = false; window.removeEventListener("focus", refresh); };
  }, [login, workspace, url, id, broadened]);

  const endReview = () => {
    // Extra permissions belong to this request. A pre-login choice survives
    // cancellation so the next attempt can use the same permissions.
    if (review?.startedAsExtension) {
      select(null);
      setCatalog(null);
    }
    setReview(null);
  };

  const cancel = () => {
    endReview();
    setPending(false);
    const attempt = current.current;
    current.current = null;
    if (attempt) void login.cancel(attempt).catch(() => undefined);
  };

  const run = async (intent: "inspect" | "signIn" | "extend") => {
    if (current.current || !url) return;
    const inspect = intent === "inspect";
    const attempt = crypto.randomUUID();
    current.current = attempt;
    setError(null);
    setPending(true);
    try {
      const result = await login.run({
        attempt, workspace, savedName, url, previous: form.originalOauth || null,
        selection: inspect ? null : selection, inspect, confirmed: inspect ? null : review?.requested ?? null,
      });
      if (current.current !== attempt) {
        if (result.kind === "account") await login.discard(result.id);
        return;
      }
      if (result.kind === "review") {
        setCatalog(result);
        if (!inspect) {
          setReview({
            ...result,
            startedAsExtension: review?.startedAsExtension ?? (intent === "extend"),
            // Consent includes the granted and extra scopes in the required
            // set for extensions. An all-scopes prompt has no minimum.
            additional: result.required.length > 0,
          });
        }
      } else if (result.kind === "account") {
        if (staged.current) void login.discard(staged.current).catch(() => undefined);
        staged.current = result.id;
        setAccount(result);
        setReview(null);
        onField("oauth", result.id);
        onField("oauthUrl", url);
      } else {
        setError(problems[result.kind]);
        endReview();
      }
    } catch {
      if (current.current === attempt) {
        setError(problems.unavailable);
        endReview();
      }
    } finally {
      if (current.current === attempt) {
        current.current = null;
        setPending(false);
      }
    }
  };

  const signedIn = Boolean(id && !account?.expired);
  return {
    enabled, pending, signingOut, signOut, undoSignOut, account: id && account?.id === id ? account : null, error,
    cancel, run, review, catalog, selection, signedIn, viewingGrants: signedIn && !review && !selection,
    select(scopes: string[] | null) {
      select(scopes);
      if (!review?.additional) setReview(null);
    },
    inspect: () => { if (!catalog && (!id || account?.expired)) void run("inspect"); },
  };
}

export type BrowserLogin = ReturnType<typeof useBrowserLogin>;

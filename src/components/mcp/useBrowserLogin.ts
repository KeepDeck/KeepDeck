import { MCP_SIGNED_OUT } from "../../domain/mcp";
import { useEffect, useRef, useState } from "react";
import { useRuntimePart } from "../../app/runtimeContext";
import type { McpLoginResult } from "../../ipc/generated/mcp/McpLoginResult";
import type { McpForm } from "./mcpForm";

export type Review = Extract<McpLoginResult, { kind: "review" }>;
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

export function useBrowserLogin(form: McpForm, workspace: string | null, savedName: string | null,
  onField: (key: keyof McpForm, value: string) => void) {
  const { login } = useRuntimePart("mcp");
  const url = form.url.trim();
  const enabled = form.transport === "http" && form.authentication === "browser";
  const [account, setAccount] = useState<Account | null>(null);
  const [catalog, setCatalog] = useState<Review | null>(null);
  const [review, setReview] = useState<Review | null>(null);
  const [selection, select] = useState<string[] | null>(null);
  const [pending, setPending] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const current = useRef<string | null>(null);
  const staged = useRef<string | null>(null);

  useEffect(() => {
    setCatalog(null);
    setReview(null);
    setPending(false);
    select(null);
    setError(null);
    return () => {
      if (current.current) void login.cancel(current.current).catch(() => undefined);
      current.current = null;
    };
  }, [login, workspace, url, enabled, form.oauth]);

  // Discard is a no-op for a credential already committed by the library.
  useEffect(() => () => {
    if (staged.current) void login.discard(staged.current).catch(() => undefined);
  }, [login]);

  const signedOut = form.oauth === MCP_SIGNED_OUT;
  const id = enabled && !signedOut && form.oauthUrl === url ? form.oauth : "";
  const signingOut = enabled && signedOut && form.originalOauth !== MCP_SIGNED_OUT && form.oauthUrl === url;
  const signOut = () => {
    onField("oauth", form.originalOauth ? MCP_SIGNED_OUT : "");
    if (staged.current) {
      void login.discard(staged.current).catch(() => undefined);
      staged.current = null;
    }
  };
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
  }, [login, workspace, url, id]);

  const cancel = () => {
    setReview(null);
    setPending(false);
    const attempt = current.current;
    current.current = null;
    if (attempt) void login.cancel(attempt).catch(() => undefined);
  };

  const run = async (inspect: boolean) => {
    if (current.current || !url) return;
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
        if (!inspect) setReview(result);
      } else if (result.kind === "account") {
        if (staged.current) void login.discard(staged.current).catch(() => undefined);
        staged.current = result.id;
        setAccount(result);
        setReview(null);
        onField("oauth", result.id);
        onField("oauthUrl", url);
      } else {
        setError(problems[result.kind]);
        setReview(null);
      }
    } catch {
      if (current.current === attempt) setError(problems.unavailable);
    } finally {
      if (current.current === attempt) {
        current.current = null;
        setPending(false);
      }
    }
  };

  const signedIn = Boolean(id && !account?.expired);
  return {
    enabled, pending, signingOut, signOut, account: id && account?.id === id ? account : null, error,
    cancel, run, review, catalog, selection, select, signedIn, viewingGrants: signedIn && !review,
    inspect: () => { if (!catalog && (!id || account?.expired)) void run(true); },
  };
}

export type BrowserLogin = ReturnType<typeof useBrowserLogin>;

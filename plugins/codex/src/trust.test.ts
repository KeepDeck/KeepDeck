import { describe, expect, it } from "vitest";
import protocol from "./protocol.json";
import sharedHooks from "../tests/hook-trust.json";
import { createHash } from "node:crypto";
import {
  cliArgs,
  codexHookTimeout,
  sessionFlagsStateKey,
  CODEX_HOOK_TIMEOUT_SECONDS,
  trustedHash,
} from "./trust";

/** codex's fingerprint, written out by hand as an oracle: sha256 over the
 * key-sorted compact JSON of the normalized hook. */
const fingerprint = (identity: unknown) =>
  `sha256:${createHash("sha256").update(JSON.stringify(identity)).digest("hex")}`;

const sessionStart = (command: string) => ({ event: "SessionStart", command });

describe("codex trust fingerprint (TS port of the host's Rust module)", () => {
  it("matches the native adapter's handler indices and normalized fingerprints", async () => {
    for (const { rule, index, key, hash } of sharedHooks) {
      expect(sessionFlagsStateKey(rule.event, index)).toBe(key);
      expect(await trustedHash(rule)).toBe(hash);
    }
  });

  it("defines one status handler for every mail channel and a normalized key for every handler", () => {
    expect(protocol.statusHooks.SessionStart).toBe("session_start");
    for (const { event } of protocol.mailChannels) expect(Object.keys(protocol.statusHooks)).toContain(event);
    for (const [event, key] of Object.entries(protocol.statusHooks)) {
      expect(key.split("_").map((part) => part[0].toUpperCase() + part.slice(1)).join("")).toBe(event);
    }
  });

  /** The worked example verified against codex-rs 0.142.5 (its own
   * hooks_list test suite reimplements the same chain) — if this hash ever
   * drifts, codex changed its fingerprint and the port must be re-checked.
   * The SAME pinned hex the Rust test used, so the port is provably
   * byte-identical. Its input is a bare path, which is what makes it
   * externally verifiable — and also why it can't stand alone; see below. */
  it("reproduces codex's OWN hook timeout, which the fingerprint depends on", async () => {
    // Not a number this deck picked. The fingerprint is taken over the
    // NORMALIZED hook, so a value that disagrees with codex's default
    // produces a hash codex rejects — and a rejected hook is refused in
    // silence, taking status and mail with it. The pinned hexes below are
    // what actually catch a drift; this states what they are pinning.
    //
    // It is also why codex gets no timeout of ours the way claude does: ten
    // minutes against the ~2s the reporter waits is margin enough that
    // naming our own number would only add a second place to get wrong.
    expect(CODEX_HOOK_TIMEOUT_SECONDS).toBe(600);
  });

  it("reproduces the verified codex fingerprint", async () => {
    expect(
      await trustedHash(
        sessionStart(
          "/Applications/KeepDeck.app/Contents/Resources/kd-codex-hook",
        ),
      ),
    ).toBe(
      "sha256:548f36baa64bfc51ad92bdb9e70bc95128c1710566ff6d35da5e8af8d7b51d26",
    );
  });

  /** The anchor above pins a shape the plugin NEVER emits: `index.ts` always
   * feeds `/bin/sh '<script>'`, whose quotes and spaces exercise escaping a
   * bare path doesn't reach. This hex is ours, not codex's — a change
   * detector over the real input, not a second external proof — so it
   * complements the anchor rather than replacing it. Recompute it only
   * alongside a deliberate, re-verified change to the identity encoding. */
  it("pins the fingerprint of the command shape the plugin actually emits", async () => {
    const emitted = sessionStart(
      "/bin/sh '/Applications/KeepDeck.app/Contents/Resources/kd-codex-hook.sh'",
    );
    expect(await trustedHash(emitted)).toBe(
      "sha256:65134d927bca71f55b9ef4d268d5e0f783cc09cc55ba4cdb6927293f639e48f8",
    );
  });

  /** Trust must never self-break: the state arg has to vouch for the exact
   * command the config arg defines — checked on the escaping-heavy shape the
   * plugin really emits. (The TOML escaping itself is pinned by "quoting
   * survives awkward paths" below.) */
  it("trusts exactly the command it defines", async () => {
    const emitted = sessionStart(
      `/bin/sh '/Apps/Keep Deck'\\''s Stuff/hook.sh'`,
    );
    const args = await cliArgs([emitted]);

    expect(args[3]).toContain(`trusted_hash = "${await trustedHash(emitted)}"`);
  });

  it("cli args define and trust in one invocation", async () => {
    const args = await cliArgs([sessionStart("/bin/sh '/x/kd-codex-hook.sh'")]);
    expect(args).toHaveLength(4);
    expect(args[0]).toBe("-c");
    expect(args[1]).toBe(
      'hooks.SessionStart=[{hooks=[{type="command",command="/bin/sh \'/x/kd-codex-hook.sh\'"}]}]',
    );
    expect(args[2]).toBe("-c");
    // The state key rides INSIDE the value as a quoted key — the -c
    // dotted-path splitter would mangle it on the left-hand side.
    expect(
      args[3].startsWith(
        `hooks.state={"${sessionFlagsStateKey("SessionStart")}" = {trusted_hash = "sha256:`,
      ),
    ).toBe(true);
  });

  /** Multi-event arming — the status reporter's shape. Every event gets its
   * own config arg, but trust rides in ONE combined state table: codex
   * takes the LAST `-c hooks.state=` wholesale, so a second table would
   * silently untrust the first (live-verified on 0.146.0). */
  it("arms several events with one combined trust table", async () => {
    const rules = [
      sessionStart("/bin/sh '/x/kd-session-hook.sh'"),
      {
        event: "UserPromptSubmit",
        command: "/bin/sh '/x/kd-status-hook.sh' codex",
      },
      { event: "Stop", command: "/bin/sh '/x/kd-status-hook.sh' codex" },
    ];
    const args = await cliArgs(rules);
    // 3 config args + 1 state arg, each preceded by -c.
    expect(args).toHaveLength(8);
    expect(args.filter((a) => a === "-c")).toHaveLength(4);
    expect(args[3]).toContain("hooks.UserPromptSubmit=");
    expect(args[5]).toContain("hooks.Stop=");
    const state = args[7];
    expect(args.filter((a) => a.startsWith("hooks.state="))).toHaveLength(1);
    // The state keys spell the event in snake_case — a codex quirk.
    expect(state).toContain(`"${sessionFlagsStateKey("UserPromptSubmit")}"`);
    expect(state).toContain("user_prompt_submit:0:0");
    for (const rule of rules) {
      expect(state).toContain(`trusted_hash = "${await trustedHash(rule)}"`);
    }
  });

  /** Two rules for one event — SessionStart's identity reporter and its mail
   * ask. A second `hooks.SessionStart` would replace the first, so both are
   * handlers of one group; codex keys and hashes each handler on its own
   * (live-verified on 0.163.0: the hash is the handler's alone, and
   * corrupting only the second drops only the second). */
  it("arms two handlers of one event in one group, each trusted on its own", async () => {
    const identity = sessionStart("/bin/sh '/x/kd-session-hook.sh' codex");
    const ask = {
      event: "SessionStart",
      command: "/bin/sh '/x/kd-status-hook.sh' codex --ask",
      additionalContextLimit: 0,
    };
    const args = await cliArgs([identity, ask]);
    expect(args).toEqual([
      "-c",
      `hooks.SessionStart=[{hooks=[{type="command",command="/bin/sh '/x/kd-session-hook.sh' codex"},` +
        `{type="command",command="/bin/sh '/x/kd-status-hook.sh' codex --ask",additionalContextLimit=0}]}]`,
      "-c",
      `hooks.state={"/<session-flags>/config.toml:session_start:0:0" = {trusted_hash = "${await trustedHash(identity)}"}, ` +
        `"/<session-flags>/config.toml:session_start:0:1" = {trusted_hash = "${await trustedHash(ask)}"}}`,
    ]);
    expect(sessionFlagsStateKey("SessionStart", 1)).toBe("/<session-flags>/config.toml:session_start:0:1");
  });

  it("quoting survives awkward paths", async () => {
    const args = await cliArgs([sessionStart(`/bin/sh '/tmp/a "b"/hook'`)]);
    expect(args[1]).toContain(`command="/bin/sh '/tmp/a \\"b\\"/hook'"`);
  });
});

describe("per-event normalization", () => {
  it("hashes Interrupt and SessionEnd at codex's one-second default", async () => {
    // Verified live on 0.163.0: hashed at 600, codex skips the hook in
    // silence; at its normalized 1 it runs.
    expect(codexHookTimeout("Interrupt")).toBe(1);
    expect(codexHookTimeout("SessionEnd")).toBe(1);
    expect(codexHookTimeout("Stop")).toBe(600);
    const command = "/bin/sh '/kd/kd-status-hook.sh' codex";
    expect(await trustedHash({ event: "Interrupt", command })).toBe(
      fingerprint({ event_name: "interrupt", hooks: [{ async: false, command, timeout: 1, type: "command" }] }),
    );
  });

  it("keeps a context limit only on events that can emit context", async () => {
    const command = "/bin/sh '/kd/kd-status-hook.sh' codex --ask";
    expect(await trustedHash({ event: "UserPromptSubmit", command, additionalContextLimit: 0 })).toBe(
      fingerprint({
        event_name: "user_prompt_submit",
        hooks: [{ additionalContextLimit: 0, async: false, command, timeout: 600, type: "command" }],
      }),
    );
    // codex drops the field on Stop before hashing — declaring it there
    // would trust a hook codex never sees.
    expect(await trustedHash({ event: "Stop", command, additionalContextLimit: 0 })).toBe(
      await trustedHash({ event: "Stop", command }),
    );
    const args = await cliArgs([
      { event: "UserPromptSubmit", command, additionalContextLimit: 0 },
      { event: "Stop", command, additionalContextLimit: 0 },
    ]);
    expect(args[1]).toContain(",additionalContextLimit=0}");
    expect(args[3]).not.toContain("additionalContextLimit");
  });
});

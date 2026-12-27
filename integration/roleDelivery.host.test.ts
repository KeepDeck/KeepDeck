// @vitest-environment happy-dom
import { isJsonRecord, type AgentStatus } from "@keepdeck/plugin-api";
import { afterEach, describe, expect, it } from "vitest";
import { callsOf, useHost } from "../src/testing/host/host";
import { startDeck, type Deck } from "../src/testing/host/deck";
import { shipped } from "../src/ipc/generated/roles/catalogExamples";
import { roleFormsOf } from "../src/presentation/roleInstructions";
import { rolesChange } from "../src/ipc/roles";
import { attributeClaudeEvent, CLAUDE_MAIL_CHANNELS, claudeRoleContext, normalizeClaudeStatus, renderClaudeMail } from "../plugins/claude/src/status";
import { attributeCodexEvent, CODEX_MAIL_CHANNELS, codexRoleContext, normalizeCodexStatus, renderCodexMail } from "../plugins/codex/src/status";
import { attributeKimiEvent, KIMI_MAIL_CHANNELS, kimiRoleContext, normalizeKimiStatus, renderKimiMail } from "../plugins/kimi/src/status";
import { answerText } from "../plugins/opencode-common/resources/keepdeck-plugin/mail-ask.js";
import { attributeOpencodeEvent, normalizeOpencodeStatus } from "../plugins/opencode-common/src/status";
import { MAIL_ASK_EVENT, MAIL_TOOL_ASK_EVENT, OPENCODE_MAIL_CHANNELS, opencodeRoleContext, renderOpencodeMail } from "../plugins/opencode-common/src/mail";

const opencode: AgentStatus = {
  normalize: normalizeOpencodeStatus, attribute: attributeOpencodeEvent,
  mail: { channels: OPENCODE_MAIL_CHANNELS, roleContext: opencodeRoleContext, render: renderOpencodeMail },
};
const claude: AgentStatus = {
  normalize: normalizeClaudeStatus, attribute: attributeClaudeEvent,
  mail: { channels: CLAUDE_MAIL_CHANNELS, roleContext: claudeRoleContext, render: renderClaudeMail },
};
const codex: AgentStatus = {
  normalize: normalizeCodexStatus, attribute: attributeCodexEvent,
  mail: { channels: CODEX_MAIL_CHANNELS, roleContext: codexRoleContext, render: renderCodexMail },
};
const kimi: AgentStatus = {
  normalize: normalizeKimiStatus, attribute: attributeKimiEvent,
  mail: { channels: KIMI_MAIL_CHANNELS, roleContext: kimiRoleContext, render: renderKimiMail },
};

// The PTY is the stub. An actual bridge POST goes through attribution,
// the live roles machine and the CLI renderer. Inspect the page's reply
// on the host tape before the stub discards the HTTP body.
describe("role delivery across the host bridge", () => {
  const host = useHost();
  let deck: Deck | undefined;
  afterEach(() => {
    deck?.dispose();
    deck = undefined;
  });

  async function launch(hookStatus: AgentStatus, roleCoverage?: "process") {
    const d = deck = await startDeck(host(), { hookStatus, roleCoverage });
    const { paneId, session } = await d.agentUp();
    let next = 0;
    async function ask(name: string, fields: Record<string, unknown> = {}) {
      const mark = host().tape.length;
      const reply = "reply" + (++next);
      await d.report(paneId, { type: "agent.status", payload: {
        reply, event: hookStatus === opencode
          ? { type: name, target: "root", session, ...fields }
          : { hook_event_name: name, session_id: session, ...fields },
      } });
      const result = callsOf(host(), "bridge_reply", mark).find((row) => isJsonRecord(row) && row.id === reply);
      if (!isJsonRecord(result) || typeof result.body !== "string") throw new Error("Missing hook answer");
      if (!result.body) return "";
      const wire = JSON.parse(result.body);
      return String(wire.hookSpecificOutput?.additionalContext ?? wire.message ?? answerText(wire));
    }
    return { ask, d, paneId };
  }

  for (const [name, dialect] of [["Claude", claude], ["Codex", codex], ["Kimi", kimi]] as const) {
    it(name + " receives one full role before the briefing and none on the following prompt", async () => {
      const { ask } = await launch(dialect);
      const { full, text } = roleFormsOf(shipped, "lead");
      const first = await ask("SessionStart", { source: "startup" });
      expect(first.startsWith(full)).toBe(true);
      expect(first.split(text)).toHaveLength(2);
      expect(first.split("<keepdeck_role>")).toHaveLength(2);
      expect(first.split("<keepdeck_team>")).toHaveLength(2);
      expect(await ask("UserPromptSubmit")).toBe("");
      if (dialect !== kimi) {
        expect(await ask("SessionStart", { source: "compact" })).toContain(full);
        expect(await ask("UserPromptSubmit")).toBe("");
      }
    });
  }

  it("restores a missing OpenCode system role once in the affected conversation", async () => {
    const { ask, d, paneId } = await launch(opencode, "process");
    const { full, text, reminder } = roleFormsOf(shipped, "lead");
    const first = await ask(MAIL_ASK_EVENT);
    expect(first).toContain("<keepdeck_team>");
    expect(first).not.toContain(text);
    expect(await ask(MAIL_TOOL_ASK_EVENT, { roleMissing: true })).toBe(full);
    expect(await ask(MAIL_TOOL_ASK_EVENT, { roleMissing: true })).toBe("");
    const restored = await ask(MAIL_ASK_EVENT, { compacted: Date.now(), roleMissing: true });
    expect(restored.startsWith(full)).toBe(true);
    expect(restored.split(text)).toHaveLength(2);
    expect(restored.split("<keepdeck_team>")).toHaveLength(2);
    expect(await ask(MAIL_TOOL_ASK_EVENT)).toBe("");

    await d.report(paneId, { type: "session.bound", payload: { sessionId: "next", source: "resume" } });
    await host().until("OpenCode switched to its new conversation", () => d.pane(paneId).session?.id === "next");
    expect(await ask(MAIL_TOOL_ASK_EVENT, { roleMissing: true })).not.toContain(text);
    const fresh = await ask(MAIL_ASK_EVENT, { session: "next", compacted: Date.now() });
    expect(fresh).toContain(reminder);
    expect(fresh).not.toContain(text);
  });

  it("uses the current core on compaction even if the launch installed an earlier charter", async () => {
    const { ask, d, paneId } = await launch(claude, "process");
    const first = await ask("SessionStart", { source: "startup" });
    expect(first).toContain("<keepdeck_team>");
    expect(first).not.toContain("<keepdeck_role>");
    expect(first).not.toContain(roleFormsOf(shipped, "lead").text);
    const before = d.session(paneId);
    expect(await rolesChange({
      kind: "edit", id: "lead", label: "Lead", summary: "runs the team",
      core: "Use the updated checklist.", details: "Only in a full role.", grants: null,
    })).toMatchObject({ kind: "done" });
    const { getRoleCatalog } = await import("../src/app/roleCatalogManager");
    await host().until("the new charter is visible", () => getRoleCatalog()?.roles.some((r) =>
      r.id === "lead" && r.charter[0] === "Use the updated checklist.") === true);
    expect(await ask("UserPromptSubmit")).toBe("");
    const restored = await ask("SessionStart", { source: "compact" });
    expect(restored).toContain("<keepdeck_role_reminder>");
    expect(restored).toContain("Use the updated checklist.");
    expect(restored).not.toContain("Only in a full role.");
    expect(await ask("PostToolBatch")).toBe("");
    expect(d.session(paneId)).toBe(before);
  });
});

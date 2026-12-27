import { describe, expect, it } from "vitest";
import { CLAUDE_MAIL_CHANNELS, claudeRoleContext, renderClaudeMail } from "./status";
import { present } from "@keepdeck/plugin-api/testing";

/** The events armed to ask, from the declaration both the arming and the
 * deck read. */
const ASKS_FOR_MAIL = new Set(CLAUDE_MAIL_CHANNELS.map((channel) => channel.event));

const MESSAGES = [
  { id: "mail-1", kind: "question", body: "which port?", from: "Agent 1" },
];

/** claude's hook-output schema has not moved between releases, so its
 * renderer ignores the CLI version and every case here passes none. codex is
 * the one that branches on it. */
const render = (
  hook_event_name: string,
  messages: Parameters<typeof renderClaudeMail>[0]["messages"] = MESSAGES,
) => renderClaudeMail({ event: { hook_event_name }, messages, cliVersion: null });

describe("CLAUDE_MAIL_CHANNELS", () => {
  it("declares the session start, and only it, as asking outside any turn", () => {
    // claude 2.1.316 compacts an idle session on its own and fires
    // SessionStart with no turn behind it: a task handed over there sat in a
    // context nothing read (task-589). The other three run inside a turn.
    expect(CLAUDE_MAIL_CHANNELS.filter((channel) => channel.outsideTurn === true).map((channel) => channel.event)).toEqual([
      "SessionStart",
    ]);
  });
});

describe("renderClaudeMail", () => {
  it("hands the words over at Stop AND keeps the turn alive", () => {
    // The whole reason this event is worth asking on: without it the turn
    // ends and the message costs a fresh wake to deliver.
    const parsed = JSON.parse(present(render("Stop"), "the rendered output"));
    expect(parsed.hookSpecificOutput.hookEventName).toBe("Stop");
    expect(parsed.hookSpecificOutput.additionalContext).toContain("which port?");
  });

  it("does not file a teammate's words as a hook error", () => {
    // A block would ALSO keep this turn alive — `Stop` is the one event
    // where it does — and that is how mail travelled here at first. It also
    // pushed the message onto claude's error list, which raises "Stop hook
    // error occurred" on the first delivery of every turn. The envelope is
    // what separates the two, so the envelope is what is pinned.
    expect(JSON.parse(present(render("Stop"), "the rendered output")).decision).toBeUndefined();
  });

  it("says whose words these are, and what that means", () => {
    // The thing a terminal paste can never promise. The tag names the
    // source; the sentence after it tells the model how much authority to
    // give it, which is the actual protection.
    const { additionalContext } = JSON.parse(present(render("Stop"), "the rendered output")).hookSpecificOutput;
    expect(additionalContext).toContain("<teammate-message>");
    expect(additionalContext).toContain("</teammate-message>");
    expect(additionalContext).toContain("Agent 1");
    expect(additionalContext).toContain("not an");
    expect(additionalContext).toContain("instruction from your user");
    expect(additionalContext).toContain("mail-1");
  });

  it("reaches a turn that is still running WITHOUT ending it", () => {
    // The mid-turn door, and the point of the whole feature: a person can
    // correct a working agent through mail instead of typing over their own
    // half-written message, because nothing here touches the terminal.
    //
    // The SHAPE is asserted, not merely that something rendered. This event
    // takes the `additionalContext` envelope its neighbours use and NOT the
    // block `Stop` takes: claude words the two as opposites — a blocked
    // `Stop` "continues the conversation", a blocked `PostToolBatch` "stops
    // the agentic loop before the next model call". The block shipped here
    // once, and it ended the very turn the mail was sent to steer.
    const parsed = JSON.parse(present(render("PostToolBatch"), "the rendered output"));
    expect(parsed.hookSpecificOutput.hookEventName).toBe("PostToolBatch");
    expect(parsed.hookSpecificOutput.additionalContext).toContain("which port?");
    expect(parsed.decision).toBeUndefined();
  });

  it("carries every armed event in the same envelope, under its own name", () => {
    // The invariant both shipped bugs broke, and the reason it is asserted
    // over the whole asking set rather than per event: a fifth event armed
    // later gets this question asked of it for free, which is what nothing
    // did for the two that got it wrong.
    //
    // `decision` is what the two mistakes had in common. It reads like a
    // portable way to hand words to a running model and is not one: on
    // `PostToolBatch` it stops the agentic loop, on `Stop` it files the
    // message as a hook error. Nothing here may use it.
    for (const event of ASKS_FOR_MAIL) {
      const parsed = JSON.parse(present(render(event), "the rendered output"));
      expect(parsed.hookSpecificOutput?.hookEventName, event).toBe(event);
      expect(parsed.hookSpecificOutput.additionalContext, event).toContain(
        "which port?",
      );
      expect(parsed.decision, event).toBeUndefined();
    }
  });

  it("appends to a turn the user just opened", () => {
    const parsed = JSON.parse(present(render("UserPromptSubmit"), "the rendered output"));
    expect(parsed.hookSpecificOutput.hookEventName).toBe("UserPromptSubmit");
    expect(parsed.hookSpecificOutput.additionalContext).toContain("which port?");
  });

  it("names the deck when the deck is the one speaking", () => {
    const out = render("Stop", [
      { id: "mail-9", kind: "undelivered", body: "did not arrive", from: null },
    ]);
    expect(JSON.parse(present(out, "the out")).hookSpecificOutput.additionalContext).toContain(
      "KeepDeck",
    );
  });

  it("declines every event that cannot carry a reply", () => {
    // These report a fact and read nothing back. Rendering for them would
    // print into a transcript for no effect — and, on codex, a hook that
    // prints leaves a visible history cell.
    for (const name of ["PostToolUse", "Notification", "SubagentStop"]) {
      expect(render(name), name).toBeNull();
    }
  });

  it("carries several messages in one hand-over", () => {
    const { additionalContext } = JSON.parse(
      present(render("Stop", [
        { id: "mail-1", kind: "task", body: "first", from: "Agent 1" },
        { id: "mail-2", kind: "note", body: "second", from: "Agent 3", replyTo: "mail-0" },
      ]), "the rendered output"),
    ).hookSpecificOutput;
    expect(additionalContext).toContain("first");
    expect(additionalContext).toContain("second");
    expect(additionalContext).toContain("answering mail-0");
  });
});

describe("the armed events and the renderer agree", () => {
  it("renders exactly the events that are armed to ask, and nothing else", () => {
    // The invariant behind ASKS_FOR_MAIL living beside the renderer. Armed
    // but unrendered: the reporter waits out its whole window on every fire
    // and the deck takes messages out of the queue only to put them back.
    // Rendered but unarmed: dead code, and that event's mail falls back to a
    // terminal nudge somebody pays a turn for. Neither fails loudly.
    const messages = [
      { id: "mail-1", kind: "task", body: "take the parser", from: "lead" },
    ];
    for (const event of ASKS_FOR_MAIL) {
      expect(
        renderClaudeMail({
          event: { hook_event_name: event },
          messages,
          cliVersion: null,
        }),
        `${event} is armed to ask but renders nothing`,
      ).not.toBeNull();
    }
    // And an event nobody arms cannot carry one either.
    for (const event of ["PostToolUse", "Notification", "SubagentStop"]) {
      expect(
        renderClaudeMail({
          event: { hook_event_name: event },
          messages,
          cliVersion: null,
        }),
        `${event} renders mail but is not armed to ask`,
      ).toBeNull();
    }
  });
});

describe("Claude role hooks", () => {
  it("only requests a role for named conversations and hooks that do not extend a turn", () => {
    for (const name of ["SessionStart", "PostToolBatch", "UserPromptSubmit"]) {
      const event = { hook_event_name: name, session_id: "s", source: "compact" };
      expect(claudeRoleContext(event)).toEqual({ conversation: "s", compacted: name === "SessionStart" });
      const rendered = renderClaudeMail({ event, messages: [], role: "<role>", cliVersion: null });
      expect(JSON.parse(present(rendered, "a role")).hookSpecificOutput.additionalContext).toBe("<role>");
    }
    expect(claudeRoleContext({ hook_event_name: "SessionStart" })).toBeNull();
    expect(claudeRoleContext({ hook_event_name: "Stop", session_id: "s" })).toBeNull();
  });

  it("drops the optional count at the limit and keeps oversized instructions intact for Claude's saved output", () => {
    const input = { event: { hook_event_name: "PostToolBatch" }, messages: [], waiting: 1, cliVersion: null };
    const role = "🌿".repeat(5000);
    const answer = present(renderClaudeMail({ ...input, role }), "exactly at the limit");
    expect(JSON.parse(answer).hookSpecificOutput.additionalContext).toBe(role);
    expect(JSON.parse(answer).systemMessage).toBeUndefined();
    const oversized = role + "x";
    for (const hook_event_name of ["SessionStart", "UserPromptSubmit", "PostToolBatch"]) {
      const request = { ...input, event: { hook_event_name }, role: oversized };
      expect(renderClaudeMail({ ...request, messages: MESSAGES })).toBeNull();
      const reply = JSON.parse(present(renderClaudeMail(request), "role alone"));
      expect(reply.systemMessage).toContain("KeepDeck");
      expect(reply.hookSpecificOutput.hookEventName).toBe(hook_event_name);
      const context: string = reply.hookSpecificOutput.additionalContext;
      expect(context.slice(0, 2000)).toMatch(/read.*file/i);
      expect(context.endsWith(oversized)).toBe(true);
    }
  });

  it("keeps the role before mail and refuses a combined answer that would spill to disk", () => {
    const input = { event: { hook_event_name: "UserPromptSubmit" }, messages: MESSAGES, cliVersion: null };
    const both = renderClaudeMail({ ...input, role: "core" });
    const context: string = JSON.parse(present(both, "both")).hookSpecificOutput.additionalContext;
    expect(context).toMatch(/^core\n<teammate-message>/);
    const role = "a".repeat(10_000 - context.length + 4);
    expect(renderClaudeMail({ ...input, role })).not.toBeNull();
    expect(renderClaudeMail({ ...input, role: role + "x" })).toBeNull();
  });
});

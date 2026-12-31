// FIRST, before anything that reaches the mocked IPC — see testSupport.
import { PERSON, paneTerminals, resetCoreCommandTestState, setup, workspace } from "./testSupport";
import { beforeEach, describe, expect, it } from "vitest";
import type { CommandSource } from "../../domain/commands";
import { intentOutcomeText } from "../../presentation/lifecycleWords";
import { workspaceArchivedMessage } from "./targets";

beforeEach(() => {
  resetCoreCommandTestState();
});

describe("agent.focus / agent.close / pane.write", () => {
  const twoPanes = () =>
    workspace({
      panes: [
        { id: "p1", agentType: "claude" },
        { id: "p2", agentType: "codex", name: "reviewer" },
      ],
    });

  /** The agent in p1, calling from its pane. */
  const FROM_AGENT: CommandSource = { kind: "external", client: "mcp", pane: { id: "p1", workspaceId: "ws-1", label: "Claude" } };
  /** An outside call from a pane no workspace on the deck holds — closed
   * since it called. */
  const FROM_NO_PANE: CommandSource = { kind: "external", client: "mcp", pane: { id: "p9", workspaceId: "ws-1", label: "Claude" } };
  /** The two commands that bring the pane they address in front of the
   * person: a focus, and a write asked to hand the pane the keyboard. */
  const bringingForward: [string, Record<string, unknown>][] = [
    ["agent.focus", { agent: "reviewer" }],
    ["pane.write", { agent: "p2", text: "dictated", mode: "type", focusInput: true }],
  ];

  it.each(bringingForward)("%s from the person, through a plugin — the voice — shows the pane, as a tray chip does", async (id, args) => {
    const { registry, showPane, revealPane } = setup([twoPanes()]);
    paneTerminals.sessions.set("p2", 2);

    const result = await registry.execute(id, args, PERSON);

    expect(result).toEqual({ ok: true, value: { workspaceId: "ws-1", paneId: "p2" } });
    expect(showPane).toHaveBeenCalledExactlyOnceWith("ws-1", "p2");
    expect(revealPane).not.toHaveBeenCalled();
  });

  it.each(bringingForward)("%s from an agent's pane reveals the pane, as it always has", async (id, args) => {
    const { registry, showPane, revealPane } = setup([twoPanes()]);
    paneTerminals.sessions.set("p2", 2);

    const result = await registry.execute(id, args, FROM_AGENT);

    expect(result).toEqual({ ok: true, value: { workspaceId: "ws-1", paneId: "p2" } });
    expect(revealPane).toHaveBeenCalledExactlyOnceWith("ws-1", "p2");
    expect(showPane).not.toHaveBeenCalled();
  });

  it.each(bringingForward)("%s from a pane the deck no longer holds reveals the pane: no person asked", async (id, args) => {
    const { registry, showPane, revealPane } = setup([twoPanes()]);
    paneTerminals.sessions.set("p2", 2);

    const result = await registry.execute(id, args, FROM_NO_PANE);

    expect(result).toEqual({ ok: true, value: { workspaceId: "ws-1", paneId: "p2" } });
    expect(revealPane).toHaveBeenCalledExactlyOnceWith("ws-1", "p2");
    expect(showPane).not.toHaveBeenCalled();
  });

  it.each([
    ["the person", PERSON],
    ["an agent's pane", FROM_AGENT],
  ] as const)("pane.write not asked to hand over the keyboard brings nothing forward, called from %s", async (_who, source) => {
    const { registry, showPane, revealPane } = setup([twoPanes()]);
    paneTerminals.sessions.set("p2", 2);

    for (const focusInput of [undefined, false]) {
      const result = await registry.execute("pane.write", { agent: "p2", text: "hi", focusInput }, source);
      expect(result.ok).toBe(true);
    }

    expect(showPane).not.toHaveBeenCalled();
    expect(revealPane).not.toHaveBeenCalled();
  });

  it.each(["agent.close", "agent.stop", "agent.restart", "agent.suspend", "agent.resume", "pane.write"])(
    "%s acts on no pane but the one whose id it is given, with one selected and with only one there",
    async (id) => {
      const only = workspace({ panes: [{ id: "p1", agentType: "claude", name: "reviewer" }] });
      for (const [ws, select] of [[twoPanes(), "p2"], [only, undefined]] as const) {
        const { registry, deck, ...doors } = setup([ws]);
        deck.viewOf.mockReturnValue({ select });
        for (const pane of ws.panes) paneTerminals.sessions.set(pane.id, 1);
        // Missing, blank, and by the title the pane wears.
        for (const agent of [undefined, "", " ", "reviewer", "Claude 1"]) {
          const result = await registry.execute(id, { ...(id === "pane.write" && { text: "hi" }), ...(agent !== undefined && { agent }) }, PERSON);
          expect(result, String(agent)).toMatchObject({ ok: false, error: { message: expect.stringMatching(/agent/) } });
        }
        for (const door of [doors.requestCloseAgent, doors.stopAgent, doors.restartAgent, doors.suspendAgent, doors.resumeAgent]) expect(door).not.toHaveBeenCalled();
        expect(paneTerminals.sent).toEqual([]);
      }
    },
  );

  it("refuses a blank agent instead of focusing whatever was selected", async () => {
    const { registry, showPane, revealPane } = setup([twoPanes()]);

    const blank = await registry.execute("agent.focus", { agent: "" }, PERSON);

    expect(blank.ok).toBe(false);
    if (!blank.ok) expect(blank.error.message).toBe('argument "agent" must not be blank');
    expect(showPane).not.toHaveBeenCalled();
    expect(revealPane).not.toHaveBeenCalled();
  });

  it("close opens the confirm dialog with the header's label", async () => {
    const { registry, requestCloseAgent } = setup([twoPanes()]);
    const result = await registry.execute("agent.close", { agent: "p1" }, PERSON);
    expect(result.ok).toBe(true);
    expect(requestCloseAgent).toHaveBeenCalledWith("ws-1", "p1", "Claude 1");
  });

  it("stops only the addressed pane and returns its refusal if the operation lost the race", async () => {
    const ws = twoPanes();
    const { registry, stopAgent, suspendAgent, requestCloseAgent } = setup([ws]);
    const result = await registry.execute("agent.stop", { agent: "p2" }, PERSON);
    expect(result).toEqual({ ok: true, value: { workspaceId: "ws-1", paneId: "p2" } });
    expect(stopAgent).toHaveBeenCalledExactlyOnceWith(expect.objectContaining({ id: ws.id, instance: ws.instance }), "p2");
    expect(suspendAgent).not.toHaveBeenCalled();
    expect(requestCloseAgent).not.toHaveBeenCalled();
    stopAgent.mockResolvedValueOnce({ kind: "refused", refusal: { kind: "cannotStop" } });
    expect(await registry.execute("agent.stop", { agent: "p2" }, PERSON)).toMatchObject({
      ok: false, error: { message: expect.stringContaining("cannot be stopped") },
    });
  });

  it("defaults agent.restart to resume and never retries a refusal as fresh", async () => {
    const { registry, restartAgent } = setup([twoPanes()]);
    restartAgent.mockResolvedValueOnce({ kind: "refused", refusal: { kind: "agentUnavailable" } });
    expect(await registry.execute("agent.restart", { agent: "p2" }, FROM_AGENT)).toMatchObject({
      ok: false, error: { message: expect.stringContaining("cannot resume") },
    });
    expect(restartAgent).toHaveBeenCalledExactlyOnceWith("ws-1", "p2", "resume");
    expect(await registry.execute("agent.restart", { agent: "p2", mode: "fresh" }, FROM_AGENT)).toEqual({
      ok: true, value: { workspaceId: "ws-1", paneId: "p2" },
    });
    expect(restartAgent).toHaveBeenLastCalledWith("ws-1", "p2", "fresh");
  });

  it.each(["", "new", "resum"])("rejects restart mode %j before acting", async (mode) => {
    const { registry, restartAgent } = setup([twoPanes()]);
    expect((await registry.execute("agent.restart", { agent: "p2", mode }, FROM_AGENT)).ok).toBe(false);
    expect(restartAgent).not.toHaveBeenCalled();
  });

  it("suspends the addressed pane without the confirm dialog", async () => {
    const { registry, suspendAgent, requestCloseAgent } = setup([twoPanes()]);
    const result = await registry.execute("agent.suspend", { agent: "p2" }, PERSON);
    expect(result).toEqual({
      ok: true,
      value: { workspaceId: "ws-1", paneId: "p2" },
    });
    expect(suspendAgent).toHaveBeenCalledWith("ws-1", "p2");
    // Nothing is destroyed, so it does not borrow the close flow's gate.
    expect(requestCloseAgent).not.toHaveBeenCalled();
  });

  it("reports the flow's own reason for refusing, not a second guess at it", async () => {
    const { registry, suspendAgent } = setup([
      workspace({
        panes: [
          {
            id: "p1",
            agentType: "claude",
            location: { kind: "remote", endpoint: "ws://vps:4500" },
          },
        ],
      }),
    ]);
    suspendAgent.mockResolvedValueOnce({ kind: "blocked", why: "remote" });

    const result = await registry.execute("agent.suspend", { agent: "p1" }, PERSON);

    expect(result.ok).toBe(false);
    // The caller hears why: a remote pane's session lives on the server, so
    // stopping the local client would not park it.
    if (!result.ok) expect(result.error.message).toContain("remote server");
  });

  it("resumes a stopped pane, and refuses one that is already running", async () => {
    const { registry, resumeAgent } = setup([
      workspace({
        panes: [
          { id: "p1", agentType: "claude", idle: { reason: "parked" } },
          { id: "p2", agentType: "codex", name: "live" },
        ],
      }),
    ]);

    resumeAgent.mockResolvedValueOnce({ kind: "resuming" });
    const ok = await registry.execute("agent.resume", { agent: "p1" }, PERSON);
    expect(ok).toEqual({ ok: true, value: { workspaceId: "ws-1", paneId: "p1" } });
    expect(resumeAgent).toHaveBeenCalledWith("ws-1", "p1");

    // Without this inverse an automation that suspends an agent strands it.
    // And the flow's own answer decides — reporting success for a resume that
    // did nothing is what the sibling command was fixed for.
    resumeAgent.mockResolvedValueOnce({ kind: "refused", refusal: { kind: "alreadyUp" } });
    const already = await registry.execute("agent.resume", { agent: "p2" }, PERSON);
    expect(already.ok).toBe(false);
    if (!already.ok) expect(already.error.message).toContain("already running");

    // The machine's own refusal reaches the caller in its words too.
    const refusal = { kind: "refused", refusal: { kind: "barrierUp" } } as const;
    resumeAgent.mockResolvedValueOnce(refusal);
    const barred = await registry.execute("agent.resume", { agent: "p1" }, PERSON);
    if (!barred.ok) expect(barred.error.message).toBe(`Claude 1 — ${intentOutcomeText(refusal)}`);
    expect(barred.ok).toBe(false);
  });

  it("refuses to touch an agent in an archived workspace named by the caller", async () => {
    const { registry, resumeAgent } = setup([
      workspace({}),
      workspace({
        id: "ws-2",
        name: "old",
        cwd: "/old",
        archived: { at: "2026-11-16T00:00:00.000Z", phase: "archived" },
        panes: [{ id: "p9", agentType: "claude", idle: { reason: "suspended", at: "2026-11-16T00:00:00.000Z" } }],
      }),
    ]);
    for (const id of ["agent.resume", "agent.stop", "agent.restart", "agent.suspend", "agent.close", "agent.focus"]) {
      const result = await registry.execute(id, { workspace: "old", agent: "p9" }, PERSON);
      expect(result, id).toEqual({ ok: false, error: { code: "failed", message: workspaceArchivedMessage({ name: "old" }) } });
    }
    expect(resumeAgent).not.toHaveBeenCalled();
  });

  /** What `pane.write` sent to p2's terminal (session 2), the pane live. */
  const sentToP2 = () => paneTerminals.sent.filter(({ session }) => session === 2).map(({ input }) => input);

  it("pastes text into the addressed pane's terminal as the deck's; submit asks Enter after it", async () => {
    const { registry } = setup([twoPanes()]);
    paneTerminals.sessions.set("p2", 2);
    const result = await registry.execute(
      "pane.write",
      { agent: "p2", text: "hello", submit: true },
      PERSON,
    );
    expect(result.ok).toBe(true);
    // Enter rides outside the paste — the terminal writes it on its own, as
    // a "\r" inside the pasted payload would be content, not a submit.
    expect(sentToP2()).toEqual([{ kind: "paste", text: "hello", submit: true, by: "deck" }]);
  });

  it("sends whitespace-only text through untouched", async () => {
    // The counterpart to the blank refusals above, and why blankness cannot be
    // one rule at the registry: `text` is CONTENT, so a lone space is exactly
    // what the caller meant and must arrive as sent — indentation in a heredoc,
    // a space to dismiss a prompt. Trimming it or refusing it as blank would
    // silently edit what an agent wrote.
    const { registry } = setup([twoPanes()]);
    paneTerminals.sessions.set("p2", 2);
    const result = await registry.execute(
      "pane.write",
      { agent: "p2", text: "  " },
      PERSON,
    );
    expect(result.ok).toBe(true);
    expect(sentToP2()).toEqual([{ kind: "paste", text: "  ", submit: false, by: "deck" }]);
  });

  it("mode:'type' sends the text as typed — no paste, so no collapse", async () => {
    const { registry } = setup([twoPanes()]);
    paneTerminals.sessions.set("p2", 2);
    const result = await registry.execute(
      "pane.write",
      { agent: "p2", text: "line one\r\nline two\rthird", mode: "type", submit: true },
      PERSON,
    );
    expect(result.ok).toBe(true);
    // No bracketed paste, so agents don't fold it into a [Pasted …]
    // placeholder. The text goes as given: its line ends are the terminal's
    // to make LF, as a raw CR would submit.
    expect(sentToP2()).toEqual([{ kind: "text", text: "line one\r\nline two\rthird", submit: true, by: "deck" }]);
  });

  it("explicit mode:'paste' is the paste", async () => {
    const { registry } = setup([twoPanes()]);
    paneTerminals.sessions.set("p2", 2);
    const result = await registry.execute(
      "pane.write",
      { agent: "p2", text: "hello", mode: "paste" },
      PERSON,
    );
    expect(result.ok).toBe(true);
    expect(sentToP2()).toEqual([{ kind: "paste", text: "hello", submit: false, by: "deck" }]);
  });

  it("rejects an unknown mode value instead of silently falling back to paste", async () => {
    const { registry } = setup([twoPanes()]);
    // No live pane needed: mode validation is the first statement in run(), so
    // a bad value throws before any pane is resolved.
    const bad = await registry.execute(
      "pane.write",
      { agent: "p2", text: "hello", mode: "raw" },
      PERSON,
    );
    expect(bad.ok).toBe(false);
    if (!bad.ok) expect(bad.error.message).toContain("unknown pane.write mode");
  });

  it("write without a live session fails", async () => {
    const { registry } = setup([twoPanes()]);
    const dead = await registry.execute(
      "pane.write",
      { agent: "p2", text: "hello" },
      PERSON,
    );
    expect(dead.ok).toBe(false);
    if (!dead.ok) expect(dead.error.message).toBe("the pane has no live session");
  });

  it("fails when the pane's session has no terminal to take it, bringing nothing forward", async () => {
    const { registry, showPane, revealPane } = setup([twoPanes()]);
    paneTerminals.sessions.set("p2", 2);
    paneTerminals.took = "noTerminal";
    const result = await registry.execute(
      "pane.write",
      { workspace: "ws-1", agent: "p2", text: "hello", focusInput: true },
      PERSON,
    );
    expect(result.ok).toBe(false);
    if (!result.ok) expect(result.error.message).toBe("the pane has no live session");
    expect(showPane).not.toHaveBeenCalled();
    expect(revealPane).not.toHaveBeenCalled();
  });
});

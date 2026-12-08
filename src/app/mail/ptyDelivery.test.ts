import { beforeEach, describe, expect, it, vi } from "vitest";
import type { Input } from "../../ipc/generated/terminal/Input";
import type { Took } from "../../ipc/generated/terminal/Took";

// The pane's session, as the registry knows it, and its terminal's door:
// what the nudge reads and where it goes.
const pane = vi.hoisted(() => ({
  sessions: new Map<string, number>(),
  sent: [] as { session: number; input: Input }[],
  took: "taken" as Took,
}));
vi.mock("../ptyManager", () => ({ livePaneSession: (paneId: string) => pane.sessions.get(paneId) ?? null }));
vi.mock("../../ipc/terminal", () => ({
  inputTerminal: (session: number, input: Input) => {
    pane.sent.push({ session, input });
    return Promise.resolve(pane.took);
  },
}));

import { wakePaneForMail } from "./ptyDelivery";

beforeEach(() => {
  pane.sessions.clear();
  pane.sent.splice(0);
  pane.took = "taken";
});

describe("wakePaneForMail", () => {
  it("sends the nudge to the pane's terminal as the deck's paste, submitted", () => {
    // The terminal frames it: the paste, then Enter as its own write — a CR
    // inside a bracketed paste is content, and the line would sit unsent.
    pane.sessions.set("pane-2", 7);
    expect(wakePaneForMail("pane-2")).toBe(true);
    expect(pane.sent).toEqual([{ session: 7, input: { kind: "paste", text: expect.any(String), submit: true, by: "deck" } }]);
  });

  it("says whose line it is, and carries no message", () => {
    // It exists to make a pane take a turn; the words then arrive through
    // the agent's own channel, labelled. Anything typed at a terminal
    // otherwise reads as the person speaking.
    pane.sessions.set("pane-2", 7);
    wakePaneForMail("pane-2");
    const line = pane.sent[0].input.kind === "paste" ? pane.sent[0].input.text : "";
    expect(line).toContain("[keepdeck]");
    expect(line).toContain("not from your user");
    expect(line).toContain("mail.inbox");
  });

  it("reports a pane with no live session as a retry, sending nothing", () => {
    expect(wakePaneForMail("pane-nobody")).toBe(false);
    expect(pane.sent).toEqual([]);
  });
});

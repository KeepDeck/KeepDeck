import { describe, expect, it } from "vitest";
import {
  EMPTY_COMPOSER,
  beginSendAs,
  composerSendable,
  finishSend,
  labelDraftAfter,
  labelSendableAs,
  typeDraft,
} from "./composer";
import { present } from "@keepdeck/plugin-api/testing";

describe("composer", () => {
  it("a send takes the draft as typed, and an accepted send clears only that text", () => {
    const typed = typeDraft(EMPTY_COMPOSER, "first");
    const begun = present(beginSendAs(typed, true), "the begun send");
    expect(begun.body).toBe("first");
    expect(begun.state.sending).toBe("first");
    expect(finishSend(begun.state, true)).toEqual(EMPTY_COMPOSER);
  });

  it("text typed while a send is out is kept — accepted or refused", () => {
    const begun = present(beginSendAs(typeDraft(EMPTY_COMPOSER, "first"), true), "the begun send");
    const typedMeanwhile = typeDraft(begun.state, "first and more");
    expect(finishSend(typedMeanwhile, true)).toEqual({ draft: "first and more", sending: null });
    expect(finishSend(typedMeanwhile, false)).toEqual({ draft: "first and more", sending: null });
    expect(finishSend(begun.state, false)).toEqual({ draft: "first", sending: null });
  });

  it("the label field clears only what it sent, only when it landed", () => {
    expect(labelDraftAfter("ui", "ui", true)).toBe("");
    expect(labelDraftAfter("ui", "ui", false)).toBe("ui");
    expect(labelDraftAfter("ui-kit", "ui", true)).toBe("ui-kit");
  });

  it("sends a draft the board measured as sendable, and a label it would keep as a word", () => {
    const typed = typeDraft(EMPTY_COMPOSER, "first");
    const measured = { kept: 5, cap: 4000, problem: null };
    expect(composerSendable(typed, measured)).toBe(true);
    expect(composerSendable(typed, null)).toBe(false);
    expect(beginSendAs(typed, false)).toBeNull();
    const sent = present(beginSendAs(typed, true), "a send begun");
    expect(sent.body).toBe("first");
    expect(composerSendable(sent.state, measured)).toBe(false);
    expect(labelSendableAs({ kept: "copy-edit", problem: null })).toBe(true);
    expect(labelSendableAs({ kept: "", problem: null })).toBe(false);
    expect(labelSendableAs(null)).toBe(false);
  });
});

import { describe, expect, it } from "vitest";
import {
  EMPTY_COMPOSER,
  beginSend,
  beginSendAs,
  composerCanSend,
  composerSendable,
  finishSend,
  labelDraftAfter,
  labelSendable,
  labelSendableAs,
  typeDraft,
} from "./composer";
import { present } from "@keepdeck/plugin-api/testing";

describe("composer", () => {
  it("a send takes the draft as typed, and an accepted send clears only that text", () => {
    const typed = typeDraft(EMPTY_COMPOSER, "first");
    expect(composerCanSend(typed)).toBe(true);
    const begun = present(beginSend(typed), "the begun send");
    expect(begun.body).toBe("first");
    expect(composerCanSend(begun.state)).toBe(false);
    expect(beginSend(begun.state)).toBeNull();
    expect(finishSend(begun.state, true)).toEqual(EMPTY_COMPOSER);
  });

  it("text typed while a send is out is kept — accepted or refused", () => {
    const begun = present(beginSend(typeDraft(EMPTY_COMPOSER, "first")), "the begun send");
    const typedMeanwhile = typeDraft(begun.state, "first and more");
    expect(finishSend(typedMeanwhile, true)).toEqual({ draft: "first and more", sending: null });
    expect(finishSend(typedMeanwhile, false)).toEqual({ draft: "first and more", sending: null });
    expect(finishSend(begun.state, false)).toEqual({ draft: "first", sending: null });
    expect(beginSend(EMPTY_COMPOSER)).toBeNull();
  });

  it("the label field sends a word, and clears only what it sent, only when it landed", () => {
    expect(labelSendable("ui")).toBe(true);
    expect(labelSendable("")).toBe(false);
    expect(labelSendable(" -- ")).toBe(false);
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

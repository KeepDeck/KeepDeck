import { describe, expect, it } from "vitest";
import { artifactsNamedIn } from "./artifactsNamed";

const PUBLISHED = ["auth-flow", "auth-flow-2", "limits", "kd-tasks"].map((id) => ({ id }));
const named = (text: string) => artifactsNamedIn(text, PUBLISHED).map(({ id }) => id);

describe("the artifacts a text names", () => {
  it.each([
    ["an id with a dash", "see auth-flow for it", ["auth-flow"]],
    ["at the end of a sentence", "It is in auth-flow.", ["auth-flow"]],
    ["in brackets and in backquotes", "(auth-flow), `kd-tasks`", ["auth-flow", "kd-tasks"]],
    ["the longer id alone, where one is the start of the other", "see auth-flow-2", ["auth-flow-2"]],
    ["none inside a longer word", "auth-flow_old, my-auth-flow and auth-flow-", []],
    ["up to a letter of another alphabet", "в auth-flowе", ["auth-flow"]],
    ["none for a one-word id bare", "the limits of a team", []],
    ["a one-word id in backquotes", "read `limits`, then start", ["limits"]],
    ["none for a one-word id among others in backquotes", "`limits off`", []],
    ["none for one not published", "see auth-plan", []],
    ["none in an address", "http://localhost:4000/a/auth-flow", []],
    ["each once, in the text's order", "kd-tasks, auth-flow, kd-tasks", ["kd-tasks", "auth-flow"]],
    ["none in no text", "", []],
  ])("%s", (_name, text, ids) => expect(named(text)).toEqual(ids));
});

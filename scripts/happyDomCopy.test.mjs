// @vitest-environment happy-dom
import { expect, it } from "vitest";
import { Window } from "happy-dom";

/** The stack of a call into `call`, made by happy-dom's own code. */
const stackIn = (/** @type {(inside: () => void) => void} */ call) => {
  let stack = "";
  call(() => {
    stack = new Error().stack ?? "";
  });
  return stack;
};

// Without the hook every test still passes, only slower: this one says so.
it("gives a test its DOM, and the package itself, from the one-file copy", () => {
  const ofTheTest = stackIn((inside) => {
    const target = new EventTarget();
    target.addEventListener("x", inside);
    target.dispatchEvent(new Event("x"));
  });
  const ofThePackage = stackIn((inside) => {
    const own = new Window();
    own.document.addEventListener("x", inside);
    own.document.dispatchEvent(new own.Event("x"));
  });
  expect(ofTheTest).toContain("/.cache/happy-dom-");
  expect(ofThePackage).toContain("/.cache/happy-dom-");
});

it("keeps the names of the classes it had to rename", () => {
  const { URL, Event, HTMLElement, Document } = new Window();
  expect([URL, Event, HTMLElement, Document].map((made) => made.name)).toEqual(["URL", "Event", "HTMLElement", "Document"]);
});

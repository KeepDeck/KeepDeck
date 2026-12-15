import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import ts from "typescript";
import { expect, it } from "vitest";
import { STAGE_SHELL } from "./DeckStage.testSupport";

/** The `className` an element is written with, when it is a plain string. */
function classNameOf(element: ts.JsxOpeningElement): string | null {
  for (const attribute of element.attributes.properties) {
    if (ts.isJsxAttribute(attribute) && attribute.name.getText() === "className") {
      return attribute.initializer && ts.isStringLiteral(attribute.initializer)
        ? attribute.initializer.text
        : attribute.initializer?.getText() ?? null;
    }
  }
  return null;
}

it("mounts the stage in the boxes App.tsx puts DeckStage in", () => {
  const file = fileURLToPath(new URL("../App.tsx", import.meta.url));
  const source = ts.createSourceFile(file, readFileSync(file, "utf8"), ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX);
  // The compiler's own tree, not a pattern over the text: the boxes are the
  // elements DeckStage sits in, however the markup between them is laid out.
  const stages: ts.Node[] = [];
  const visit = (node: ts.Node): void => {
    if ((ts.isJsxSelfClosingElement(node) || ts.isJsxOpeningElement(node)) && node.tagName.getText() === "DeckStage") {
      stages.push(node);
    }
    ts.forEachChild(node, visit);
  };
  visit(source);
  expect(stages).toHaveLength(1);
  const shell: (string | null)[] = [];
  for (let node = stages[0].parent; node !== undefined; node = node.parent) {
    if (ts.isJsxElement(node) && node.openingElement !== stages[0]) shell.unshift(classNameOf(node.openingElement));
  }
  expect(shell).toEqual([...STAGE_SHELL]);
});

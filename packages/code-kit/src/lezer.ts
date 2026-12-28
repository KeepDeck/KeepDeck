import { TreeFragment, type Parser, type Tree } from "@lezer/common";
import { highlightTree, tagHighlighter, tags as t } from "@lezer/highlight";
import { parser as javascript } from "@lezer/javascript";
import { parser as rust } from "@lezer/rust";
import { MAX_HIGHLIGHT_CHARS } from "./limits";
import { RangeBuilder, type PackedLines } from "./packed";

// One Dark Pro. The most specific Lezer tag wins within each category.
const comment = "#7F848E";
const palette = tagHighlighter([
  { tag: t.comment, class: comment },
  { tag: [t.keyword, t.modifier, t.function(t.punctuation)], class: "#C678DD" },
  { tag: [t.string, t.character, t.attributeValue], class: "#98C379" },
  { tag: [t.number, t.bool, t.null, t.attributeName], class: "#D19A66" },
  { tag: [t.typeName, t.className, t.namespace, t.constant(t.variableName)], class: "#E5C07B" },
  { tag: [t.function(t.variableName), t.function(t.propertyName), t.macroName], class: "#61AFEF" },
  { tag: [t.variableName, t.propertyName, t.tagName, t.regexp], class: "#E06C75" },
  { tag: [t.escape, t.definitionOperator], class: "#56B6C2" },
  { tag: [t.punctuation, t.operator], class: "#ABB2BF" },
]);

interface Snapshot {
  text: string;
  tree: Tree;
}

/** Our input has no edit log. Prove the unchanged prefix and suffix against
 * the exact text that produced this tree. Replace everything between them,
 * including any partially changed lines, as a single edit. Line boundaries
 * also keep CRLF and surrogate pairs intact. */
function fragments({ text: before, tree }: Snapshot, text: string): readonly TreeFragment[] {
  let from = 0;
  const limit = Math.min(before.length, text.length);
  for (let i = 0; i < limit && before[i] === text[i]; i++) {
    if (text[i] === "\n") from = i + 1;
  }
  let suffix = 0;
  for (let i = 1; i <= limit - from; i++) {
    if (before[before.length - i] !== text[text.length - i]) break;
    if (text[text.length - i] === "\n") suffix = i - 1;
  }
  if (!from && !suffix) return [];
  return TreeFragment.applyChanges(TreeFragment.addTree(tree), [{
    fromA: from, fromB: from, toA: before.length - suffix, toB: text.length - suffix,
  }]);
}

/** One successful snapshot per grammar in this worker, independent of the
 * transferable output. The parser checks context at each fragment boundary. */
function highlighter(parser: Parser) {
  let previous: Snapshot | null = null;
  return (text: string): PackedLines | null => {
    if (text.length > MAX_HIGHLIGHT_CHARS) return null;
    try {
      const tree = parser.parse(text, previous ? fragments(previous, text) : []);
      const builder = new RangeBuilder(text);
      highlightTree(tree, palette, (from, to, classes) => {
        // A nested style follows the one inherited from its parent.
        const color = classes.slice(classes.lastIndexOf(" ") + 1);
        builder.add(from, to, color === comment ? { color, italic: true } : { color });
      });
      const packed = builder.finish();
      previous = { text, tree };
      return packed;
    } catch (error) {
      // WebKit can exhaust its stack while parsing or walking deeply nested
      // syntax. Leave the source plain and let the next file start fresh.
      previous = null;
      if (error instanceof RangeError) return null;
      throw error;
    }
  };
}

const typescript = highlighter(javascript.configure({ dialect: "ts" }));
const tsx = highlighter(javascript.configure({ dialect: "ts jsx" }));
const rustCode = highlighter(rust);

export function lezerFor(lang: string) {
  switch (lang) {
    case "typescript":
    case "ts":
    case "cts":
    case "mts":
      return typescript;
    case "tsx":
      return tsx;
    case "rust":
    case "rs":
      return rustCode;
    default:
      return null;
  }
}

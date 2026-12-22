/**
 * References in a Markdown text: words the surface knows how to find (a
 * task's key) and draws with a component of its own. This is the step
 * between the parsed text and its elements that puts them there.
 */

/** A reference found in a text: its place, `from` up to `to`. */
export interface FoundRef {
  key: string;
  from: number;
  to: number;
}

/** The element a reference becomes, for `components` to draw. */
export const REF_ELEMENT = "kd-ref";

/** Text that is shown as it was written, or goes somewhere already. */
const LEFT_ALONE: readonly (string | undefined)[] = ["a", "code", "pre"];

/** What this step reads of the parsed text's tree. */
interface TreeNode {
  type: string;
  tagName?: string;
  value?: string;
  properties?: Record<string, string>;
  children?: TreeNode[];
}

/** The rehype step: every text of the tree cut at the references `keysIn`
 * finds in it. */
export function cutRefs(keysIn: (text: string) => FoundRef[]) {
  const cut = (node: TreeNode): void => {
    node.children = node.children?.flatMap((child) => {
      if (child.type === "text") return pieces(child, keysIn);
      if (!LEFT_ALONE.includes(child.tagName)) cut(child);
      return [child];
    });
  };
  return cut;
}

function pieces(text: TreeNode, keysIn: (text: string) => FoundRef[]): TreeNode[] {
  const value = text.value ?? "";
  const found = keysIn(value);
  if (found.length === 0) return [text];
  const cut: TreeNode[] = [];
  let at = 0;
  for (const { key, from, to } of found) {
    if (from > at) cut.push({ type: "text", value: value.slice(at, from) });
    cut.push({ type: "element", tagName: REF_ELEMENT, properties: { refKey: key }, children: [] });
    at = to;
  }
  if (at < value.length) cut.push({ type: "text", value: value.slice(at) });
  return cut;
}

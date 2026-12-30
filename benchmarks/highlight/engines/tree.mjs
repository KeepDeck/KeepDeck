// Walk Prism and Highlight.js trees iteratively so deeply nested input
// does not add a recursion limit in the benchmark itself.
export function flatten(root, add, text) {
  const stack = [[root, null]]
  let pos = 0
  while (stack.length) {
    const [node, style] = stack.pop()
    if (typeof node === 'string') {
      if (!text.startsWith(node, pos)) throw Error('token text mismatch')
      add(pos, pos + node.length, style)
      pos += node.length
    } else if (Array.isArray(node)) {
      for (let i = node.length - 1; i >= 0; i--) stack.push([node[i], style])
    } else {
      stack.push([node.content ?? node.children, node.type ?? node.scope ?? style])
    }
  }
  if (pos !== text.length) throw Error('incomplete token tree')
}

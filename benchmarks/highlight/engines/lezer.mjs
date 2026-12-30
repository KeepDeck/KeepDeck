import { parser as js } from '@lezer/javascript'
import { parser as rust } from '@lezer/rust'
import { parser as json } from '@lezer/json'
import { parser as md, parseCode } from '@lezer/markdown'
import { TreeFragment } from '@lezer/common'
import { highlightTree, classHighlighter } from '@lezer/highlight'

export function create(lang) {
  const typescript = js.configure({ dialect: 'ts' })
  const tsx = js.configure({ dialect: 'ts jsx' })
  const markdown = md.configure(parseCode({ codeParser: info => ({ ts: typescript, json, rust })[info] ?? null }))
  const parser = { typescript, tsx, rust, json, markdown }[lang]
  let fragments = []
  return {
    parse(text, at) {
      const reuse = at === undefined ? [] : TreeFragment.applyChanges(fragments,
        [{ fromA: at, toA: at + 1, fromB: at, toB: at + 1 }])
      const tree = parser.parse(text, reuse)
      fragments = TreeFragment.addTree(tree)
      return tree
    },
    emit(tree, add) { highlightTree(tree, classHighlighter, add) },
    errors(tree, text) {
      const lines = []
      tree.iterate({ enter(node) {
        if (node.type.isError) lines.push(text.slice(0, node.from).split('\n').length)
      } })
      return lines
    },
  }
}

import hljs from 'highlight.js/lib/core'
import typescript from 'highlight.js/lib/languages/typescript'
import rust from 'highlight.js/lib/languages/rust'
import json from 'highlight.js/lib/languages/json'
import markdown from 'highlight.js/lib/languages/markdown'
import { flatten } from './tree.mjs'

export function create(lang) {
  for (const [name, grammar] of Object.entries({ typescript, rust, json, markdown })) {
    hljs.registerLanguage(name, grammar)
  }
  return {
    parse(text) {
      const result = hljs.highlight(text, { language: lang === 'tsx' ? 'typescript' : lang })
      if (result.errorRaised) throw result.errorRaised
      return result._emitter.rootNode
    },
    emit: flatten,
  }
}

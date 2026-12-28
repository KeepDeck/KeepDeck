import Prism from 'prismjs'
import 'prismjs/components/prism-typescript'
import 'prismjs/components/prism-jsx'
import 'prismjs/components/prism-tsx'
import 'prismjs/components/prism-rust'
import 'prismjs/components/prism-json'
import 'prismjs/components/prism-markdown'
import { flatten } from './tree.mjs'

export function create(lang) {
  return { parse: text => Prism.tokenize(text, Prism.languages[lang]), emit: flatten }
}

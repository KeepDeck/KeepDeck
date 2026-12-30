import { createHighlighterCore } from '@shikijs/core'
import typescript from '@shikijs/langs/typescript'
import tsx from '@shikijs/langs/tsx'
import rust from '@shikijs/langs/rust'
import json from '@shikijs/langs/json'
import markdown from '@shikijs/langs/markdown'
import theme from '@shikijs/themes/one-dark-pro'

export async function create(lang, regex) {
  const highlighter = await createHighlighterCore({
    langs: [typescript, tsx, rust, json, markdown], themes: [theme], engine: regex(),
  })
  return {
    parse: text => highlighter.codeToTokens(text, { lang, theme: theme.name, tokenizeTimeLimit: 0 }).tokens,
    emit(lines, add, text) {
      let start = 0
      for (const line of lines) {
        for (const token of line) {
          if (!text.startsWith(token.content, start)) throw Error('Shiki text mismatch at ' + start)
          const end = start + token.content.length
          add(start, end, token.color + ':' + token.fontStyle)
          start = end
        }
        if (text[start] === '\r') start++
        if (text[start] === '\n') start++
      }
      if (start !== text.length) throw Error('incomplete Shiki output')
    },
  }
}

import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'

export const revision = '1b260f05029fb7004aff01717aceb4831d6221c6'
const source = path => execFileSync('git', ['show', revision + ':' + path], { encoding: 'utf8' })
const tsx = source('packages/ui-kit/src/VirtualList.tsx')
const rust = source('crates/tasks/impl/src/domain/create.rs')
const typescript = Array.from({ length: 3000 }, (_, i) =>
  'export const item' + String(i).padStart(5, '0') + ' = (x: number) => x + 12345;').join('\n')
const mixed = ['# Пример 🧭', '', '```ts', '/* first', 'second */', 'const value = "π"', '```',
  '', '```json', '{"x":true}', '```', '', '```rust', 'let x = 1;', '```'].join('\r\n')
const cases = [
  ['ts', 'typescript', typescript, 'item01500', 'export'],
  ['tsx', 'tsx', tsx, 'spacerIsList', 'One list of keyed'],
  ['rust', 'rust', rust],
  ['jsx', 'tsx', 'const C = () => <div>{/* 🧭 */}<b>текст</b></div>\r\n', 'текст', '🧭'],
  ['unfinished', 'typescript', 'const x = "🧭";\r\n/* start\r\nstill inside', 'inside', 'still'],
  ['mixed', 'markdown', mixed, 'value', 'const'],
  ['flat', 'json', '[' + '0,'.repeat(3999) + '0]', null, '0'],
  ...[500, 1000, 2000].map(n =>
    ['json' + n, 'json', '['.repeat(n) + '0' + ',0]'.repeat(n), null, '0']),
]
export const corpus = cases.map(([name, lang, text, marker, sample]) => {
  const pos = marker ? text.indexOf(marker) : text.indexOf('0', Math.floor(text.length / 2))
  const at = pos >= 0 ? pos : text.indexOf('a', Math.floor(text.length / 2))
  const probe = sample ? text.indexOf(sample) : at
  if (at < 0 || probe < 0) throw Error('missing fixture marker: ' + name)
  const edited = text.slice(0, at) + (text[at] === '0' ? '1' : 'z') + text.slice(at + 1)
  return { name, lang, text, edited, at, probe, sha256: createHash('sha256').update(text).digest('hex') }
})

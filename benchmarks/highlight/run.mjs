import { mkdirSync, writeFileSync, readFileSync } from 'node:fs'
import { execFileSync } from 'node:child_process'
import { cpus, release } from 'node:os'
import { buildSync } from 'esbuild'
import { corpus, revision } from './corpus.mjs'
import { webkit } from './webkit.mjs'

const [runtime, filter = '', fixture = '', count = '5'] = process.argv.slice(2)
if (!['native', 'node', 'webkit'].includes(runtime)) throw Error('use node run.mjs native|node|webkit [engine] [fixture] [runs]')
const runs = Number(count)
if (!Number.isInteger(runs) || runs < 1) throw Error('invalid run count')
const engines = runtime === 'native' ? ['tree-sitter'] : ['lezer', 'prism', 'hljs', 'onig', 'javascript']
const selected = engines.filter(e => !filter || e === filter)
const inputs = corpus.filter(c => !fixture || fixture === c.name)
if (!selected.length || !inputs.length) throw Error('no matching engine or fixture')
mkdirSync('out/home', { recursive: true })
const version = cmd => execFileSync(cmd, ['--version'], {encoding:'utf8'}).trim()
const meta = { revision, runtime, runs, cpu: cpus()[0].model, os: release(), node: process.version,
  dependencies: JSON.parse(readFileSync('package.json')).dependencies,
  rustc: runtime === 'native' ? version('rustc') : undefined }
const records = []
function median(data) {
  const values = data.map(r => r.total).sort((a, b) => a - b)
  const half = Math.floor(values.length / 2)
  return values.length % 2 ? values[half] : (values[half - 1] + values[half]) / 2
}
function bundle(engine) {
  const shiki = ['onig', 'javascript'].includes(engine)
  const entry = `
    import { measure } from './measure.mjs'
    import { create } from './engines/${shiki ? 'shiki' : engine}.mjs'
    ${shiki ? "import { regex } from './engines/" + engine + ".mjs'" : ''}
    globalThis.bench = (input, deliver) => measure(lang => create(lang${shiki ? ', regex' : ''}), input, deliver)
  `
  return buildSync({ stdin: { contents: entry, resolveDir: process.cwd() },
    define: { 'process.env.NODE_ENV': '"production"' }, bundle: true, write: false,
    format: 'iife', platform: 'browser', target: 'safari17', minify: true }).outputFiles[0]
}
console.log('engine case cold warm edit peakRSS(MiB) probe errors')
for (const engine of selected) {
  const code = runtime === 'native' ? null : bundle(engine)
  if (runtime === 'node') writeFileSync('out/' + engine + '.cjs', code.contents)
  for (const item of inputs) {
    const { name, sha256, lang, text, at, probe } = item
    const input = { ...item, engine, runs }
    const row = { engine, name, sha256, lang, length: text.length, at, probe, bundleBytes: code?.contents.length }
    try {
      if (runtime === 'native' && lang === 'markdown') {
        row.unsupported = 'no Markdown grammar'
        console.log(engine, name, row.unsupported)
      } else {
        const options = { input: JSON.stringify(input), timeout: 60000, encoding: 'utf8' }
        const data = runtime === 'webkit' ? webkit(input, code.text)
          : JSON.parse(runtime === 'native'
            ? execFileSync('native/target/release/highlight-bench', [], options)
            : execFileSync(process.execPath, ['child.mjs'], options))
        if (data.error) throw Error(data.error)
        row.result = data
        console.log(engine, name, ...[(data.load ?? 0) + data.init + data.first.total,
          median(data.warm), median(data.edits), data.rss].map(n => n?.toFixed(2) ?? '-'),
          data.first.probe, data.errors ?? '')
      }
    } catch (e) {
      row.error = e.message.slice(0, 500)
      console.error(engine, name, row.error)
      process.exitCode = 1
    }
    records.push(row)
    writeFileSync(['out/' + runtime, filter, fixture].filter(Boolean).join('-') + '.json',
      JSON.stringify({ meta, records }, null, 2) + '\n')
  }
}

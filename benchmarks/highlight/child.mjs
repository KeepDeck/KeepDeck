import { readFileSync } from 'node:fs'
const input = JSON.parse(readFileSync(0, 'utf8'))
const start = performance.now()
await import('./out/' + input.engine + '.cjs')
const load = performance.now() - start
const result = await globalThis.bench(input)
console.log(JSON.stringify({ ...result, load, rss: process.resourceUsage().maxRSS / 1024 }))

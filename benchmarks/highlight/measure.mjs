// A full partition, including unstyled gaps. Style IDs are local to the result.
function pack(engine, parsed, text, probe) {
  const values = []
  const styles = new Map()
  let offset = 0
  let sample = null
  const add = (from, to, style) => {
    if (!Number.isInteger(from) || !Number.isInteger(to) || from < offset || from > to || to > text.length)
      throw Error('bad interval ' + [from, to, offset])
    if (from > offset) values.push(offset, from, 0)
    if (style && !styles.has(style)) styles.set(style, styles.size + 1)
    if (to > from) values.push(from, to, styles.get(style) ?? 0)
    if (from <= probe && probe < to) sample = style ?? null
    offset = to
  }
  engine.emit(parsed, add, text)
  add(text.length, text.length, null)
  return { ranges: Uint32Array.from(values), probe: sample }
}

export async function measure(create, input, deliver) {
  const { text, edited, at, lang, probe, runs } = input
  const start = performance.now()
  const engine = await create(lang)
  const init = performance.now() - start
  let errors
  async function once(value, change, first) {
    let stage = 'parse'
    try {
      const begin = performance.now()
      const parsed = engine.parse(value, change)
      const middle = performance.now()
      stage = 'pack'
      const packed = pack(engine, parsed, value, probe)
      const end = performance.now()
      stage = 'validate'
      const { ranges } = packed
      const row = { parse: middle - begin, pack: end - middle, total: end - begin,
        bytes: ranges.byteLength, probe: packed.probe }
      // Outside timed work. A UTF-16 boundary must not split a surrogate pair.
      for (let i = 0; i < ranges.length; i += 3) {
        const low = value.charCodeAt(ranges[i])
        if (low >= 0xdc00 && low <= 0xdfff) throw Error('split surrogate at ' + ranges[i])
      }
      if (first) errors = engine.errors?.(parsed, value)
      stage = 'deliver'
      if (deliver) Object.assign(row, await deliver(ranges, value === edited))
      return row
    } catch (error) {
      const phase = first ? 'cold' : change === undefined ? 'warm' : 'edit'
      throw Error(phase + '/' + stage + ' ' + error)
    }
  }
  const first = await once(text, undefined, true)
  const warm = [], edits = []
  for (let i = 0; i < runs; i++) warm.push(await once(text))
  for (let i = 0; i < runs; i++) edits.push(await once(i % 2 ? text : edited, at))
  return { init, first, warm, edits, errors }
}

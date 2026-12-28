import { execFileSync } from 'node:child_process'

// These functions are serialized into the isolated WebView and worker.
function runWorker() {
  self.onmessage = async ({ data: input }) => {
    try {
      const result = await self.bench(input, (ranges, changed) => new Promise(resolve => {
        const sent = performance.now()
        self.onmessage = () => {
          const roundTrip = performance.now() - sent
          self.onmessage = ({ data: dom }) => resolve({ dom, roundTrip })
        }
        self.postMessage({ ranges, changed }, [ranges.buffer])
      }))
      self.postMessage({ result })
    } catch (error) {
      self.postMessage({ error: String(error) })
    }
  }
  self.postMessage({ ready: true })
}

function page(source, input) {
  return new Promise(resolve => {
    const url = URL.createObjectURL(new Blob([source], { type: 'text/javascript' }))
    const pre = document.createElement('pre')
    document.body.append(pre)
    const begin = performance.now()
    const worker = new Worker(url)
    let load
    function finish(data) {
      worker.terminate()
      URL.revokeObjectURL(url)
      resolve(JSON.stringify(data))
    }
    worker.onerror = e => finish({ error: e.message || 'worker error at ' + e.lineno })
    worker.onmessage = ({ data }) => {
      if (data.ready) {
        load = performance.now() - begin
        worker.postMessage(input)
      } else if (data.error) finish(data)
      else if (data.result) finish({ ...data.result, load, ua: navigator.userAgent })
      else {
        try {
          worker.postMessage(null)
          const start = performance.now()
          const { ranges, changed } = data
          const text = changed ? input.edited : input.text
          let stop = 0
          for (let n = 0; n < 40 && stop < text.length; n++) {
            const lf = text.indexOf('\n', stop)
            stop = lf === -1 ? text.length : lf + 1
          }
          const fragment = document.createDocumentFragment()
          for (let i = 0; i < ranges.length && ranges[i] < stop; i += 3) {
            const span = document.createElement('span')
            span.style.color = ['black', 'navy', 'green', 'purple'][ranges[i+2] % 4]
            span.textContent = text.slice(ranges[i], Math.min(stop, ranges[i+1]))
            fragment.append(span)
          }
          pre.replaceChildren(fragment)
          void pre.offsetHeight
          const dom = performance.now() - start
          if (pre.textContent !== text.slice(0, stop)) throw Error('DOM text mismatch')
          worker.postMessage(dom)
        } catch (error) { finish({ error: String(error) }) }
      }
    }
  })
}

export function webkit(input, bundle) {
  const script = 'self.Prism={manual:true,disableWorkerMessageHandler:true};\n' + bundle + '\n(' + runWorker + ')()'
  const body = 'return await (' + page + ')(' + JSON.stringify(script) + ',' + JSON.stringify(input) + ')'
  return JSON.parse(execFileSync('./out/webkit', [], {
    input: body, encoding: 'utf8', timeout: 60000,
    env: { ...process.env, HOME: process.cwd() + '/out/home' },
  }))
}

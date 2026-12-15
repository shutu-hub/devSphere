const targets = await (await fetch('http://127.0.0.1:9223/json')).json()
const page = targets.find((t) => t.type === 'page')
if (!page) throw new Error('no page')

const ws = new WebSocket(page.webSocketDebuggerUrl)
await new Promise((resolve, reject) => {
  ws.onopen = resolve
  ws.onerror = reject
})

let nextId = 1
function call(method, params) {
  const id = nextId++
  return new Promise((resolve, reject) => {
    const onmsg = (ev) => {
      const msg = JSON.parse(ev.data)
      if (msg.id === id) {
        ws.removeEventListener('message', onmsg)
        if (msg.error) reject(new Error(JSON.stringify(msg.error)))
        else resolve(msg.result)
      }
    }
    ws.addEventListener('message', onmsg)
    ws.send(JSON.stringify({ id, method, params }))
  })
}

await call('Runtime.enable', {})
const bridge = await call('Runtime.evaluate', {
  expression: 'typeof window.devSphere',
  returnByValue: true
})
const info = await call('Runtime.evaluate', {
  expression: 'window.devSphere.getRuntimeInfo().then((r) => JSON.stringify(r))',
  awaitPromise: true,
  returnByValue: true
})
const body = await call('Runtime.evaluate', {
  expression: 'document.body.innerText.slice(0, 500)',
  returnByValue: true
})
const minimize = await call('Runtime.evaluate', {
  expression: "window.devSphere.window.minimize().then(() => 'minimize-ok')",
  awaitPromise: true,
  returnByValue: true
})
const toggle = await call('Runtime.evaluate', {
  expression: "window.devSphere.window.toggleMaximize().then(() => 'toggle-ok')",
  awaitPromise: true,
  returnByValue: true
})

console.log('url', page.url)
console.log('bridge', bridge.result.value)
console.log('runtime', info.result.value)
console.log('body', body.result.value)
console.log('minimize', minimize.result.value)
console.log('toggle', toggle.result.value)
ws.close()

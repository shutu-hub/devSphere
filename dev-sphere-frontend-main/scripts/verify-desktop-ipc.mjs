const targets = await (await fetch('http://127.0.0.1:9223/json')).json()
const page = targets.find((t) => t.type === 'page')
if (!page) throw new Error('Electron page target not found')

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

const minimize = await call('Runtime.evaluate', {
  expression: "window.devSphere.window.minimize().then(() => 'minimize-ok')",
  awaitPromise: true,
  returnByValue: true
})
console.log('minimize:', minimize.result.value)

await new Promise((r) => setTimeout(r, 500))

const toggle = await call('Runtime.evaluate', {
  expression: "window.devSphere.window.toggleMaximize().then(() => 'toggle-ok')",
  awaitPromise: true,
  returnByValue: true
})
console.log('toggleMaximize:', toggle.result.value)

ws.close()

/**
 * Launch a second Electron instance against the already-running desktop renderer.
 * Use after `npm run dev:desktop` so two accounts can log in with separate deviceIds.
 *
 * Flow for dual-account acceptance:
 * 1) Instance A (default): login 阿波, search 阿飞, apply friend
 * 2) Instance B (this script): login 阿飞, open 通知, agree
 * 3) Both refresh chat list → private room appears
 */
import { spawn } from 'node:child_process'
import { createRequire } from 'node:module'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { existsSync, mkdirSync } from 'node:fs'

const require = createRequire(import.meta.url)
const root = join(dirname(fileURLToPath(import.meta.url)), '..')
const userData = join(root, '.user-data-b')
const mainEntry = join(root, 'out', 'main', 'index.js')
const rendererUrl = (process.env.ELECTRON_RENDERER_URL || 'http://localhost:5175').replace(
  /\/$/,
  ''
)

if (!existsSync(mainEntry)) {
  console.error('Missing out/main/index.js. Start `npm run dev:desktop` first.')
  process.exit(1)
}

async function waitForRenderer(url, attempts = 30) {
  for (let i = 0; i < attempts; i += 1) {
    try {
      const res = await fetch(`${url}/desktop.html`, { method: 'GET' })
      if (res.ok || res.status === 304) return
    } catch {
      // retry
    }
    await new Promise((r) => setTimeout(r, 500))
  }
  throw new Error(
    `Renderer not reachable at ${url}/desktop.html. Keep \`npm run dev:desktop\` running.`
  )
}

mkdirSync(userData, { recursive: true })

try {
  await waitForRenderer(rendererUrl)
} catch (error) {
  console.error(error instanceof Error ? error.message : String(error))
  process.exit(1)
}

const electronPath = require('electron')
const child = spawn(electronPath, [mainEntry], {
  cwd: root,
  env: {
    ...process.env,
    DEVSPHERE_USER_DATA: userData,
    DEVSPHERE_ALLOW_MULTI: '1',
    ELECTRON_RENDERER_URL: rendererUrl
  },
  stdio: 'inherit',
  windowsHide: false
})

child.on('exit', (code) => process.exit(code ?? 0))

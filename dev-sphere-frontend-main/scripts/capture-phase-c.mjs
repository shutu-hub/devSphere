import { chromium } from 'playwright-core'
import { mkdir } from 'node:fs/promises'
import { resolve } from 'node:path'

const outDir = resolve('../output/ui-review/phase-c-20261129')
await mkdir(outDir, { recursive: true })

const executablePath =
  process.env.BROWSER_BIN ||
  'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe'

const browser = await chromium.launch({ headless: true, executablePath })
const context = await browser.newContext({
  viewport: { width: 1920, height: 1080 },
  deviceScaleFactor: 2,
  locale: 'zh-CN',
  timezoneId: 'Asia/Shanghai',
  colorScheme: 'light',
  reducedMotion: 'reduce'
})
const page = await context.newPage()
await page.goto('http://127.0.0.1:4175/desktop.html#/login', { waitUntil: 'networkidle' })

await page.getByPlaceholder('请输入用户名').fill('zhou')
await page.locator('input[type="password"]').fill('pass')
await page.getByPlaceholder('请输入图中字符').fill('1234')
await page.getByRole('button', { name: '登录' }).click()
await page.waitForFunction(() => location.hash.includes('/chat'))

const shots = [
  ['02-discover.png', '#/discover'],
  ['03-profile.png', '#/people/10002'],
  ['04-host.png', '#/people/10002/host'],
  ['05-experience.png', '#/experiences/exp-weekend-photo']
]

for (const [file, hash] of shots) {
  await page.goto(`http://127.0.0.1:4175/desktop.html${hash}`, { waitUntil: 'networkidle' })
  await page.waitForTimeout(1000)
  const stuck = await page.locator('.app-state[data-mode="loading"]').count()
  if (stuck) await page.waitForTimeout(1500)
  await page.screenshot({ path: resolve(outDir, file), fullPage: false })
  console.log('wrote', file, 'hash=', await page.evaluate(() => location.hash))
}

for (const [w, h, name] of [
  [1600, 900, '02-discover-1600.png'],
  [1440, 900, '02-discover-1440.png'],
  [1280, 800, '02-discover-1280.png']
]) {
  await page.setViewportSize({ width: w, height: h })
  await page.goto('http://127.0.0.1:4175/desktop.html#/discover', { waitUntil: 'networkidle' })
  await page.waitForTimeout(500)
  await page.screenshot({ path: resolve(outDir, name), fullPage: false })
  console.log('wrote', name)
}

await browser.close()
console.log('done', outDir)

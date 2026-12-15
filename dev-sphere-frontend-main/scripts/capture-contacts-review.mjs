import { chromium } from 'playwright-core'
import { mkdir, copyFile } from 'node:fs/promises'
import { resolve } from 'node:path'

const OUT = resolve('D:/GitHub/devSphere-desktop/output/ui-review/contacts-v1')
const DESIGN = resolve(
  'D:/GitHub/devSphere-desktop/output/design-showcase/final-20261123/12-contacts-v1-4k.png'
)
const BASE = 'http://127.0.0.1:5175/desktop.html'

async function login(page) {
  await page.goto(`${BASE}#/login`, { waitUntil: 'networkidle' })
  await page.locator('#desktop-auth-username, input[name="username"]').first().fill('周然')
  await page.locator('input[name="password"]').fill('password123')
  await page.locator('input[name="captcha"], #desktop-auth-captcha').first().fill('7K9P2')
  await page.getByRole('button', { name: '登录', exact: true }).click()
  await page.waitForURL(/#\/(chat|contacts)/)
}

async function shot(page, name, size) {
  await page.setViewportSize(size)
  await page.goto(`${BASE}#/contacts`, { waitUntil: 'networkidle' })
  await page.waitForSelector('.contacts-view')
  await page.waitForTimeout(800)
  await page.screenshot({
    path: resolve(OUT, name),
    type: 'png',
    fullPage: false
  })
}

async function main() {
  await mkdir(OUT, { recursive: true })
  const browser = await chromium.launch({
    channel: 'chrome',
    headless: true
  })
  const context = await browser.newContext({
    viewport: { width: 1920, height: 1080 },
    deviceScaleFactor: 2,
    locale: 'zh-CN',
    timezoneId: 'Asia/Shanghai',
    colorScheme: 'light'
  })
  const page = await context.newPage()
  await login(page)

  await shot(page, 'after-1920x1080.png', { width: 1920, height: 1080 })
  await shot(page, 'after-1600x900.png', { width: 1600, height: 900 })
  await shot(page, 'after-1440x900.png', { width: 1440, height: 900 })
  await shot(page, 'after-1280x800.png', { width: 1280, height: 800 })

  try {
    await copyFile(DESIGN, resolve(OUT, 'design-reference-4k.png'))
  } catch {
    // design file optional if path drifts
  }

  await browser.close()
  console.log('saved screenshots to', OUT)
}

main().catch((err) => {
  console.error(err)
  process.exit(1)
})

import { chromium } from 'playwright'
import { mkdir, writeFile } from 'node:fs/promises'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'

const outDir = join(dirname(fileURLToPath(import.meta.url)), '..', '..', 'output', 'login-v5-verify')
await mkdir(outDir, { recursive: true })

const sizes = [
  { name: '1920x1080', width: 1920, height: 1080 },
  { name: '1600x900', width: 1600, height: 900 },
  { name: '1440x900', width: 1440, height: 900 },
  { name: '1280x800', width: 1280, height: 800 }
]

const browser = await chromium.launch({
  headless: true,
  channel: 'chrome'
})
const page = await browser.newPage({ deviceScaleFactor: 2 })

for (const size of sizes) {
  await page.setViewportSize({ width: size.width, height: size.height })
  await page.goto('http://127.0.0.1:5175/desktop.html#/login', { waitUntil: 'networkidle' })
  await page.waitForSelector('.auth-card')
  await page.waitForSelector('.captcha-image-btn img', { timeout: 5000 }).catch(() => null)
  const path = join(outDir, `login-v5-${size.name}.png`)
  await page.screenshot({ path, fullPage: true })
  console.log('saved', path)
}

await page.setViewportSize({ width: 1920, height: 1080 })
await page.goto('http://127.0.0.1:5175/desktop.html#/login', { waitUntil: 'networkidle' })
await page.fill('#desktop-auth-username', 'demo_user')
await page.fill('#desktop-auth-password', 'secret12')
await page.fill('#desktop-auth-captcha', '7K9P2')
await page.screenshot({ path: join(outDir, 'login-v5-filled.png'), fullPage: true })
console.log('saved filled')

await page.click('button:has-text("创建账号")')
await page.waitForSelector('#desktop-register-username')
await page.screenshot({ path: join(outDir, 'login-v5-register.png'), fullPage: true })
console.log('saved register')

const checks = await page.evaluate(() => {
  const disabledTabs = [...document.querySelectorAll('.auth-tab:disabled')].map((el) =>
    el.textContent?.replace(/\s+/g, ' ').trim()
  )
  const remember = document.querySelector('.auth-remember input')
  const forgot = document.querySelector('.auth-forgot')
  return {
    disabledTabs,
    rememberDisabled: remember?.disabled ?? null,
    forgotDisabled: forgot?.disabled ?? null,
    hasCaptchaImg: Boolean(document.querySelector('.captcha-image-btn img')),
    title: document.querySelector('.auth-card-title')?.textContent ?? null
  }
})
await writeFile(join(outDir, 'checks.json'), JSON.stringify(checks, null, 2))
console.log('checks', checks)

await browser.close()

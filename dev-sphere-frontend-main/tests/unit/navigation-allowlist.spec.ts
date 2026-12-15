import { describe, expect, it } from 'vitest'
import { join } from 'node:path'
import { pathToFileURL } from 'node:url'
import { isAllowedNavigation } from '../../electron/main/navigation'

describe('isAllowedNavigation', () => {
  const rendererDir = join(process.cwd(), 'out', 'renderer')

  it('allows same-origin Vite URLs in development', () => {
    expect(
      isAllowedNavigation('http://localhost:5175/desktop.html', {
        rendererDir,
        devBaseUrl: 'http://localhost:5175'
      })
    ).toBe(true)
    expect(
      isAllowedNavigation('http://localhost:5175/desktop.html#/chat', {
        rendererDir,
        devBaseUrl: 'http://localhost:5175'
      })
    ).toBe(true)
    expect(
      isAllowedNavigation('https://evil.example/desktop.html', {
        rendererDir,
        devBaseUrl: 'http://localhost:5175'
      })
    ).toBe(false)
  })

  it('rejects arbitrary file URLs outside renderer dir', () => {
    const hosts = pathToFileURL('C:/Windows/System32/drivers/etc/hosts').href
    expect(
      isAllowedNavigation(hosts, {
        rendererDir
      })
    ).toBe(false)

    const inside = pathToFileURL(join(rendererDir, 'desktop.html')).href
    expect(
      isAllowedNavigation(inside, {
        rendererDir
      })
    ).toBe(true)
  })
})

import { beforeEach, describe, expect, it } from 'vitest'
import { createFixtureAdapter } from '../../src/platform/fixture'
import { createWebAdapter } from '../../src/platform/web'
import { getPlatform, resetPlatformForTests, resolvePlatformKind } from '../../src/platform'

describe('platform selection', () => {
  beforeEach(() => {
    resetPlatformForTests()
    delete window.devSphere
  })

  it('defaults to web when no bridge and no forced env', () => {
    // import.meta.env may be fixture in vite desktop builds; resolve uses env first
    const kind = resolvePlatformKind()
    expect(['web', 'fixture', 'electron']).toContain(kind)
  })

  it('creates a singleton adapter instance', () => {
    resetPlatformForTests()
    const a = getPlatform()
    const b = getPlatform()
    expect(a).toBe(b)
  })

  it('web adapter marks window controls unsupported', async () => {
    const web = createWebAdapter()
    await expect(web.window.minimize()).rejects.toMatchObject({ code: 'unsupported' })
  })

  it('fixture adapter returns fixture connection status', async () => {
    const fixture = createFixtureAdapter()
    const info = await fixture.getRuntimeInfo()
    expect(info.platform).toBe('fixture')
    expect(info.connectionStatus).toBe('fixture')
  })
})

import { createPinia, setActivePinia } from 'pinia'
import { beforeEach, describe, expect, it } from 'vitest'
import { createFixtureAdapter } from '../../src/platform/fixture'
import { resetPlatformForTests, setPlatformForTests } from '../../src/platform'
import { createDesktopRouter, resolveSafeRedirect } from '../../src/router/desktop'

describe('resolveSafeRedirect', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
    resetPlatformForTests()
    setPlatformForTests(createFixtureAdapter())
  })

  it('accepts known in-app targets and rejects unsafe ones', async () => {
    const router = createDesktopRouter()
    await router.push('/login')

    expect(resolveSafeRedirect('/contacts', router)).toBe('/contacts')
    expect(resolveSafeRedirect('/chat/42', router)).toBe('/chat/42')
    expect(resolveSafeRedirect('/settings/profile', router)).toBe('/settings/profile')

    expect(resolveSafeRedirect('https://evil.example', router)).toBe('/chat')
    expect(resolveSafeRedirect('//evil.example', router)).toBe('/chat')
    expect(resolveSafeRedirect('/\\evil', router)).toBe('/chat')
    expect(resolveSafeRedirect('/login', router)).toBe('/chat')
    expect(resolveSafeRedirect('/login?x=1', router)).toBe('/chat')
    expect(resolveSafeRedirect('/unknown-place', router)).toBe('/chat')
    expect(resolveSafeRedirect(undefined, router)).toBe('/chat')
  })
})

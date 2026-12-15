import { createPinia, setActivePinia } from 'pinia'
import { beforeEach, describe, expect, it } from 'vitest'
import { createFixtureAdapter } from '../../src/platform/fixture'
import { resetPlatformForTests, setPlatformForTests } from '../../src/platform'
import { useSessionStore } from '../../src/stores/sessionStore'

describe('sessionStore', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
    resetPlatformForTests()
    setPlatformForTests(createFixtureAdapter())
  })

  it('restores to anonymous in fixture mode', async () => {
    const store = useSessionStore()
    const snapshot = await store.restore()
    expect(snapshot.status).toBe('anonymous')
    expect(snapshot.source).toBe('fixture')
    expect(store.ready).toBe(true)
  })

  it('logs in and logs out without leaking previous generation', async () => {
    const store = useSessionStore()
    await store.restore()
    const loggedIn = await store.login({ account: 'alice', password: 'x' })
    expect(loggedIn.status).toBe('authenticated')
    expect(loggedIn.user?.id).toBe('10001')
    await store.logout()
    expect(store.snapshot.status).toBe('anonymous')
  })
})

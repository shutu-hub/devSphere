import { createPinia, setActivePinia } from 'pinia'
import { beforeEach, describe, expect, it } from 'vitest'
import { createFixtureAdapter } from '../../src/platform/fixture'
import { resetPlatformForTests, setPlatformForTests } from '../../src/platform'
import { createDesktopRouter } from '../../src/router/desktop'
import { useSessionStore } from '../../src/stores/sessionStore'

describe('desktop route auth guard', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
    resetPlatformForTests()
    setPlatformForTests(createFixtureAdapter())
  })

  it('redirects unauthenticated users from /chat to /login', async () => {
    const router = createDesktopRouter()
    await router.push('/chat')
    await router.isReady()
    expect(router.currentRoute.value.path).toBe('/login')
  })

  it('allows authenticated users into /chat', async () => {
    const session = useSessionStore()
    await session.restore()
    await session.login({ account: 'bob', password: 'x' })
    const router = createDesktopRouter()
    await router.push('/chat')
    await router.isReady()
    expect(router.currentRoute.value.path).toBe('/chat')
  })
})

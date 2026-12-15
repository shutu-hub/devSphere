import { beforeEach, describe, expect, it } from 'vitest'
import { createFixtureAdapter } from '../../src/platform/fixture'
import { resetPlatformForTests, setPlatformForTests } from '../../src/platform'
import { formatAuthError } from '../../src/utils/authError'

describe('fixture register + captcha', () => {
  beforeEach(() => {
    resetPlatformForTests()
    setPlatformForTests(createFixtureAdapter())
  })

  it('returns a visible captcha challenge without hiding fields', async () => {
    const platform = createFixtureAdapter()
    setPlatformForTests(platform)
    const challenge = await platform.session.captcha!()
    expect(challenge.uuid).toMatch(/^fixture_/)
    expect(challenge.imageDataUrl).toContain('image/svg+xml')
    expect(challenge.imageDataUrl).toContain('7K9P2')
  })

  it('registers a new username and rejects duplicates', async () => {
    const platform = createFixtureAdapter()
    setPlatformForTests(platform)
    const created = await platform.session.register!({
      username: `user_${Date.now()}`,
      password: 'secret1'
    })
    expect(created.ok).toBe(true)

    await expect(
      platform.session.register!({ username: 'taken', password: 'secret1' })
    ).rejects.toMatchObject({ code: 'conflict' })
  })

  it('sanitizes IPC-wrapped errors for display', () => {
    const message = formatAuthError({
      code: 'unavailable',
      message: 'Error invoking remote method desktop:session-login: {"code":"unauthorized","message":"用户名或密码错误","retryable":false}',
      retryable: false
    })
    expect(message).toBe('用户名或密码错误')
    expect(message).not.toContain('Error invoking')
    expect(formatAuthError({
      code: 'unavailable',
      message: 'Failed at http://127.0.0.1:8081/auth/login',
      retryable: true
    })).toBe('服务暂时不可用，请稍后重试')
  })
})

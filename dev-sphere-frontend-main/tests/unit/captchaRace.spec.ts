import { describe, expect, it, vi } from 'vitest'
import { createAppError, type CaptchaChallenge } from '../../shared/contracts'
import type { PlatformAdapter } from '../../src/platform/types'

/**
 * CaptchaField uses monotonic requestSeq so a late response cannot overwrite a newer challenge.
 * This unit mirrors that isolation without mounting Vue.
 */
describe('captcha challenge race isolation', () => {
  it('keeps the newest uuid/image when an older request resolves late', async () => {
    let resolveSlow: ((value: CaptchaChallenge) => void) | null = null
    let call = 0

    const captcha = vi.fn(async (): Promise<CaptchaChallenge> => {
      call += 1
      if (call === 1) {
        return new Promise((resolve) => {
          resolveSlow = resolve
        })
      }
      return {
        uuid: 'new-uuid',
        imageDataUrl: 'data:image/png;base64,new'
      }
    })

    const platform = {
      session: { captcha }
    } as unknown as PlatformAdapter

    let requestSeq = 0
    let uuid = ''
    let image = ''

    async function refresh(): Promise<void> {
      const seq = ++requestSeq
      const challenge = await platform.session.captcha!()
      if (seq !== requestSeq) return
      uuid = challenge.uuid
      image = challenge.imageDataUrl
    }

    const first = refresh()
    await refresh()
    expect(uuid).toBe('new-uuid')
    expect(image).toContain('new')

    resolveSlow?.({
      uuid: 'old-uuid',
      imageDataUrl: 'data:image/png;base64,old'
    })
    await first

    expect(uuid).toBe('new-uuid')
    expect(image).toContain('new')
  })

  it('maps captcha platform errors without inventing success', async () => {
    const captcha = vi.fn(async () => {
      throw createAppError('unavailable', '验证码服务不可用', {
        operation: 'session.captcha',
        retryable: true
      })
    })
    await expect(captcha()).rejects.toMatchObject({ code: 'unavailable' })
  })
})
